//! Requests over a socket, for the app and the command line: HTTP/2 where the
//! server speaks it, so that everything shares one connection and one
//! handshake.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::Uri;
use http_body_util::{BodyExt as _, Full};
use hyper::body::Incoming;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::{Error, Result};

/// To a server at home it takes milliseconds.
const CONNECT: Duration = Duration::from_secs(5);
/// A unit that does not answer costs the server a few seconds.
const ANSWER: Duration = Duration::from_secs(20);
/// The server says something at least every 15 seconds.
const SILENCE: Duration = Duration::from_secs(40);

pub async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// Which certificates are good.
pub enum Trust {
    /// What any browser would trust.
    Public,
    /// This key, or what any browser would trust.
    Pinned(Vec<u8>),
    /// Whatever it is, and say what it was: only while pairing.
    Anything,
}

type Http = hyper_util::client::legacy::Client<Connector, Full<Bytes>>;

pub struct Wire {
    base: String,
    judge: Arc<Judge>,
    connector: Connector,
    http: Mutex<Http>,
}

impl Wire {
    pub fn new(url: &str, trust: Trust) -> Result<Wire> {
        let base = url.trim().trim_end_matches('/').to_string();
        let bad = |e: String| Error::Unreachable(format!("{url:?} is not an address: {e}"));
        let uri: Uri = base
            .parse()
            .map_err(|e: http::uri::InvalidUri| bad(e.to_string()))?;
        if uri.host().is_none() || !matches!(uri.scheme_str(), Some("https" | "http")) {
            return Err(bad("it begins with https://".into()));
        }
        let ours = rustls::crypto::aws_lc_rs::default_provider();
        let provider = Arc::new(rustls::crypto::CryptoProvider {
            // As the server: whoever records this has recorded nothing.
            kx_groups: vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768],
            ..ours
        });
        let roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let web = WebPkiServerVerifier::builder_with_provider(roots.into(), provider.clone());
        let judge = Arc::new(Judge {
            web: web.build().expect("roots"),
            trust,
            unknown: Mutex::default(),
        });
        let mut tls = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3")
            .dangerous()
            .with_custom_certificate_verifier(judge.clone())
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let connector = Connector(TlsConnector::from(Arc::new(tls)));
        Ok(Wire {
            base,
            judge,
            http: Mutex::new(http(&connector)),
            connector,
        })
    }

    /// The key of the certificate it was reached with, if nobody but us
    /// would trust that.
    pub fn unknown(&self) -> Option<Vec<u8>> {
        self.judge.unknown.lock().expect("never poisoned").clone()
    }

    pub fn refresh(&self) {
        *self.http.lock().expect("never poisoned") = http(&self.connector);
    }

    async fn begin(
        &self,
        method: &str,
        path: &str,
        headers: &[(&'static str, String)],
        body: Vec<u8>,
    ) -> Result<http::Response<Incoming>> {
        let mut r = http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base));
        for (k, v) in headers {
            r = r.header(*k, v);
        }
        if !body.is_empty() {
            r = r.header("content-type", "application/json");
        }
        let bad = |e: &dyn std::fmt::Display| Error::Unreachable(e.to_string());
        let r = r.body(Full::new(Bytes::from(body))).map_err(|e| bad(&e))?;
        let http = self.http.lock().expect("never poisoned").clone();
        match timeout(ANSWER, http.request(r)).await {
            Ok(Ok(r)) => Ok(r),
            Ok(Err(e)) => Err(why(&e)),
            Err(_) => Err(Error::Unreachable("it took too long".into())),
        }
    }

    pub async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&'static str, String)],
        body: Vec<u8>,
    ) -> Result<(u16, Vec<u8>)> {
        let r = self.begin(method, path, headers, body).await?;
        let status = r.status().as_u16();
        Ok((status, Body(r.into_body()).all().await?))
    }

    pub async fn open(
        &self,
        path: &str,
        headers: &[(&'static str, String)],
    ) -> Result<(u16, Body)> {
        let r = self.begin("GET", path, headers, Vec::new()).await?;
        Ok((r.status().as_u16(), Body(r.into_body())))
    }
}

fn http(c: &Connector) -> Http {
    hyper_util::client::legacy::Client::builder(TokioExecutor::new())
        .timer(TokioTimer::new())
        .pool_timer(TokioTimer::new())
        .pool_idle_timeout(Duration::from_secs(60))
        // A connection that died without a word is found out by asking.
        .http2_keep_alive_interval(Duration::from_secs(10))
        .http2_keep_alive_timeout(Duration::from_secs(5))
        .build(c.clone())
}

/// What is at the bottom of an error: the layers above only say that there
/// was one.
fn why(e: &(dyn std::error::Error + 'static)) -> Error {
    let mut at = Some(e);
    let mut last = String::new();
    while let Some(e) = at {
        let tls = e.downcast_ref::<rustls::Error>().or_else(|| {
            let io = e.downcast_ref::<io::Error>()?;
            io.get_ref()?.downcast_ref::<rustls::Error>()
        });
        match tls {
            Some(rustls::Error::InvalidCertificate(_)) => {
                return Error::Untrusted(
                    "its certificate is not the one it had when this device was paired".into(),
                );
            }
            Some(rustls::Error::AlertReceived(_)) => {
                return Error::Unreachable("it does not speak TLS 1.3 with X25519MLKEM768".into());
            }
            _ => {}
        }
        last = e.to_string();
        at = e.source();
    }
    Error::Unreachable(last)
}

pub struct Body(Incoming);

impl Body {
    pub async fn next(&mut self) -> Result<Option<Bytes>> {
        loop {
            match timeout(SILENCE, self.0.frame()).await {
                Ok(Some(Ok(f))) => match f.into_data() {
                    Ok(d) => return Ok(Some(d)),
                    Err(_) => continue,
                },
                Ok(Some(Err(e))) => return Err(why(&e)),
                Ok(None) => return Ok(None),
                Err(_) => return Err(Error::Unreachable("it went silent".into())),
            }
        }
    }

    async fn all(mut self) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        while let Some(b) = self.next().await? {
            all.extend_from_slice(&b);
        }
        Ok(all)
    }

    /// What there is of it.
    pub async fn rest(self) -> Vec<u8> {
        self.all().await.unwrap_or_default()
    }
}

// ---- certificates --------------------------------------------------------------

#[derive(Debug)]
struct Judge {
    web: Arc<WebPkiServerVerifier>,
    trust: Trust,
    unknown: Mutex<Option<Vec<u8>>>,
}

impl std::fmt::Debug for Trust {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Trust::Public => "Public",
            Trust::Pinned(_) => "Pinned",
            Trust::Anything => "Anything",
        })
    }
}

impl ServerCertVerifier for Judge {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        between: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let key = rustls::server::ParsedCertificate::try_from(cert)?
            .subject_public_key_info()
            .to_vec();
        // The key is the server, whatever name or date is around it.
        if matches!(&self.trust, Trust::Pinned(pin) if *pin == key) {
            return Ok(ServerCertVerified::assertion());
        }
        let web = self.web.verify_server_cert(cert, between, name, ocsp, now);
        let mut unknown = self.unknown.lock().expect("never poisoned");
        match (web, &self.trust) {
            (Ok(v), _) => {
                *unknown = None;
                Ok(v)
            }
            (Err(_), Trust::Anything) => {
                *unknown = Some(key);
                Ok(ServerCertVerified::assertion())
            }
            (Err(e), _) => Err(e),
        }
    }

    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.web.verify_tls12_signature(m, c, d)
    }

    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.web.verify_tls13_signature(m, c, d)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.web.supported_verify_schemes()
    }
}

// ---- connections ---------------------------------------------------------------

#[derive(Clone)]
struct Connector(TlsConnector);

impl tower_service::Service<Uri> for Connector {
    type Response = TokioIo<Stream>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<TokioIo<Stream>>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, to: Uri) -> Self::Future {
        let tls = self.0.clone();
        let connect = async move {
            let host = to
                .host()
                .unwrap_or_default()
                .trim_matches(['[', ']'])
                .to_string();
            let secure = to.scheme_str() == Some("https");
            let port = to.port_u16().unwrap_or(if secure { 443 } else { 80 });
            let tcp = TcpStream::connect((&host[..], port)).await?;
            tcp.set_nodelay(true)?;
            if !secure {
                return Ok(TokioIo::new(Stream::Plain(tcp)));
            }
            let name = ServerName::try_from(host).map_err(io::Error::other)?;
            let s = tls.connect(name, tcp).await?;
            Ok(TokioIo::new(Stream::Tls(Box::new(s))))
        };
        Box::pin(async move {
            let slow = || io::Error::new(io::ErrorKind::TimedOut, "connecting took too long");
            timeout(CONNECT, connect).await.map_err(|_| slow())?
        })
    }
}

/// Plain only for a 4.x server at home, which knows nothing else.
enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl Connection for Stream {
    fn connected(&self) -> Connected {
        match self {
            Stream::Tls(s) if s.get_ref().1.alpn_protocol() == Some(b"h2") => {
                Connected::new().negotiated_h2()
            }
            _ => Connected::new(),
        }
    }
}

macro_rules! either {
    ($self:ident, $s:ident => $e:expr) => {
        match $self.get_mut() {
            Stream::Plain(s) => {
                let $s = Pin::new(s);
                $e
            }
            Stream::Tls(s) => {
                let $s = Pin::new(&mut **s);
                $e
            }
        }
    };
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        b: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        either!(self, s => s.poll_read(cx, b))
    }
}

impl AsyncWrite for Stream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<io::Result<usize>> {
        either!(self, s => s.poll_write(cx, b))
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        either!(self, s => s.poll_flush(cx))
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        either!(self, s => s.poll_shutdown(cx))
    }
}
