//! The routes. The ones for units answer as 4.x's do; `/api/v3/` is new.

use std::cell::RefCell;
use std::convert::Infallible;
use std::net::IpAddr;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use breeze_login::keys::Id;
use breeze_login::session::Refusal;
use breeze_login::{hex, unhex};
use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, LOCATION};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use http_body_util::{BodyExt as _, Full, combinators::UnsyncBoxBody};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use subtle::ConstantTimeEq as _;
use tokio::sync::mpsc;

use crate::door::{Door, Legacy, is_home};
use crate::legacy::Presented;
use crate::units::{self, Control, Known, NO_KEY};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Only what really works: apps show what is in here.
const FEATURES: [&str; 7] = [
    "batch_state",
    "beep_control",
    "control_feedback",
    "device_pairing",
    "live_stream",
    "unit_capabilities",
    "v3_login",
];
const KEEPALIVE: Duration = Duration::from_secs(15);

pub type Body = UnsyncBoxBody<Bytes, Infallible>;
pub type Reply = http::Response<Body>;

pub struct App {
    pub door: RefCell<Door>,
    pub units: RefCell<Vec<Known>>,
    pub api_key: String,
}

/// How a request reached us.
#[derive(Debug, Clone, Copy)]
pub struct From {
    pub peer: IpAddr,
    pub tls: bool,
}

pub struct Request {
    pub method: Method,
    /// Path and query, as sent: that is what is signed.
    pub path: String,
    pub headers: HeaderMap,
    pub body: Bytes,
    pub from: From,
}

fn unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

pub fn answer(status: u16, v: &impl serde::Serialize) -> Reply {
    let text = serde_json::to_vec(v).expect("our own types");
    reply(
        status,
        "application/json",
        Full::new(Bytes::from(text)).boxed_unsync(),
    )
}

fn reply(status: u16, kind: &'static str, body: Body) -> Reply {
    let mut r = http::Response::new(body);
    *r.status_mut() = StatusCode::from_u16(status).expect("a status");
    let h = r.headers_mut();
    h.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        (
            "content-security-policy",
            "default-src 'none'; frame-ancestors 'none'",
        ),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    r
}

pub fn detail(status: u16, text: impl Into<String>) -> Reply {
    answer(status, &json!({ "detail": text.into() }))
}

fn empty() -> Reply {
    reply(204, "application/json", Full::default().boxed_unsync())
}

/// The way 4.x told an app that its login is too old, which apps know how to
/// say to a person.
fn too_old(text: &str) -> Reply {
    answer(
        426,
        &json!({"detail": {"error": "auth_upgrade_required", "min_auth_version": 3, "detail": text}}),
    )
}

fn refused(r: Refusal) -> Reply {
    let (status, code, text) = match r {
        Refusal::Malformed => (400, "malformed", "not a login this server understands"),
        Refusal::NoSession => (401, "no_session", "log in again"),
        Refusal::Forged => (
            401,
            "unknown_device",
            "not signed by a device this server knows",
        ),
        Refusal::Replayed => (401, "replay", "this request was here before"),
        Refusal::Busy => (
            503,
            "busy",
            "too many logins at once: try again in a moment",
        ),
    };
    let retryable = matches!(r, Refusal::NoSession | Refusal::Replayed | Refusal::Busy);
    answer(
        status,
        &json!({"detail": {"error": code, "detail": text, "retryable": retryable}}),
    )
}

/// What a route asks of whoever calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Guard {
    /// The household's API key: enough to begin pairing, and to log in.
    Key,
    /// The API key, from the home network.
    Admin,
    /// A paired device, by a genuine request.
    Device,
    /// An old login that may become a v3 one.
    Old,
}

type Out = Result<Reply, Reply>;

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// Who is really asking: the one the proxy on this machine names, if one
    /// passed it on.
    fn client(&self) -> IpAddr {
        let named = self
            .header("x-forwarded-for")
            .and_then(|x| x.rsplit(',').next()?.trim().parse().ok());
        named
            .filter(|_| self.from.peer.is_loopback())
            .unwrap_or(self.from.peer)
    }

    fn json<T: DeserializeOwned>(&self) -> Result<T, Reply> {
        serde_json::from_slice(&self.body).map_err(|e| detail(422, format!("invalid request: {e}")))
    }
}

fn unbase64(s: &str) -> Result<Vec<u8>, Reply> {
    STANDARD.decode(s).map_err(|_| detail(422, "not base64"))
}

impl App {
    pub async fn handle(self: Rc<Self>, r: Request) -> Reply {
        // Unencrypted is for a proxy on this machine, and for old apps where
        // they are allowed, which know nothing else.
        let now = unix();
        if !r.from.tls
            && !r.from.peer.is_loopback()
            && self.door.borrow().legacy(now as u64) != Legacy::Allow
        {
            return unencrypted(&r);
        }
        self.route(&r, now).await.unwrap_or_else(|r| r)
    }

    async fn route(self: &Rc<Self>, r: &Request, now: f64) -> Out {
        let path = r.path.split('?').next().unwrap_or("");
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let m = r.method.as_str();
        let sec = now as u64;
        // One line per route, and what it takes to be let in.
        match (m, parts.as_slice()) {
            ("GET", ["api", "health"]) => Ok(answer(200, &json!({"status": "ok"}))),
            ("GET", ["api", "version"]) => {
                self.guard(r, Guard::Key, now).map(|_| self.version(sec))
            }

            ("POST", ["api", "v3", "pair"]) => self
                .guard(r, Guard::Key, now)
                .and_then(|_| self.pair(r, sec)),
            ("POST", ["api", "v3", "pair", p, "reveal"]) => self
                .guard(r, Guard::Key, now)
                .and_then(|_| self.reveal(r, p, sec)),
            ("GET", ["api", "v3", "pair", p]) => {
                self.guard(r, Guard::Key, now).map(|_| self.paired(p, sec))
            }
            ("POST", ["api", "v3", "hello"]) => {
                self.guard(r, Guard::Key, now).and_then(|_| self.hello(r))
            }
            ("POST", ["api", "v3", "finish"]) => {
                self.guard(r, Guard::Key, now).and_then(|_| self.finish(r))
            }
            ("POST", ["api", "v3", "upgrade"]) => self
                .guard(r, Guard::Old, now)
                .and_then(|who| self.upgrade(r, &who, sec)),

            ("POST", ["api", "auth", "enroll", "approve"]) => self
                .guard(r, Guard::Admin, now)
                .and_then(|_| self.approve(r, sec)),
            ("GET", ["api", "auth", "devices"]) => {
                self.guard(r, Guard::Admin, now).map(|_| self.devices())
            }
            ("DELETE", ["api", "auth", "devices", id]) => self
                .guard(r, Guard::Admin, now)
                .and_then(|_| self.revoke(id)),
            ("GET", ["api", "auth", "whoami"]) => self
                .guard(r, Guard::Device, now)
                .map(|who| self.whoami(&who)),

            ("GET", ["api", "units"]) => self.guard(r, Guard::Device, now).map(|_| self.list()),
            ("GET", ["api", "units", "state"]) => {
                self.guard(r, Guard::Device, now)?;
                Ok(self.states().await)
            }
            ("GET", ["api", "units", "stream"]) => {
                self.guard(r, Guard::Device, now).map(|_| self.stream())
            }
            ("GET", ["api", "units", id, "state"]) => {
                self.guard(r, Guard::Device, now)?;
                self.state(id).await
            }
            ("GET", ["api", "units", id, "capabilities"]) => {
                self.guard(r, Guard::Device, now)?;
                self.capabilities(id).await
            }
            ("POST", ["api", "units", id, "control"]) => {
                self.guard(r, Guard::Device, now)?;
                self.control(r, id).await
            }
            _ => Err(detail(404, "Not Found")),
        }
    }

    /// Let the caller in, or the answer that does not. Who it is, for a
    /// device.
    fn guard(&self, r: &Request, g: Guard, now: f64) -> Result<String, Reply> {
        let key = || {
            let sent = r.header("x-api-key").unwrap_or("");
            if !self.api_key.is_empty()
                && bool::from(sent.as_bytes().ct_eq(self.api_key.as_bytes()))
            {
                return Ok(String::new());
            }
            let code = if sent.is_empty() {
                "no_credential"
            } else {
                "bad_api_key"
            };
            Err(answer(
                401,
                &json!({"detail": {"error": code, "detail": "missing or invalid X-API-Key header", "retryable": false}}),
            ))
        };
        match g {
            Guard::Key => key(),
            Guard::Admin => match key() {
                Ok(_) if !is_home(r.client()) => Err(detail(
                    403,
                    "this admin action must come from the local network",
                )),
                k => k,
            },
            Guard::Device => {
                if let Some(h) = r
                    .header("authorization")
                    .filter(|h| h.starts_with("Breeze3 "))
                {
                    let id: Result<Id, _> = self.door.borrow_mut().check(
                        h,
                        r.method.as_str(),
                        &r.path,
                        &r.body,
                        now as u64,
                    );
                    return id.map(|id| hex(&id)).map_err(refused);
                }
                key()?;
                let legacy = self.door.borrow().legacy(now as u64);
                if legacy == Legacy::Refuse {
                    return Err(too_old(
                        "This server only takes v3 logins. Update Breeze, then pair this device again.",
                    ));
                }
                let old = self.old(r, now)?;
                match legacy {
                    Legacy::Allow => Ok(old.id),
                    _ => Err(too_old(
                        "This server has moved to v3 logins. Update Breeze: it then moves this device over by itself.",
                    )),
                }
            }
            Guard::Old => {
                key()?;
                if self.door.borrow().legacy(now as u64) == Legacy::Refuse {
                    return Err(too_old(
                        "Old logins can no longer be upgraded here. Pair this device again.",
                    ));
                }
                let old = self.old(r, now)?;
                // A bare token proves little: whoever read it once has it.
                if old.version < 2 && !is_home(r.client()) {
                    return Err(detail(
                        403,
                        "this old login can only be upgraded from the home network",
                    ));
                }
                Ok(old.id)
            }
        }
    }

    fn old(&self, r: &Request, now: f64) -> Result<crate::keep::OldDevice, Reply> {
        let p = Presented {
            authorization: r.header("authorization"),
            version: r.header("x-breeze-auth-version"),
            key_id: r.header("x-breeze-key-id"),
            timestamp: r.header("x-breeze-timestamp"),
            nonce: r.header("x-breeze-nonce"),
            signature: r.header("x-breeze-signature"),
        };
        self.door
            .borrow_mut()
            .check_old(&p, r.method.as_str(), &r.path, &r.body, now)
            .map_err(|v| answer(401, &v))
    }

    fn version(&self, now: u64) -> Reply {
        let door = self.door.borrow();
        let legacy = door.legacy(now);
        let (all, least): (&[u8], u8) = if legacy == Legacy::Allow {
            (&[1, 2, 3], 1)
        } else {
            (&[3], 3)
        };
        answer(
            200,
            &json!({
                "name": "Breeze Core",
                "version": VERSION,
                "features": FEATURES,
                "auth_versions": all,
                "min_auth_version": least,
                "legacy_logins": legacy.name(),
                "identity": hex(&door.identity.public().id()),
                "units": self.units.borrow().len(),
            }),
        )
    }

    // ---- pairing and logging in ------------------------------------------------

    fn pair(&self, r: &Request, now: u64) -> Out {
        #[derive(Deserialize)]
        struct Body {
            offer: String,
            #[serde(default)]
            label: String,
        }
        let b: Body = r.json()?;
        let (name, reply) = self
            .door
            .borrow_mut()
            .pair(&unbase64(&b.offer)?, &b.label, now)
            .map_err(|e| detail(422, e))?;
        Ok(answer(
            200,
            &json!({"pairing": hex(&name), "answer": STANDARD.encode(reply), "expires_in": 300}),
        ))
    }

    fn reveal(&self, r: &Request, name: &str, now: u64) -> Out {
        #[derive(Deserialize)]
        struct Body {
            number: String,
        }
        let number = unbase64(&r.json::<Body>()?.number)?;
        let good = unhex(name).is_some_and(|n| self.door.borrow_mut().reveal(&n, &number, now));
        if good {
            Ok(empty())
        } else {
            Err(detail(404, "no such pairing: start again"))
        }
    }

    fn paired(&self, name: &str, now: u64) -> Reply {
        let how = unhex(name).and_then(|n| self.door.borrow().paired(&n, now));
        answer(
            200,
            &match how {
                None => json!({"status": "expired"}),
                Some(None) => json!({"status": "pending"}),
                Some(Some(id)) => json!({"status": "approved", "id": hex(&id)}),
            },
        )
    }

    fn approve(&self, r: &Request, now: u64) -> Out {
        #[derive(Deserialize)]
        struct Body {
            code: String,
        }
        let code = r.json::<Body>()?.code;
        match self
            .door
            .borrow_mut()
            .approve(&code, now)
            .map_err(unwritten)?
        {
            Some((id, label)) => Ok(answer(200, &json!({"token_id": id, "label": label}))),
            // Wrong, expired or used: not said which.
            None => Err(detail(404, "no pending enrolment matches that code")),
        }
    }

    fn hello(&self, r: &Request) -> Out {
        #[derive(Deserialize)]
        struct Body {
            hello: String,
        }
        let hello = unbase64(&r.json::<Body>()?.hello)?;
        let reply = self.door.borrow_mut().hello(&hello).map_err(refused)?;
        Ok(answer(200, &json!({"reply": STANDARD.encode(reply)})))
    }

    fn finish(&self, r: &Request) -> Out {
        #[derive(Deserialize)]
        struct Body {
            finish: String,
        }
        let finish = unbase64(&r.json::<Body>()?.finish)?;
        self.door
            .borrow_mut()
            .finish(&finish)
            .map(|_| empty())
            .map_err(refused)
    }

    fn upgrade(&self, r: &Request, old: &str, now: u64) -> Out {
        #[derive(Deserialize)]
        struct Body {
            public: String,
        }
        let public = unbase64(&r.json::<Body>()?.public)?;
        let mut door = self.door.borrow_mut();
        let id = door
            .upgrade(old, &public, now)
            .map_err(unwritten)?
            .ok_or_else(|| detail(422, "not a v3 identity"))?;
        Ok(answer(
            200,
            &json!({"id": id, "server": STANDARD.encode(door.identity.public().as_bytes())}),
        ))
    }

    fn devices(&self) -> Reply {
        let door = self.door.borrow();
        let new = door.devices.devices.iter().map(|d| {
            json!({"token_id": d.id, "label": d.label, "auth_version": 3, "created_at": d.created, "expires_at": null, "last_used": d.seen, "upgraded_from": d.was})
        });
        let old = door.devices.old.iter().map(|d| {
            json!({"token_id": d.id, "label": d.label, "auth_version": d.version, "created_at": d.created, "expires_at": d.expires, "last_used": d.seen})
        });
        answer(200, &new.chain(old).collect::<Vec<Value>>())
    }

    fn revoke(&self, id: &str) -> Out {
        match self.door.borrow_mut().revoke(id).map_err(unwritten)? {
            true => Ok(empty()),
            false => Err(detail(404, "no such device")),
        }
    }

    fn whoami(&self, id: &str) -> Reply {
        let door = self.door.borrow();
        let new = door.devices.devices.iter().find(|d| d.id == id);
        let old = door.devices.old.iter().find(|d| d.id == id);
        answer(
            200,
            &match (new, old) {
                (Some(d), _) => {
                    json!({"token_id": d.id, "label": d.label, "auth_version": 3, "created_at": d.created, "expires_at": null, "last_used": d.seen})
                }
                (_, Some(d)) => {
                    json!({"token_id": d.id, "label": d.label, "auth_version": d.version, "created_at": d.created, "expires_at": d.expires, "last_used": d.seen})
                }
                _ => Value::Null,
            },
        )
    }

    // ---- units -------------------------------------------------------------------

    fn list(&self) -> Reply {
        let units = self.units.borrow();
        answer(
            200,
            &units
                .iter()
                .map(|k| json!({"id": k.unit.id.to_string(), "name": k.unit.name, "ip": k.unit.ip}))
                .collect::<Vec<_>>(),
        )
    }

    /// A unit by its id as it came in the path, and what runs it.
    fn unit(&self, id: &str) -> Result<(crate::keep::Unit, Option<breeze_unit::run::Unit>), Reply> {
        let units = self.units.borrow();
        let k = units
            .iter()
            .find(|k| k.unit.id.to_string() == id)
            .ok_or_else(|| detail(404, format!("Unknown unit '{id}'")))?;
        Ok((k.unit.clone(), k.live.clone()))
    }

    async fn states(&self) -> Reply {
        let all: Vec<_> = self
            .units
            .borrow()
            .iter()
            .map(|k| (k.unit.clone(), k.live.clone()))
            .collect();
        let (mut states, mut errors) = (Vec::new(), Vec::new());
        for (unit, live) in &all {
            let look = match live {
                Some(l) => unit.look(units::known(l).await),
                None => Err(unit.away(NO_KEY)),
            };
            match look {
                Ok(v) => states.push(v),
                Err(e) => errors.push(e),
            }
        }
        answer(200, &json!({"states": states, "errors": errors}))
    }

    async fn state(&self, id: &str) -> Out {
        let (unit, live) = self.unit(id)?;
        let live = live.ok_or_else(|| detail(503, NO_KEY))?;
        Ok(match unit.look(units::known(&live).await) {
            Ok(v) => answer(200, &v),
            Err(e) => answer(200, &e),
        })
    }

    async fn capabilities(&self, id: &str) -> Out {
        let (unit, live) = self.unit(id)?;
        let live = live.ok_or_else(|| detail(503, NO_KEY))?;
        let a = live
            .abilities()
            .await
            .map_err(|t| detail(503, units::failed(t)))?;
        Ok(answer(200, &units::abilities(unit.id, &a)))
    }

    async fn control(&self, r: &Request, id: &str) -> Out {
        let (unit, live) = self.unit(id)?;
        let control: Control = r.json()?;
        let change = control
            .change()
            .map_err(|(status, text)| detail(status, text))?;
        let live = live.ok_or_else(|| detail(503, NO_KEY))?;
        let done = live
            .change(change)
            .await
            .map_err(|t| detail(503, units::failed(t)))?;
        Ok(answer(200, &control.outcome(&unit, &done)))
    }

    /// Every unit now, and then whatever changes, for as long as somebody
    /// listens. While they do, the units are read more often.
    fn stream(&self) -> Reply {
        // A listener this far behind is stuck; its connection ends, and it
        // comes back to a fresh start.
        let (tx, rx) = mpsc::channel::<Bytes>(64);
        for k in self.units.borrow().iter() {
            let (unit, live, tx) = (k.unit.clone(), k.live.clone(), tx.clone());
            tokio::task::spawn_local(async move {
                let event = |s| -> Bytes {
                    let v = match unit.look(s) {
                        Ok(v) => serde_json::to_string(&v),
                        Err(e) => serde_json::to_string(&e),
                    };
                    format!("event: state\ndata: {}\n\n", v.expect("our own types")).into()
                };
                let Some(live) = live else {
                    let v = serde_json::to_string(&unit.away(NO_KEY)).expect("our own types");
                    let _ = tx.try_send(format!("event: state\ndata: {v}\n\n").into());
                    return;
                };
                let _looking = live.watching();
                let mut news = live.follow();
                let mut now = *news.borrow_and_update();
                loop {
                    if (now.state.is_some() || now.trouble.is_some())
                        && tx.try_send(event(now)).is_err()
                    {
                        return;
                    }
                    tokio::select! {
                        r = news.changed() => if r.is_err() { return },
                        () = tx.closed() => return,
                    }
                    now = *news.borrow_and_update();
                }
            });
        }
        tokio::task::spawn_local(async move {
            // Also how a listener that went away without a word is found.
            loop {
                tokio::select! {
                    () = tokio::time::sleep(KEEPALIVE) => if tx.try_send(Bytes::from_static(b": keepalive\n\n")).is_err() { return },
                    () = tx.closed() => return,
                }
            }
        });
        let mut r = reply(200, "text/event-stream", Events(rx).boxed_unsync());
        r.headers_mut()
            .insert("x-accel-buffering", HeaderValue::from_static("no"));
        r
    }
}

/// An event stream's body.
struct Events(mpsc::Receiver<Bytes>);

impl http_body::Body for Events {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(cx)
            .map(|b| b.map(|b| Ok(http_body::Frame::data(b))))
    }
}

fn unwritten(e: std::io::Error) -> Reply {
    eprintln!("breeze-core: cannot save: {e}");
    detail(500, "the server could not save that")
}

/// Somebody came over plain HTTP: a person's browser is sent to the
/// encrypted address, a program is told.
fn unencrypted(r: &Request) -> Reply {
    let to = r
        .header("host")
        .and_then(|h| HeaderValue::from_str(&format!("https://{h}{}", r.path)).ok());
    if let Some(to) = to.filter(|_| r.method == Method::GET && !r.path.starts_with("/api/")) {
        let mut out = reply(308, "text/plain", Full::default().boxed_unsync());
        out.headers_mut().insert(LOCATION, to);
        return out;
    }
    too_old("This server only speaks HTTPS now. Update Breeze, or use https:// in its address.")
}
