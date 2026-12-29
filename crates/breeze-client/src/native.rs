//! Requests over a socket, for the app and the command line: HTTP/2 where the
//! server speaks it, so that everything shares one connection and one
//! handshake.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http::Uri;
use http_body_util::{BodyExt as _, Full};
use hyper::body::Incoming;
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::{Error, Result};

/// To a server at home it takes milliseconds.
const CONNECT: Duration = Duration::from_secs(5);
/// How much later each further address is tried. If the first one is good, the
/// others are never bothered; if it is not, nobody waits for it.
const START: Duration = Duration::from_millis(150);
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
    /// One of these keys, or what any browser would trust.
    Pinned(Vec<Vec<u8>>),
    /// Whatever it is, and say what it was: only while pairing.
    Anything,
    /// A 4.x server, behind a proxy that may be as old: what any browser
    /// would trust, over whatever TLS that proxy speaks.
    Old,
}

type Http1 = http1::SendRequest<Full<Bytes>>;
type Http2 = http2::SendRequest<Full<Bytes>>;

/// One address the server may be at.
struct Way {
    /// As it was given, without a slash at the end.
    base: String,
    secure: bool,
    host: String,
    port: u16,
}

/// A connection, over which any number of requests go at once; or, to a
/// server that cannot do that, one that is good for one.
#[derive(Clone)]
enum Speaks {
    Http2(Http2),
    Http1(Arc<Mutex<Option<Http1>>>),
}

#[derive(Clone)]
struct Line {
    way: Arc<Way>,
    speaks: Speaks,
}

pub struct Wire {
    ways: Vec<Arc<Way>>,
    /// The one that answered last: it is tried first.
    first: AtomicUsize,
    judge: Arc<Judge>,
    tls: TlsConnector,
    line: tokio::sync::Mutex<Option<Line>>,
}

impl Way {
    fn read(url: &str) -> Result<Way> {
        let base = url.trim().trim_end_matches('/').to_string();
        let bad = |e: String| Error::Unreachable(format!("{url:?} is not an address: {e}"));
        let uri: Uri = base
            .parse()
            .map_err(|e: http::uri::InvalidUri| bad(e.to_string()))?;
        let secure = uri.scheme_str() == Some("https");
        let Some(host) = uri
            .host()
            .filter(|_| secure || uri.scheme_str() == Some("http"))
        else {
            return Err(bad("it begins with https://".into()));
        };
        Ok(Way {
            secure,
            host: host.trim_matches(['[', ']']).into(),
            port: uri.port_u16().unwrap_or(if secure { 443 } else { 80 }),
            base,
        })
    }

    async fn connect(&self, tls: TlsConnector) -> io::Result<Speaks> {
        let tcp = TcpStream::connect((&self.host[..], self.port)).await?;
        tcp.set_nodelay(true)?;
        if !self.secure {
            // Only a 4.x server at home, which knows nothing else.
            return one(tcp).await;
        }
        let name = ServerName::try_from(self.host.clone()).map_err(io::Error::other)?;
        let s = tls.connect(name, tcp).await?;
        if s.get_ref().1.alpn_protocol() != Some(b"h2") {
            return one(s).await;
        }
        let (send, run) = http2::Builder::new(TokioExecutor::new())
            .timer(TokioTimer::new())
            // One that died without a word is found out by asking.
            .keep_alive_interval(Duration::from_secs(10))
            .keep_alive_timeout(Duration::from_secs(5))
            .handshake(TokioIo::new(s))
            .await
            .map_err(io::Error::other)?;
        tokio::spawn(run);
        Ok(Speaks::Http2(send))
    }
}

async fn one(s: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) -> io::Result<Speaks> {
    let (send, run) = http1::handshake(TokioIo::new(s))
        .await
        .map_err(io::Error::other)?;
    tokio::spawn(run);
    Ok(Speaks::Http1(Arc::new(Mutex::new(Some(send)))))
}

impl Wire {
    /// `urls` are all the same server: a name for outside, an address for
    /// home. Whichever answers first is good.
    pub fn new(urls: &[String], trust: Trust) -> Result<Wire> {
        let ways: Vec<_> = urls.iter().map(|u| Way::read(u).map(Arc::new)).collect();
        let ways: Vec<_> = match ways.iter().any(Result::is_ok) {
            true => ways.into_iter().flatten().collect(),
            false => ways.into_iter().collect::<Result<_>>()?,
        };
        if ways.is_empty() {
            return Err(Error::Unreachable("it has no address".into()));
        }
        let mut provider = rustls::crypto::aws_lc_rs::default_provider();
        let mut versions = vec![&rustls::version::TLS13];
        if matches!(trust, Trust::Old) {
            versions.push(&rustls::version::TLS12);
        } else {
            // As the server: whoever records this has recorded nothing.
            provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
        }
        let provider = Arc::new(provider);
        let roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let web = WebPkiServerVerifier::builder_with_provider(roots.into(), provider.clone());
        let judge = Arc::new(Judge {
            web: web.build().expect("roots"),
            trust,
            unknown: Mutex::default(),
        });
        let mut tls = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&versions)
            .expect("TLS")
            .dangerous()
            .with_custom_certificate_verifier(judge.clone())
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Ok(Wire {
            ways,
            first: AtomicUsize::new(0),
            judge,
            tls: TlsConnector::from(Arc::new(tls)),
            line: tokio::sync::Mutex::default(),
        })
    }

    /// The key of the certificate it was reached with, if nobody but us
    /// would trust that.
    pub fn unknown(&self) -> Option<Vec<u8>> {
        self.judge.unknown.lock().expect("never poisoned").clone()
    }

    /// Forget the connection. Whoever still uses it may finish.
    pub fn refresh(&self) {
        // If somebody is just making one, it is a new one.
        if let Ok(mut l) = self.line.try_lock() {
            *l = None;
        }
    }

    /// The connection there is, or a new one, by whichever way is quickest.
    /// The way that was good last time has a little start.
    async fn line(&self) -> Result<Line> {
        let mut line = self.line.lock().await;
        match &*line {
            Some(l) if matches!(&l.speaks, Speaks::Http2(s) if !s.is_closed()) => {
                return Ok(l.clone());
            }
            _ => {}
        }
        let first = self.first.load(Ordering::Relaxed);
        let others = (0..self.ways.len()).filter(|i| *i != first);
        let mut tries = JoinSet::new();
        for (n, i) in std::iter::once(first).chain(others).enumerate() {
            let (way, tls) = (self.ways[i].clone(), self.tls.clone());
            tries.spawn(async move {
                tokio::time::sleep(START * n as u32).await;
                let slow = || io::Error::new(io::ErrorKind::TimedOut, "connecting took too long");
                let r = timeout(CONNECT, way.connect(tls)).await;
                (i, r.unwrap_or_else(|_| Err(slow())))
            });
        }
        // If none is good, what is wrong with the first address is what a
        // person can do something about.
        let mut wrong = None;
        while let Some(done) = tries.join_next().await {
            match done {
                Ok((i, Ok(speaks))) => {
                    self.first.store(i, Ordering::Relaxed);
                    let new = Line {
                        way: self.ways[i].clone(),
                        speaks,
                    };
                    // One for one request is not worth keeping.
                    *line = matches!(new.speaks, Speaks::Http2(_)).then(|| new.clone());
                    return Ok(new);
                }
                Ok((i, Err(e))) if i == 0 || wrong.is_none() => wrong = Some(why(&e)),
                _ => {}
            }
        }
        Err(wrong.unwrap_or_else(|| Error::Unreachable("connecting failed".into())))
    }

    async fn begin(
        &self,
        method: &str,
        path: &str,
        headers: &[(&'static str, String)],
        body: Vec<u8>,
    ) -> Result<http::Response<Incoming>> {
        let line = self.line().await?;
        let bad = |e: &dyn std::fmt::Display| Error::Unreachable(e.to_string());
        let uri: Uri = format!("{}{path}", line.way.base)
            .parse()
            .map_err(|e| bad(&e))?;
        let mut r = http::Request::builder().method(method);
        for (k, v) in headers {
            r = r.header(*k, v);
        }
        if !body.is_empty() && !headers.iter().any(|(k, _)| *k == "content-type") {
            r = r.header("content-type", "application/json");
        }
        let body = Full::new(Bytes::from(body));
        let answer = async {
            match line.speaks {
                Speaks::Http2(mut s) => {
                    let r = r.uri(uri).body(body).map_err(|e| bad(&e))?;
                    s.send_request(r).await.map_err(|e| why(&e))
                }
                Speaks::Http1(s) => {
                    // Here the address is a header, and the rest the path.
                    let host = uri.authority().map_or("", |a| a.as_str());
                    let at = uri.path_and_query().map_or("/", |p| p.as_str());
                    let r = r
                        .header("host", host)
                        .uri(at)
                        .body(body)
                        .map_err(|e| bad(&e))?;
                    let s = s.lock().expect("never poisoned").take();
                    let mut s = s.ok_or_else(|| Error::Unreachable("used already".into()))?;
                    s.send_request(r).await.map_err(|e| why(&e))
                }
            }
        };
        match timeout(ANSWER, answer).await {
            Ok(r) => r,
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
            Trust::Old => "Old",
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
        if matches!(&self.trust, Trust::Pinned(pins) if pins.contains(&key)) {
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
