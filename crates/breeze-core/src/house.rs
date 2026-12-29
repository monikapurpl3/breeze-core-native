//! The household's units: which there are, and adding, renaming, finding and
//! forgetting them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::rc::Rc;
use std::time::Duration;

use breeze_unit::find::{self, Found};
use breeze_unit::link::{Timing, Trouble};
use breeze_unit::run;
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::api::{App, Out, Request, Topic, answer, detail, empty, unwritten};
use crate::history::{self, History};
use crate::keep::{self, Kept};

const NAME: usize = 64;
/// How long a unit is gone before it is looked for at another address, and
/// then again, and again.
const LOOK: [u64; 4] = [60, 5 * 60, 15 * 60, 60 * 60];

struct Live {
    unit: run::Unit,
    history: Rc<RefCell<History>>,
}

pub struct House {
    pub units: Kept<Vec<keep::Unit>>,
    /// The ones there is a token and key for.
    live: HashMap<u64, Live>,
}

fn unhex<const N: usize>(s: &Option<String>) -> Option<[u8; N]> {
    breeze_login::unhex(&s.as_deref()?.to_ascii_lowercase())
}

/// What anybody may know of a unit. Never its token or key.
pub fn view(u: &keep::Unit) -> Value {
    json!({
        "id": u.id.to_string(),
        "name": u.name,
        "ip": u.ip,
        "port": u.port,
        "has_v3_credentials": u.token.is_some() && u.key.is_some(),
    })
}

impl House {
    pub fn new(units: Kept<Vec<keep::Unit>>) -> House {
        let mut h = House {
            units,
            live: HashMap::new(),
        };
        for u in h.units.clone() {
            h.start(&u);
        }
        h
    }

    /// Talk to a unit, from now on at the address it has now.
    fn start(&mut self, u: &keep::Unit) {
        let old = self.live.remove(&u.id);
        let (Some(token), Some(key)) = (unhex::<64>(&u.token), unhex::<32>(&u.key)) else {
            return;
        };
        let unit = run::Unit::start(
            run::Config {
                id: u.id,
                at: (u.ip, u.port).into(),
                token: token.to_vec(),
                key,
            },
            Timing::default(),
        );
        let history = old.map(|l| l.history).unwrap_or_default();
        let (seen, into) = (unit.follow(), Rc::downgrade(&history));
        tokio::task::spawn_local(history::keep(seen, into));
        self.live.insert(u.id, Live { unit, history });
    }

    pub fn find(&self, id: &str) -> Option<&keep::Unit> {
        let id = id.parse::<u64>().ok().filter(|n| n.to_string() == id)?;
        self.units.iter().find(|u| u.id == id)
    }

    pub fn live(&self, id: u64) -> Option<run::Unit> {
        self.live.get(&id).map(|l| l.unit.clone())
    }

    pub fn history(&self, id: u64) -> Option<Rc<RefCell<History>>> {
        self.live.get(&id).map(|l| l.history.clone())
    }

    /// All of them, with what runs each.
    pub fn all(&self) -> Vec<(keep::Unit, Option<run::Unit>)> {
        let one = |u: &keep::Unit| (u.clone(), self.live(u.id));
        self.units.iter().map(one).collect()
    }

    /// The ones a program or timer means: those it names, or all of them.
    pub fn meant(&self, ids: &[String]) -> Vec<(keep::Unit, Option<run::Unit>)> {
        let mut all = self.all();
        all.retain(|(u, _)| ids.is_empty() || ids.contains(&u.id.to_string()));
        all
    }

    /// Put a unit in, or in place of what was known of it.
    fn put(&mut self, u: keep::Unit) -> io::Result<()> {
        self.units
            .change(|all| match all.iter_mut().find(|o| o.id == u.id) {
                Some(o) => *o = u.clone(),
                None => all.push(u.clone()),
            })?;
        self.start(&u);
        Ok(())
    }

    /// The units that answered from elsewhere than where they were known.
    fn moved(&self, found: &[Found]) -> Vec<keep::Unit> {
        let there = |u: &keep::Unit| {
            let f = found.iter().find(|f| f.id == u.id)?;
            (u.ip != f.ip || u.port != f.port).then(|| keep::Unit {
                ip: f.ip.into(),
                port: f.port,
                ..u.clone()
            })
        };
        self.units.iter().filter_map(there).collect()
    }
}

fn name(s: &str) -> Result<String, String> {
    let s = s.trim();
    match s.chars().count() {
        0 => Err("name must not be empty".into()),
        n if n > NAME => Err(format!("name must be at most {NAME} characters, got {n}")),
        _ => Ok(s.to_string()),
    }
}

#[derive(Deserialize)]
struct Add {
    ip: String,
    name: Option<String>,
    token: Option<String>,
    key: Option<String>,
    /// Or the account it is paired with, to ask Midea for those two.
    midea_account: Option<String>,
    midea_password: Option<Zeroizing<String>>,
}

/// The password goes to the one cloud that has the account, for one login.
async fn from_midea(
    account: &str,
    password: &str,
    unit: u64,
) -> breeze_midea::Result<breeze_midea::Token> {
    let cloud = breeze_midea::whose(account).await?;
    cloud.login(account, password).await?.token(unit).await
}

impl App {
    fn named(&self, id: &str) -> Result<keep::Unit, crate::api::Reply> {
        let unit = self.house.borrow().find(id).cloned();
        unit.ok_or_else(|| detail(404, format!("Unknown unit '{id}'")))
    }

    pub fn config(&self) -> crate::api::Reply {
        let units: Vec<_> = self.house.borrow().units.iter().map(view).collect();
        answer(200, &json!({ "units": units }))
    }

    pub fn rename(&self, r: &Request, id: &str) -> Out {
        #[derive(Deserialize)]
        struct Body {
            name: String,
        }
        let mut unit = self.named(id)?;
        unit.name = name(&r.json::<Body>()?.name).map_err(|e| detail(422, e))?;
        // Only its name: what runs it goes on running.
        self.house
            .borrow_mut()
            .units
            .change(|all| {
                all.iter_mut()
                    .filter(|u| u.id == unit.id)
                    .for_each(|u| *u = unit.clone())
            })
            .map_err(unwritten)?;
        self.tell(Topic::Units);
        Ok(answer(200, &view(&unit)))
    }

    pub fn forget(&self, id: &str) -> Out {
        let unit = self.named(id)?;
        let mut house = self.house.borrow_mut();
        house
            .units
            .change(|all| all.retain(|u| u.id != unit.id))
            .map_err(unwritten)?;
        house.live.remove(&unit.id);
        drop(house);
        self.tell(Topic::Units);
        Ok(empty())
    }

    /// Whoever adds a unit says where it is; what it is, it says itself. So a
    /// slip of the finger does not end up as a unit that never answers.
    pub async fn add(&self, r: &Request) -> Out {
        let bad = |e: String| detail(422, e);
        let a: Add = r.json()?;
        let ip: std::net::Ipv4Addr =
            (a.ip.trim().parse()).map_err(|_| bad(format!("'{}' is not an IPv4 address", a.ip)))?;
        let wanted = a.name.as_deref().filter(|n| !n.trim().is_empty());
        let wanted = wanted.map(name).transpose().map_err(bad)?;
        if a.token.is_some() && unhex::<64>(&a.token).is_none() {
            return Err(bad("token must be 128 hex characters".into()));
        }
        if a.key.is_some() && unhex::<32>(&a.key).is_none() {
            return Err(bad("key must be 64 hex characters".into()));
        }
        if a.token.is_some() != a.key.is_some() {
            return Err(bad("token and key must be given together".into()));
        }
        let account = a.midea_account.as_deref().map(str::trim);
        let account = account.filter(|n| !n.is_empty());
        if account.is_some() != a.midea_password.is_some() {
            return Err(bad(
                "midea_account and midea_password must be given together".into(),
            ));
        }
        let found = find::find(Some(&format!("{ip}/32")))
            .await
            .map_err(|e| bad(format!("{ip}: {e}")))?;
        let found = found
            .into_iter()
            .next()
            .ok_or_else(|| detail(404, format!("no Midea unit answered at {ip}")))?;
        let old = self.house.borrow().find(&found.id.to_string()).cloned();
        let (old_name, old_token, old_key) = match old {
            Some(u) => (Some(u.name), u.token, u.key),
            None => (None, None, None),
        };
        let (mut token, mut key) = (a.token, a.key);
        if let (None, true, Some(n), Some(p)) = (&token, found.locked, account, &a.midea_password) {
            let t = from_midea(n, p, found.id).await.map_err(|e| {
                let status = match e {
                    breeze_midea::Error::Unreachable(_) => 502,
                    _ => 422,
                };
                detail(status, e.to_string())
            })?;
            (token, key) = (Some(t.token), Some(t.key));
        }
        let unit = keep::Unit {
            id: found.id,
            name: wanted.or(old_name).unwrap_or(format!("AC {ip}")),
            ip: found.ip.into(),
            port: found.port,
            // What it had stays, if nothing new came.
            token: token.or(old_token),
            key: key.or(old_key),
        };
        self.house
            .borrow_mut()
            .put(unit.clone())
            .map_err(unwritten)?;
        self.tell(Topic::Units);
        Ok(answer(201, &view(&unit)))
    }

    pub async fn scan(&self, r: &Request) -> Out {
        let query = r.path.split_once('?').map_or("", |(_, q)| q);
        let subnet = form_urlencoded::parse(query.as_bytes())
            .find(|(k, v)| k == "subnet" && !v.is_empty())
            .map(|(_, v)| v.into_owned());
        // It is hundreds of packets: once is enough.
        let Ok(_one) = self.scanning.try_lock() else {
            return Err(detail(409, "a scan is already in progress"));
        };
        let found = find::find(subnet.as_deref())
            .await
            .map_err(|e| match e.kind() {
                io::ErrorKind::InvalidInput => detail(400, e.to_string()),
                _ => detail(503, format!("scan failed: {e}")),
            })?;
        let house = self.house.borrow();
        let known = |f: &Found| house.units.iter().any(|u| u.id == f.id);
        let lost =
            |f: &Found| f.locked && house.units.iter().any(|u| u.id == f.id && u.key.is_none());
        let candidates: Vec<_> = found
            .iter()
            .map(|f| {
                json!({
                    "ip": f.ip, "port": f.port, "known": known(f), "needs_key": lost(f), "id": f.id.to_string(),
                    "ssid": f.ssid, "version": if f.locked { "V3" } else { "V2" },
                })
            })
            .collect();
        Ok(answer(200, &json!({ "candidates": candidates })))
    }

    /// A router that starts anew may give a unit another address. One that is
    /// gone for a while is looked for, and followed if it is found.
    pub async fn look_for_lost(self: Rc<Self>) {
        let mut gone = 0;
        let mut tries = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let lost = self
                .house
                .borrow()
                .live
                .values()
                .any(|l| l.unit.now().trouble == Some(Trouble::Unreachable));
            gone = if lost { gone + 10 } else { 0 };
            if !lost {
                tries = 0;
            }
            if gone < LOOK[tries.min(LOOK.len() - 1)] {
                continue;
            }
            (gone, tries) = (0, tries + 1);
            let Ok(_one) = self.scanning.try_lock() else {
                continue;
            };
            let Ok(found) = find::find(None).await else {
                continue;
            };
            let moved = self.house.borrow().moved(&found);
            for u in moved {
                println!("breeze-core: {} is at {} now", u.name, u.ip);
                if let Err(e) = self.house.borrow_mut().put(u) {
                    eprintln!("breeze-core: cannot save that: {e}");
                }
                self.tell(Topic::Units);
            }
        }
    }
}
