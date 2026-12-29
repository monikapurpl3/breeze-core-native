//! Who may come in: v3 devices, whoever is being paired, and, as far as
//! `BREEZE_LEGACY` says, 4.x's.

use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use breeze_login::keys::{Id, Identity, Public};
use breeze_login::session::{self, Gate, Refusal};
use breeze_login::{hex, pair, unhex};

use crate::keep::{Device, Devices, Kept, OldDevice};
use crate::legacy::{self, Nonces, Presented};

/// A pairing nobody approves is forgotten.
const PAIR_WITHIN: u64 = 300;
/// Pairings under way at once. More than a household ever needs, and few
/// enough that nobody can fill the memory with them.
const MAX_PAIRINGS: usize = 16;
/// How long old logins may upgrade themselves after v5 first started.
pub const UPGRADE_FOR: u64 = 30 * 86_400;

/// What 4.x's logins may still do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Legacy {
    /// Turn themselves into a v3 login, and nothing else.
    Upgrade,
    /// Everything, as before.
    Allow,
    Refuse,
}

impl Legacy {
    pub fn parse(s: &str) -> Option<Legacy> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "" | "upgrade" => Legacy::Upgrade,
            "allow" => Legacy::Allow,
            "refuse" => Legacy::Refuse,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Legacy::Upgrade => "upgrade",
            Legacy::Allow => "allow",
            Legacy::Refuse => "refuse",
        }
    }
}

enum Pairing {
    /// Its keys are here, the number it promised is not.
    Offered {
        side: pair::Server,
        label: String,
        since: u64,
    },
    Waiting {
        code: String,
        device: Public,
        label: String,
        since: u64,
    },
    Approved {
        id: Id,
        since: u64,
    },
}

impl Pairing {
    fn since(&self) -> u64 {
        match self {
            Pairing::Offered { since, .. }
            | Pairing::Waiting { since, .. }
            | Pairing::Approved { since, .. } => *since,
        }
    }
}

type Name = [u8; 16];

pub struct Door {
    pub identity: Identity,
    pub devices: Kept<Devices>,
    legacy: Legacy,
    /// When v5 first started here.
    since: u64,
    /// The devices' keys, ready to use: taking one apart is most of the work
    /// of a login.
    keys: HashMap<Id, Public>,
    gate: Gate,
    nonces: Nonces,
    pairings: HashMap<Name, Pairing>,
    start: Instant,
}

/// Somebody whose request is genuine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    Device(Id),
    Old(String),
}

fn keys(d: &Device) -> Option<(Id, Public)> {
    let p = Public::from_bytes(&STANDARD.decode(&d.public).ok()?)?;
    Some((p.id(), p))
}

impl Door {
    pub fn new(identity: Identity, devices: Kept<Devices>, legacy: Legacy, since: u64) -> Door {
        let keys = devices.devices.iter().filter_map(keys).collect();
        Door {
            identity,
            devices,
            legacy,
            since,
            keys,
            gate: Gate::default(),
            nonces: Nonces::default(),
            pairings: HashMap::new(),
            start: Instant::now(),
        }
    }

    fn ms(&self) -> session::Ms {
        self.start.elapsed().as_millis() as session::Ms
    }

    /// What old logins may do, today.
    pub fn legacy(&self, now: u64) -> Legacy {
        match self.legacy {
            Legacy::Upgrade if now >= self.since + UPGRADE_FOR => Legacy::Refuse,
            l => l,
        }
    }

    // ---- pairing -----------------------------------------------------------

    pub fn pair(
        &mut self,
        offer: &[u8],
        label: &str,
        now: u64,
    ) -> Result<(Name, Vec<u8>), &'static str> {
        self.pairings.retain(|_, p| now < p.since() + PAIR_WITHIN);
        if self.pairings.len() >= MAX_PAIRINGS {
            return Err("too many devices are pairing at once: try again in a few minutes");
        }
        let (side, answer) =
            pair::Server::answer(&self.identity, offer).ok_or("not a pairing offer")?;
        let mut name: Name = [0; 16];
        getrandom::fill(&mut name).expect("the system's random source");
        let label = label
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect::<String>();
        let label = if label.is_empty() {
            "Unnamed device".into()
        } else {
            label
        };
        self.pairings.insert(
            name,
            Pairing::Offered {
                side,
                label,
                since: now,
            },
        );
        Ok((name, answer))
    }

    /// The device's number. A wrong one ends the pairing.
    pub fn reveal(&mut self, name: &Name, number: &[u8], now: u64) -> bool {
        let Some(Pairing::Offered { side, label, since }) = self
            .pairings
            .remove(name)
            .filter(|p| now < p.since() + PAIR_WITHIN)
        else {
            return false;
        };
        let Some((code, device)) = side.revealed(&self.identity, number) else {
            return false;
        };
        self.pairings.insert(
            *name,
            Pairing::Waiting {
                code,
                device,
                label,
                since,
            },
        );
        true
    }

    /// Somebody on the home network typed a code. The device it belongs to,
    /// which can log in from now on.
    pub fn approve(&mut self, code: &str, now: u64) -> io::Result<Option<(String, String)>> {
        let found = self.pairings.iter().find(|(_, p)| matches!(p, Pairing::Waiting { code: c, since, .. } if now < since + PAIR_WITHIN && pair::same_code(code, c)));
        let Some((name, Pairing::Waiting { device, label, .. })) = found.map(|(n, p)| (*n, p))
        else {
            return Ok(None);
        };
        let (device, label) = (device.clone(), label.clone());
        let id = self.add(&device, &label, None, None, now)?;
        self.pairings.insert(
            name,
            Pairing::Approved {
                id: device.id(),
                since: now,
            },
        );
        Ok(Some((id, label)))
    }

    /// How a pairing stands: `None` if there is none (any more).
    pub fn paired(&self, name: &Name, now: u64) -> Option<Option<Id>> {
        match self
            .pairings
            .get(name)
            .filter(|p| now < p.since() + PAIR_WITHIN)?
        {
            Pairing::Approved { id, .. } => Some(Some(*id)),
            _ => Some(None),
        }
    }

    /// Know a device from now on, in place of an old one if it was one.
    fn add(
        &mut self,
        public: &Public,
        label: &str,
        was: Option<u8>,
        instead: Option<&str>,
        now: u64,
    ) -> io::Result<String> {
        let id = hex(&public.id());
        let d = Device {
            id: id.clone(),
            label: label.to_string(),
            public: STANDARD.encode(public.as_bytes()),
            created: now,
            seen: None,
            was,
        };
        self.devices.change(|all| {
            all.devices.retain(|o| o.id != d.id);
            all.devices.push(d);
            if let Some(old) = instead {
                all.old.retain(|o| o.id != old);
            }
        })?;
        self.keys.insert(public.id(), public.clone());
        Ok(id)
    }

    /// An old login becomes a v3 one. It was let in as `old`; that login is
    /// gone when this returns.
    pub fn upgrade(&mut self, old: &str, public: &[u8], now: u64) -> io::Result<Option<String>> {
        let (Some(public), Some(o)) = (
            Public::from_bytes(public),
            self.devices.old.iter().find(|o| o.id == old).cloned(),
        ) else {
            return Ok(None);
        };
        self.add(&public, &o.label, Some(o.version), Some(old), now)
            .map(Some)
    }

    /// Whether a device, or an old login, is still welcome.
    pub fn knows(&self, id: &str) -> bool {
        self.devices.devices.iter().any(|d| d.id == id)
            || self.devices.old.iter().any(|d| d.id == id)
    }

    /// Forget a device, or an old login, and end what it has open.
    pub fn revoke(&mut self, id: &str) -> io::Result<bool> {
        if !self.knows(id) {
            return Ok(false);
        }
        self.devices.change(|all| {
            all.devices.retain(|d| d.id != id);
            all.old.retain(|d| d.id != id);
        })?;
        if let Some(id) = unhex(id) {
            self.keys.remove(&id);
            self.gate.expel(&id);
        }
        Ok(true)
    }

    // ---- logging in, and every request after ----------------------------------

    pub fn hello(&mut self, hello: &[u8]) -> Result<Vec<u8>, Refusal> {
        let id = session::who(hello).ok_or(Refusal::Malformed)?;
        if !self.keys.contains_key(&id) {
            return Err(Refusal::Forged);
        }
        let now = self.ms();
        self.gate.hello(&self.identity, hello, now)
    }

    pub fn finish(&mut self, finish: &[u8]) -> Result<Id, Refusal> {
        let now = self.ms();
        let id = self.gate.finishing(finish).ok_or(Refusal::NoSession)?;
        let public = self.keys.get(&id).ok_or(Refusal::Forged)?;
        self.gate.finish(public, finish, now)?;
        Ok(id)
    }

    /// See [`Gate::opening`].
    pub fn opening(&self, header: &str) -> bool {
        self.gate.opening(header)
    }

    pub fn check(
        &mut self,
        header: &str,
        method: &str,
        path: &str,
        body: &[u8],
        now: u64,
    ) -> Result<Id, Refusal> {
        let ms = self.ms();
        let id = self.gate.check(header, method, path, body, ms)?;
        let name = hex(&id);
        self.devices.note(|all| {
            if let Some(d) = all.devices.iter_mut().find(|d| d.id == name) {
                d.seen = Some(now);
            }
        });
        Ok(id)
    }

    /// An old login's request, genuine or not; what it may do is
    /// [`Door::legacy`]'s to say.
    pub fn check_old(
        &mut self,
        p: &Presented<'_>,
        method: &str,
        path: &str,
        body: &[u8],
        now: f64,
    ) -> Result<OldDevice, serde_json::Value> {
        let d = legacy::check(
            &self.devices.old,
            &mut self.nonces,
            p,
            method,
            path,
            body,
            now,
        )?
        .clone();
        self.devices.note(|all| {
            if let Some(o) = all.old.iter_mut().find(|o| o.id == d.id) {
                o.seen = Some(now as u64);
            }
        });
        Ok(d)
    }
}

/// The home network, or this machine itself.
pub fn is_home(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback() || v.is_link_local(),
        IpAddr::V6(v) => match v.to_ipv4_mapped() {
            Some(v) => is_home(IpAddr::V4(v)),
            None => v.is_loopback() || v.is_unique_local() || v.is_unicast_link_local(),
        },
    }
}
