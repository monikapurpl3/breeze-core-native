//! Listening: TLS and plain HTTP on the one port, told apart by the first
//! byte, so that nothing in front of 4.x has to change for v5.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt as _, Limited};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

use crate::api::{App, From, Request, detail};

/// The largest request body; the largest real one is a login, under 8 KB.
const MAX_BODY: usize = 64 * 1024;
/// For the first byte, the TLS handshake, and a request's headers.
const PATIENCE: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 512;
/// From one address, so that no single one can take them all. A proxy on this
/// machine speaks for everybody, and is not counted.
const MAX_FROM_ONE: usize = 64;
/// How often a quiet HTTP/2 connection is asked whether it is still there.
const PING: Duration = Duration::from_secs(60);

/// Everything runs on this one thread, so nothing needs to be `Send`.
#[derive(Clone)]
struct Local;

impl<F: Future<Output = ()> + 'static> hyper::rt::Executor<F> for Local {
    fn execute(&self, f: F) {
        tokio::task::spawn_local(f);
    }
}

pub async fn run(
    listener: TcpListener,
    tls: Arc<rustls::ServerConfig>,
    app: Rc<App>,
) -> io::Result<()> {
    let tls = TlsAcceptor::from(tls);
    let room = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let from_one = Rc::new(RefCell::new(HashMap::<IpAddr, usize>::new()));
    loop {
        let permit = room.clone().acquire_owned().await.expect("never closed");
        let (stream, peer) = match listener.accept().await {
            Ok(c) => c,
            // Out of files, or a connection gone already: not for ever.
            Err(e) => {
                eprintln!("breeze-core: cannot accept a connection: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let ip = peer.ip().to_canonical();
        let ours = app.proxies.knows(ip);
        let Some(place) = Place::take(&from_one, ip, ours) else {
            continue;
        };
        let (tls, app) = (tls.clone(), app.clone());
        tokio::task::spawn_local(async move {
            let _here = (permit, place);
            let _ = stream.set_nodelay(true);
            let from = |tls| From {
                peer: ip,
                proxy: ours,
                tls,
            };
            match timeout(PATIENCE, first(&stream)).await {
                // A TLS handshake begins with this, and no HTTP method does.
                Ok(Some(0x16)) => {
                    if let Ok(Ok(s)) = timeout(PATIENCE, tls.accept(stream)).await {
                        talk(s, app, from(true)).await;
                    }
                }
                Ok(Some(_)) => talk(stream, app, from(false)).await,
                _ => {}
            }
        });
    }
}

/// One of an address's connections, for as long as it lasts.
struct Place(Rc<RefCell<HashMap<IpAddr, usize>>>, IpAddr);

impl Place {
    /// A proxy brings everybody's, and may have as many as it likes.
    fn take(all: &Rc<RefCell<HashMap<IpAddr, usize>>>, ip: IpAddr, proxy: bool) -> Option<Place> {
        let mut map = all.borrow_mut();
        let n = map.entry(ip).or_default();
        if *n >= MAX_FROM_ONE && !proxy {
            return None;
        }
        *n += 1;
        Some(Place(all.clone(), ip))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut map = self.0.borrow_mut();
        if let Some(n) = map.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.1);
            }
        }
    }
}

async fn first(s: &TcpStream) -> Option<u8> {
    let mut b = [0u8; 1];
    (s.peek(&mut b).await.ok()? == 1).then_some(b[0])
}

async fn talk(stream: impl AsyncRead + AsyncWrite + Unpin + 'static, app: Rc<App>, from: From) {
    let service = service_fn(move |r: http::Request<Incoming>| {
        let app = app.clone();
        async move {
            let (head, body) = r.into_parts();
            let Ok(body) = Limited::new(body, MAX_BODY).collect().await else {
                return Ok::<_, std::convert::Infallible>(detail(413, "the request is too large"));
            };
            let path = head
                .uri
                .path_and_query()
                .map_or("/", |p| p.as_str())
                .to_string();
            Ok(app
                .handle(Request {
                    method: head.method,
                    path,
                    headers: head.headers,
                    body: body.to_bytes(),
                    from,
                })
                .await)
        }
    });
    let mut b = Builder::new(Local);
    b.http1()
        .timer(TokioTimer::new())
        .header_read_timeout(PATIENCE);
    b.http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(100)
        .keep_alive_interval(PING)
        .keep_alive_timeout(PATIENCE);
    let _ = b.serve_connection(TokioIo::new(stream), service).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_takes_every_place() {
        let all = Rc::default();
        let (a, b) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        let mut held: Vec<_> = (0..MAX_FROM_ONE)
            .map(|_| Place::take(&all, a, false).unwrap())
            .collect();
        assert!(Place::take(&all, a, true).is_some(), "a proxy of ours");
        assert!(Place::take(&all, a, false).is_none());
        assert!(Place::take(&all, b, false).is_some());
        held.pop();
        assert!(Place::take(&all, a, false).is_some());
        drop(held);
        assert!(all.borrow().is_empty());
        let me = "127.0.0.1".parse().unwrap();
        let many: Vec<_> = (0..MAX_CONNECTIONS)
            .map(|_| Place::take(&all, me, true))
            .collect();
        assert!(many.iter().all(Option::is_some));
    }
}
