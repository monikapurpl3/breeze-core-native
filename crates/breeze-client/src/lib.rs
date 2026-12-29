//! A client of Breeze Core, for the web UI, the app and the command line.
//!
//! [`pair`] makes a [`Profile`], once; a [`Client`] made from it logs in by
//! itself, again whenever that is needed, and asks or listens. What it asks
//! and hears is [`breeze_api`]'s.

mod admin;
mod card;
#[cfg(all(feature = "check", not(target_arch = "wasm32")))]
pub mod check;
mod live;
mod old;
mod pairing;
#[cfg(not(target_arch = "wasm32"))]
#[path = "native.rs"]
mod wire;
#[cfg(target_arch = "wasm32")]
#[path = "web.rs"]
mod wire;

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use breeze_api::{Abilities, Control, Household, Program, Timer, Unit, Wish};
use breeze_login::keys::{Identity, Public};
use breeze_login::session::{Login, Speaker};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

pub use admin::Admin;
pub use card::Card;
pub use live::{Event, Live};
pub use old::Old;
pub use pairing::{OldPairing, Pairing, pair, pair_old, upgrade, upgrade_by};
pub use wire::Trust;
use wire::Wire;
pub use wire::sleep;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No answer: the server is off, or this device is not where it is.
    Unreachable(String),
    /// It answered, but it is not the server this device was paired with, or
    /// somebody is in between.
    Untrusted(String),
    /// It said no, and why. The code is for programs, the text for people.
    Refused {
        status: u16,
        code: String,
        text: String,
    },
    /// It answered something that makes no sense.
    Garbled(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unreachable(e) => write!(f, "the server does not answer: {e}"),
            Error::Untrusted(e) => write!(f, "the server cannot be trusted: {e}"),
            Error::Refused { text, .. } => f.write_str(text),
            Error::Garbled(e) => write!(f, "the server's answer makes no sense: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// Whether this device has to be paired (again) before anything works.
    pub fn is_stranger(&self) -> bool {
        matches!(self, Error::Refused { code, .. } if code == "unknown_device")
    }

    /// From an answer that is not a good one. 4.x's say why in three ways.
    fn read(status: u16, body: &[u8]) -> Error {
        let v: Value = serde_json::from_slice(body).unwrap_or_default();
        let d = &v["detail"];
        let text = [&d["detail"], d].into_iter().find_map(Value::as_str);
        Error::Refused {
            status,
            code: d["error"].as_str().unwrap_or_default().into(),
            text: text.map_or_else(|| format!("the server said {status}"), str::to_string),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// All a client has to remember of a server, besides its own identity. The
/// API key is a secret; the rest is not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// `https://192.0.2.7:8420`, and other ways to the same server.
    pub urls: Vec<String>,
    pub api_key: String,
    /// The server's identity: both public keys, base64.
    pub server: String,
    /// The keys of the certificates that are its own, base64. Those that
    /// everybody trusts need not be here.
    #[serde(default)]
    pub pins: Vec<String>,
}

/// How a client says who it is.
enum Who {
    V3 {
        me: Box<Identity>,
        server: Box<Public>,
        session: Mutex<Session>,
    },
    /// To a 4.x server.
    Old(Old),
}

#[derive(Default)]
struct Session {
    speaker: Option<Speaker>,
    /// The end of its login, for the first request to take along.
    finish: Option<Value>,
    /// How many there have been: whoever finds one dead must not throw away
    /// the next.
    number: u64,
}

/// What one request carries.
struct Ticket {
    headers: Vec<(&'static str, String)>,
    session: u64,
    finish: Option<Value>,
}

pub struct Client {
    wire: Wire,
    api_key: String,
    who: Who,
}

impl Client {
    pub fn new(p: &Profile, me: Identity) -> Result<Client> {
        let bad = |what: &str| Error::Untrusted(format!("the saved {what} is damaged: pair again"));
        let read = |s: &str| STANDARD.decode(s).ok();
        let server = read(&p.server).and_then(|b| Public::from_bytes(&b));
        let pins: Option<Vec<_>> = p.pins.iter().map(|p| read(p)).collect();
        let trust = Trust::Pinned(pins.ok_or_else(|| bad("certificate"))?);
        Ok(Client {
            wire: Wire::new(&p.urls, trust)?,
            api_key: p.api_key.clone(),
            who: Who::V3 {
                me: Box::new(me),
                server: Box::new(server.ok_or_else(|| bad("identity"))?),
                session: Mutex::default(),
            },
        })
    }

    /// For a 4.x server, with the login it gave this device.
    pub fn old(urls: &[String], api_key: &str, login: Old) -> Result<Client> {
        Ok(Client {
            wire: Wire::new(urls, Trust::Old)?,
            api_key: api_key.into(),
            who: Who::Old(login),
        })
    }

    /// Forget the connection: after waking up, or on another network, the
    /// old one may be dead without saying so.
    pub fn refresh(&self) {
        self.wire.refresh();
    }

    // ---- asking ----------------------------------------------------------------

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.ask("GET", path, &()).await
    }

    /// Ask something, and read the answer. `&()` is no body, and `()` no
    /// answer worth reading.
    pub async fn ask<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T> {
        let body = serde_json::to_vec(body).expect("our own types");
        let body = if body == b"null" { Vec::new() } else { body };
        // Everything here may be done twice, except making a program twice.
        let mut lives = if (method, path) == ("POST", "/api/programs") {
            0
        } else {
            1
        };
        loop {
            let ticket = self.ticket(method, path, &body).await?;
            let sent = async {
                match self
                    .wire
                    .send(method, path, &ticket.headers, body.clone())
                    .await?
                {
                    (200..=299, bytes) => Ok(bytes),
                    (status, bytes) => Err(Error::read(status, &bytes)),
                }
            };
            let e = match self.along(ticket.finish, sent).await {
                Ok(b) => {
                    let b = if b.is_empty() { b"null" } else { &b[..] };
                    return serde_json::from_slice(b).map_err(|e| Error::Garbled(e.to_string()));
                }
                Err(e) => e,
            };
            if !self.is_worth_another(&e, ticket.session).await || lives == 0 {
                return Err(e);
            }
            lives -= 1;
        }
    }

    /// Everything there is, and whatever happens from now on, for as long as
    /// it is read.
    pub async fn listen(&self) -> Result<Live> {
        let old = matches!(self.who, Who::Old(_));
        // 4.x only tells what the units do. The rest is asked for, now and
        // whenever this client has changed something itself.
        let path = if old {
            "/api/units/stream"
        } else {
            "/api/units/stream?all"
        };
        let first = if old {
            Some(self.household().await?)
        } else {
            None
        };
        let mut lives = 1;
        loop {
            let ticket = self.ticket("GET", path, &[]).await?;
            let opened = async {
                match self.wire.open(path, &ticket.headers).await? {
                    (200, body) => Ok(Live::new(body, first.clone())),
                    (status, body) => Err(Error::read(status, &body.rest().await)),
                }
            };
            match self.along(ticket.finish, opened).await {
                Err(e) if lives > 0 && self.is_worth_another(&e, ticket.session).await => {
                    lives -= 1
                }
                r => return r,
            }
        }
    }

    /// Do it, and finish a login on the same trip, if there is one to finish.
    /// The server lets the one wait for the other.
    async fn along<T>(
        &self,
        finish: Option<Value>,
        it: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let Some(finish) = finish else {
            return it.await;
        };
        let (finished, r) = tokio::join!(self.say("/api/v3/finish", finish), it);
        finished?;
        r
    }

    /// Whether a failure is one that the next try does not run into: a
    /// connection that was dead, a session the server has forgotten.
    async fn is_worth_another(&self, e: &Error, number: u64) -> bool {
        match (e, &self.who) {
            (Error::Unreachable(_), _) => {
                self.wire.refresh();
                true
            }
            (Error::Refused { code, .. }, Who::V3 { session, .. }) => {
                if code == "no_session" {
                    let mut s = session.lock().await;
                    if s.number == number {
                        s.speaker = None;
                    }
                }
                // One that was sent twice on the way is just signed anew.
                code == "no_session" || code == "replay"
            }
            _ => false,
        }
    }

    /// What a request has to carry.
    async fn ticket(&self, method: &str, path: &str, body: &[u8]) -> Result<Ticket> {
        let (me, server, session) = match &self.who {
            Who::Old(o) => {
                let mut headers = o.headers(method, path, body);
                headers.push(("x-api-key", self.api_key.clone()));
                return Ok(Ticket {
                    headers,
                    session: 0,
                    finish: None,
                });
            }
            Who::V3 {
                me,
                server,
                session,
            } => (me, server, session),
        };
        // Whoever comes while somebody logs in waits for that login.
        let mut s = session.lock().await;
        if s.speaker.is_none() {
            let (speaker, finish) = self.login(me, server).await?;
            (s.speaker, s.finish) = (Some(speaker), Some(finish));
            s.number += 1;
        }
        let speaker = s.speaker.as_mut().expect("just now");
        Ok(Ticket {
            headers: vec![("authorization", speaker.header(method, path, body))],
            session: s.number,
            finish: s.finish.take(),
        })
    }

    /// A session, and what still has to be sent for it to be one.
    async fn login(&self, me: &Identity, server: &Public) -> Result<(Speaker, Value)> {
        let (login, hello) = Login::new(me);
        let v = self
            .say("/api/v3/hello", json!({"hello": STANDARD.encode(hello)}))
            .await?;
        let reply = v["reply"].as_str().and_then(|r| STANDARD.decode(r).ok());
        let reply = reply.ok_or_else(|| Error::Garbled("no reply to a login".into()))?;
        let (speaker, finish) = login.reply(me, server, &reply).ok_or_else(|| {
            Error::Untrusted("it is not the one this device was paired with".into())
        })?;
        Ok((speaker, json!({"finish": STANDARD.encode(finish)})))
    }

    /// Before there is a session.
    async fn say(&self, path: &str, body: Value) -> Result<Value> {
        say(&self.wire, &self.api_key, "POST", path, &body).await
    }

    /// The household's key.
    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    /// With a key alone and no login: for what only home may do, and to see
    /// that it is not enough for the rest.
    pub async fn with_key(
        &self,
        key: &str,
        method: &str,
        path: &str,
        body: Value,
    ) -> Result<Value> {
        say(&self.wire, key, method, path, &body).await
    }

    /// Whether the server is a 4.x one.
    pub fn is_old(&self) -> bool {
        matches!(self.who, Who::Old(_))
    }

    // ---- what there is to ask --------------------------------------------------

    /// Everything a screen shows, asked for in parts, as any server knows
    /// them. What it does not know is not there.
    pub async fn household(&self) -> Result<Household> {
        let (units, programs, timers) = tokio::join!(self.units(), self.programs(), self.timers());
        Ok(Household {
            units: units?,
            programs: programs.unwrap_or_default(),
            timers: timers.unwrap_or_default(),
            ..Household::default()
        })
    }

    /// All units and what they do, the ones that are gone too.
    pub async fn units(&self) -> Result<Vec<Unit>> {
        #[derive(Deserialize)]
        struct All {
            states: Vec<Unit>,
            errors: Vec<Unit>,
        }
        let all: All = self.get("/api/units/state").await?;
        Ok(all.states.into_iter().chain(all.errors).collect())
    }

    pub async fn control(&self, id: &str, c: &Control) -> Result<Unit> {
        self.ask("POST", &format!("/api/units/{id}/control"), c)
            .await
    }

    pub async fn abilities(&self, id: &str) -> Result<Abilities> {
        self.get(&format!("/api/units/{id}/capabilities")).await
    }

    pub async fn programs(&self) -> Result<Vec<Program>> {
        self.get("/api/programs").await
    }

    /// A new one if it has no id, or the one it has.
    pub async fn save(&self, p: &Program) -> Result<Program> {
        match &p.id[..] {
            "" => self.ask("POST", "/api/programs", p).await,
            id => self.ask("PUT", &format!("/api/programs/{id}"), p).await,
        }
    }

    pub async fn apply(&self, program: &str) -> Result<Vec<Unit>> {
        self.ask("POST", &format!("/api/programs/{program}/apply"), &())
            .await
    }

    pub async fn delete_program(&self, id: &str) -> Result<()> {
        self.ask("DELETE", &format!("/api/programs/{id}"), &())
            .await
    }

    pub async fn timers(&self) -> Result<Vec<Timer>> {
        self.get("/api/timers?kind=all").await
    }

    pub async fn set_timer(&self, w: &Wish) -> Result<Timer> {
        self.ask("POST", "/api/timers", w).await
    }

    pub async fn cancel_timer(&self, id: &str) -> Result<()> {
        self.ask("DELETE", &format!("/api/timers/{id}"), &()).await
    }
}

/// Ask a web address that need not be Breeze Core's. [`Trust::Public`] is as
/// strict as the app is, [`Trust::Old`] takes whatever TLS they have.
#[cfg(not(target_arch = "wasm32"))]
pub async fn web(
    trust: Trust,
    method: &str,
    url: &str,
    headers: &[(&'static str, String)],
    body: Vec<u8>,
) -> Result<(u16, Vec<u8>)> {
    let from = url.find("://").map_or(0, |i| i + 3);
    let to = url[from..].find('/').map_or(url.len(), |i| from + i);
    let wire = Wire::new(&[url[..to].to_string()], trust)?;
    wire.send(method, &url[to..], headers, body).await
}

/// One request with nothing but the household's key.
async fn say(wire: &Wire, api_key: &str, method: &str, path: &str, body: &Value) -> Result<Value> {
    let bytes = match body {
        Value::Null => Vec::new(),
        v => v.to_string().into_bytes(),
    };
    let headers = [("x-api-key", api_key.to_string())];
    match wire.send(method, path, &headers, bytes).await? {
        (200..=299, b) if b.is_empty() => Ok(Value::Null),
        (200..=299, b) => serde_json::from_slice(&b).map_err(|e| Error::Garbled(e.to_string())),
        (status, b) => Err(Error::read(status, &b)),
    }
}
