//! The routes. The ones for units answer as 4.x's do; `/api/v3/` is new.

use std::cell::RefCell;
use std::convert::Infallible;
use std::net::IpAddr;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use breeze_api::{Control, Program};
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
use tokio::sync::{Mutex, Notify, mpsc, watch};
use tokio::task::JoinSet;

use crate::clock;
use crate::door::{Door, Legacy, is_home};
use crate::house::House;
use crate::keep::Kept;
use crate::legacy::Presented;
use crate::proxies::Proxies;
use crate::report::About;
use crate::timekeeper::Record;
use crate::timers::Timer;
use crate::units::{self, NO_KEY};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Only what really works: apps show what is in here.
pub const FEATURES: [&str; 18] = [
    "batch_state",
    "beep_control",
    "config_api",
    "control_feedback",
    "delete_unit",
    "device_pairing",
    "household_stream",
    "live_stream",
    "metrics",
    "programs",
    "sleep_timer",
    "system_info",
    "timer_at",
    "unit_capabilities",
    "unit_history",
    "unit_scan",
    "v3_login",
    "whoami",
];
const KEEPALIVE: Duration = Duration::from_secs(15);

pub type Body = UnsyncBoxBody<Bytes, Infallible>;
pub type Reply = http::Response<Body>;

/// What clients keep a copy of, and are told about when it changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Units,
    Programs,
    Timers,
    Devices,
}

/// How long a request waits for the login it belongs to.
const OPENING: Duration = Duration::from_secs(3);

pub struct App {
    pub door: RefCell<Door>,
    pub house: RefCell<House>,
    pub programs: RefCell<Kept<Vec<Program>>>,
    pub timers: RefCell<Kept<Vec<Timer>>>,
    pub record: RefCell<Record>,
    /// How often each topic has changed.
    pub news: watch::Sender<[u64; 4]>,
    /// A login has been finished, well or not.
    pub finished: Notify,
    pub scanning: Mutex<()>,
    pub about: About,
    pub proxies: Proxies,
    pub api_key: String,
    pub certificate: Certificate,
}

/// The public key of our certificate, and our word for it.
#[derive(serde::Serialize)]
pub struct Certificate {
    pub key: String,
    pub signature: String,
}

/// How a request reached us.
#[derive(Debug, Clone, Copy)]
pub struct From {
    pub peer: IpAddr,
    /// It is a proxy whose word about its callers we take.
    pub proxy: bool,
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

pub fn reply(status: u16, kind: &'static str, body: Body) -> Reply {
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

pub fn empty() -> Reply {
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

pub type Out = Result<Reply, Reply>;

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// Who is really asking: the one our proxy names, if it passed this on.
    pub fn client(&self) -> IpAddr {
        let named = self
            .header("x-forwarded-for")
            .and_then(|x| x.rsplit(',').next()?.trim().parse().ok());
        named.filter(|_| self.from.proxy).unwrap_or(self.from.peer)
    }

    /// Whether they are at home. Of what somebody else's proxy passes on,
    /// nobody knows where it comes from, so that is not.
    pub fn at_home(&self) -> bool {
        let through = !self.from.proxy && self.header("x-forwarded-for").is_some();
        is_home(self.client()) && !through
    }

    pub fn json<T: DeserializeOwned>(&self) -> Result<T, Reply> {
        serde_json::from_slice(&self.body).map_err(|e| detail(422, format!("invalid request: {e}")))
    }
}

/// For whoever looks after the server, and for fail2ban: one line for every
/// caller that is turned away for what it is, always with its address.
fn turned_away(r: &Request, why: &str) {
    let path: String = r.path.chars().take(60).collect();
    eprintln!(
        "breeze-core: refused {}: {why} ({} {path})",
        r.client(),
        r.method
    );
}

fn unbase64(s: &str) -> Result<Vec<u8>, Reply> {
    STANDARD.decode(s).map_err(|_| detail(422, "not base64"))
}

impl App {
    pub async fn handle(self: Rc<Self>, r: Request) -> Reply {
        // Unencrypted is for a proxy on this machine, and for old apps where
        // they are allowed, which know nothing else.
        let now = unix();
        if !r.from.tls && !r.from.proxy && self.door.borrow().legacy(now as u64) != Legacy::Allow {
            return unencrypted(&r);
        }
        self.route(&r, now).await.unwrap_or_else(|r| r)
    }

    async fn route(self: &Rc<Self>, r: &Request, now: f64) -> Out {
        let path = r.path.split('?').next().unwrap_or("");
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let m = r.method.as_str();
        let sec = now as u64;
        if let Some(h) = r.header("authorization") {
            self.opened(h).await;
        }
        // One line per route, and what it takes to be let in.
        match (m, parts.as_slice()) {
            ("GET", ["api", "health"]) => Ok(answer(200, &json!({"status": "ok"}))),
            ("GET", ["api", "version"]) => {
                self.guard(r, Guard::Key, now).map(|_| self.version(sec))
            }

            ("GET", ["api", "v3", "certificate"]) => self
                .guard(r, Guard::Key, now)
                .map(|_| answer(200, &self.certificate)),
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

            // How 4.x let devices in. Whoever asks for that is not refused for
            // what it knows, but for what it is.
            ("POST", ["api", "auth", "enroll", "start" | "poll"]) => {
                self.guard(r, Guard::Key, now)?;
                Err(too_old(
                    "This server only takes v3 logins. Update Breeze, then pair this device.",
                ))
            }
            ("POST", ["api", "auth", "enroll", "approve"]) => self
                .guard(r, Guard::Admin, now)
                .and_then(|_| self.approve(r, sec)),
            ("GET", ["api", "auth", "devices"]) => {
                self.guard(r, Guard::Admin, now).map(|_| self.devices())
            }
            ("DELETE", ["api", "auth", "devices", id]) => self
                .guard(r, Guard::Admin, now)
                .and_then(|_| self.revoke(r, id)),
            ("GET", ["metrics"]) => self.guard(r, Guard::Key, now).map(|_| self.metrics()),
            // Everything else is for paired devices.
            (_, ["api", inside @ ..]) => {
                let who = self.guard(r, Guard::Device, now)?;
                self.inside(r, m, inside, &who).await
            }
            ("GET" | "HEAD", _) => Ok(crate::pages::get(path)),
            _ => Err(detail(404, "Not Found")),
        }
    }

    async fn inside(self: &Rc<Self>, r: &Request, m: &str, parts: &[&str], who: &str) -> Out {
        match (m, parts) {
            ("GET", ["auth", "whoami"]) => Ok(self.whoami(who)),
            ("GET", ["config"]) => Ok(self.config()),
            ("GET", ["system"]) => Ok(self.system(r)),

            ("GET", ["units"]) => Ok(self.list()),
            ("POST", ["units"]) => self.add(r).await,
            ("GET", ["units", "state"]) => Ok(self.states().await),
            ("GET", ["units", "stream"]) => Ok(self.stream(who, r.path.ends_with("?all"))),
            ("GET", ["units", "scan"]) => self.scan(r).await,
            ("PATCH", ["units", id]) => self.rename(r, id),
            ("DELETE", ["units", id]) => self.forget(id),
            ("GET", ["units", id, "state"]) => self.state(id).await,
            ("GET", ["units", id, "capabilities"]) => self.capabilities(id).await,
            ("GET", ["units", id, "history"]) => self.past(id),
            ("POST", ["units", id, "control"]) => self.control(r, id).await,

            ("GET", ["programs"]) => Ok(answer(200, &**self.programs.borrow())),
            ("POST", ["programs"]) => self.new_program(r),
            ("GET", ["programs", "status"]) => Ok(self.programs_status()),
            ("GET", ["programs", id]) => self.program(id).map(|p| answer(200, &p)),
            ("PUT", ["programs", id]) => self.change_program(r, id),
            ("DELETE", ["programs", id]) => self.delete_program(id),
            ("POST", ["programs", id, "apply"]) => self.apply_program(id).await,

            ("GET", ["timers"]) => self.list_timers(r),
            ("POST", ["timers"]) => self.new_timer(r),
            ("GET", ["timers", "status"]) => Ok(self.timers_status()),
            ("DELETE", ["timers", id]) => self.cancel_timer(id),
            _ => Err(detail(404, "Not Found")),
        }
    }

    /// Something clients keep a copy of has changed.
    pub fn tell(&self, about: Topic) {
        self.news.send_modify(|n| n[about as usize] += 1);
    }

    /// Wait for a login that is just being finished. On a connection that
    /// carries several requests, the one after it may be here first.
    async fn opened(&self, header: &str) {
        let wait = async {
            loop {
                let finished = self.finished.notified();
                if !self.door.borrow().opening(header) {
                    return;
                }
                finished.await;
            }
        };
        let _ = tokio::time::timeout(OPENING, wait).await;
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
                turned_away(r, "a wrong API key");
                "bad_api_key"
            };
            Err(answer(
                401,
                &json!({"detail": {"error": code, "detail": "missing or invalid X-API-Key header", "retryable": false}}),
            ))
        };
        let v3 = r
            .header("authorization")
            .filter(|h| h.starts_with("Breeze3 "));
        match g {
            // A device that is logged in had the key once.
            Guard::Key if v3.is_none() || r.header("x-api-key").is_some() => key(),
            Guard::Admin => match key() {
                Ok(_) if !r.at_home() => {
                    turned_away(r, "that can only be done from the home network");
                    Err(detail(
                        403,
                        "this admin action must come from the local network",
                    ))
                }
                k => k,
            },
            Guard::Key | Guard::Device => {
                if let Some(h) = v3 {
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
                if old.version < 2 && !r.at_home() {
                    turned_away(r, "a v1 login can only be upgraded from the home network");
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

    /// The versions of logins that open anything, today.
    pub fn logins(&self, now: u64) -> &'static [u8] {
        match self.door.borrow().legacy(now) {
            Legacy::Allow => &[1, 2, 3],
            _ => &[3],
        }
    }

    fn version(&self, now: u64) -> Reply {
        let door = self.door.borrow();
        let legacy = door.legacy(now);
        let all = self.logins(now);
        answer(
            200,
            &json!({
                "name": "Breeze Core",
                "version": VERSION,
                "commit": crate::report::commit(),
                "features": FEATURES,
                "auth_versions": all,
                "min_auth_version": all[0],
                "legacy_logins": legacy.name(),
                "identity": hex(&door.identity.public().id()),
                "units": self.house.borrow().units.len(),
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
            Some((id, label)) => {
                println!(
                    "breeze-core: {label:?} may come in now, let in from {}",
                    r.client()
                );
                self.tell(Topic::Devices);
                Ok(answer(200, &json!({"token_id": id, "label": label})))
            }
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
        let reply = self.door.borrow_mut().hello(&hello);
        let reply = reply.map_err(|e| self.no_login(r, e))?;
        Ok(answer(200, &json!({"reply": STANDARD.encode(reply)})))
    }

    fn finish(&self, r: &Request) -> Out {
        #[derive(Deserialize)]
        struct Body {
            finish: String,
        }
        let finish = unbase64(&r.json::<Body>()?.finish)?;
        let done = self.door.borrow_mut().finish(&finish);
        self.finished.notify_waiters();
        done.map(|_| empty()).map_err(|e| self.no_login(r, e))
    }

    fn no_login(&self, r: &Request, e: Refusal) -> Reply {
        if matches!(e, Refusal::Forged) {
            turned_away(r, "a login by a device nobody let in");
        }
        refused(e)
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
        println!(
            "breeze-core: the old login {old} is a v3 one now, from {}",
            r.client()
        );
        self.tell(Topic::Devices);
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

    fn revoke(&self, r: &Request, id: &str) -> Out {
        let known = self.door.borrow_mut().revoke(id).map_err(unwritten)?;
        if !known {
            return Err(detail(404, "no such device"));
        }
        println!("breeze-core: device {id} was put out from {}", r.client());
        self.tell(Topic::Devices);
        Ok(empty())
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
        let house = self.house.borrow();
        let one =
            |u: &crate::keep::Unit| json!({"id": u.id.to_string(), "name": u.name, "ip": u.ip});
        answer(200, &house.units.iter().map(one).collect::<Vec<_>>())
    }

    /// A unit by its id as it came in the path, and what runs it.
    fn unit(&self, id: &str) -> Result<(crate::keep::Unit, Option<breeze_unit::run::Unit>), Reply> {
        let house = self.house.borrow();
        let unit = house
            .find(id)
            .ok_or_else(|| detail(404, format!("Unknown unit '{id}'")))?;
        Ok((unit.clone(), house.live(unit.id)))
    }

    async fn states(&self) -> Reply {
        let all = self.house.borrow().all();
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

    fn past(&self, id: &str) -> Out {
        let (unit, _) = self.unit(id)?;
        let history = self.house.borrow().history(unit.id);
        let samples = history.map(|h| h.borrow().view()).unwrap_or_default();
        Ok(answer(
            200,
            &json!({"id": unit.id.to_string(), "samples": samples}),
        ))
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
        let change = units::change(&control).map_err(|e| detail(422, e))?;
        let live = live.ok_or_else(|| detail(503, NO_KEY))?;
        let done = live
            .change(change)
            .await
            .map_err(|t| detail(503, units::failed(t)))?;
        Ok(answer(200, &units::outcome(&control, &unit, &done)))
    }

    /// What there is, and then whatever changes, for as long as somebody
    /// listens. While they do, the units are read more often.
    ///
    /// `whole` is everything a screen shows, in one piece, again whenever
    /// something in it is another one. Without it, it is the units' states,
    /// which is what 4.x's apps know.
    fn stream(self: &Rc<Self>, who: &str, whole: bool) -> Reply {
        let (tx, rx) = mpsc::channel::<Bytes>(64);
        let (app, who) = (self.clone(), who.to_string());
        tokio::task::spawn_local(async move { app.feed(&who, tx, whole).await });
        let mut r = reply(200, "text/event-stream", Events(rx).boxed_unsync());
        r.headers_mut()
            .insert("x-accel-buffering", HeaderValue::from_static("no"));
        r
    }

    /// Everything a screen shows: a [`breeze_api::Household`].
    fn household(&self) -> Value {
        let now = clock::unix();
        let (mut units, mut abilities) = (Vec::new(), serde_json::Map::new());
        for (unit, live) in self.house.borrow().all() {
            let v = match &live {
                Some(l) => look(unit.last(l.now())),
                None => look(Err(unit.away(NO_KEY))),
            };
            units.push(v);
            if let Some(a) = live.and_then(|l| l.known_abilities()) {
                abilities.insert(unit.id.to_string(), units::abilities(unit.id, &a));
            }
        }
        let timers = self.timers.borrow();
        json!({
            "units": units,
            "abilities": abilities,
            "programs": **self.programs.borrow(),
            "timers": timers.iter().map(|t| t.view(now)).collect::<Vec<_>>(),
            "addresses": self.about.addresses,
        })
    }

    /// Ends when the listener is gone, is no longer welcome, or is so far
    /// behind that it must be stuck: then it comes back to a fresh start.
    async fn feed(&self, who: &str, tx: mpsc::Sender<Bytes>, whole: bool) {
        let tell = |kind: &str, v: &Value| {
            let text = format!("event: {kind}\ndata: {v}\n\n");
            tx.try_send(text.into()).is_ok()
        };
        let mut news = self.news.subscribe();
        loop {
            let seen = *news.borrow_and_update();
            let (mut following, mut learning) = (JoinSet::new(), JoinSet::new());
            for (unit, live) in self.house.borrow().all() {
                let Some(live) = live else {
                    if !whole && tx.try_send(state(Err(unit.away(NO_KEY)))).is_err() {
                        return;
                    }
                    continue;
                };
                // From here on nothing it does is missed; what it did until
                // now is told below, or right here.
                let mut states = live.follow();
                let now = *states.borrow_and_update();
                let known = now.state.is_some() || now.trouble.is_some();
                if !whole && known && tx.try_send(state(unit.last(now))).is_err() {
                    return;
                }
                if whole && live.known_abilities().is_none() {
                    let live = live.clone();
                    learning.spawn_local(async move { live.abilities().await.is_ok() });
                }
                following.spawn_local(follow(unit, live, states, tx.clone()));
            }
            if whole && !tell("household", &self.household()) {
                return;
            }
            // Until there are other units, or other names for them.
            let mut now = seen;
            while now[Topic::Units as usize] == seen[Topic::Units as usize] {
                let before = now;
                let mut again = false;
                tokio::select! {
                    // Also how a listener that left without a word is found.
                    () = tokio::time::sleep(KEEPALIVE) => {
                        if tx.try_send(Bytes::from_static(b": keepalive\n\n")).is_err() {
                            return;
                        }
                    }
                    () = tx.closed() => return,
                    Some(done) = following.join_next() => {
                        if !matches!(done, Ok(true)) {
                            return;
                        }
                    }
                    Some(learnt) = learning.join_next() => again = matches!(learnt, Ok(true)),
                    r = news.changed() => {
                        if r.is_err() || !self.door.borrow().knows(who) {
                            return;
                        }
                        now = *news.borrow_and_update();
                    }
                }
                let is_new = |t: Topic| now[t as usize] != before[t as usize];
                again |= is_new(Topic::Programs) || is_new(Topic::Timers);
                if whole && again && !is_new(Topic::Units) && !tell("household", &self.household())
                {
                    return;
                }
                // Who they are is for the home network only, not for here.
                if whole && is_new(Topic::Devices) && !tell("devices", &Value::Null) {
                    return;
                }
            }
        }
    }
}

fn look(v: Result<units::View<'_>, units::Away<'_>>) -> Value {
    match v {
        Ok(v) => serde_json::to_value(v),
        Err(e) => serde_json::to_value(e),
    }
    .expect("our own types")
}

/// What a unit does, as an event.
fn state(v: Result<units::View<'_>, units::Away<'_>>) -> Bytes {
    let text = match v {
        Ok(v) => serde_json::to_string(&v),
        Err(e) => serde_json::to_string(&e),
    };
    format!("event: state\ndata: {}\n\n", text.expect("our own types")).into()
}

/// Tell a listener whatever a unit does from now on. `false` if it stopped
/// listening.
async fn follow(
    unit: crate::keep::Unit,
    live: breeze_unit::run::Unit,
    mut states: watch::Receiver<breeze_unit::run::Snapshot>,
    tx: mpsc::Sender<Bytes>,
) -> bool {
    let _looking = live.watching();
    while states.changed().await.is_ok() {
        let now = *states.borrow_and_update();
        if tx.try_send(state(unit.last(now))).is_err() {
            return false;
        }
    }
    true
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

pub fn unwritten(e: std::io::Error) -> Reply {
    eprintln!("breeze-core: cannot save: {e}");
    detail(500, "the server could not save that")
}

/// Somebody came over plain HTTP: a person's browser is sent to the
/// encrypted address, a program is told.
fn unencrypted(r: &Request) -> Reply {
    if r.header("x-forwarded-for").is_some() {
        // Sending it to https:// would send it round in circles.
        let what = format!(
            "a proxy at {} passes on requests without encryption, and this server does not know it. If it is yours, set BREEZE_PROXY={} in the settings of Breeze Core.",
            r.from.peer, r.from.peer
        );
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| eprintln!("breeze-core: {what}"));
        return detail(421, what);
    }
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
