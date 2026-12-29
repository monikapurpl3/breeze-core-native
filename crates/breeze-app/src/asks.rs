//! What is only asked for when somebody wants to see it: units that are not
//! in yet, the devices that are let in, everything the server knows about
//! itself, and whether all is well.
//!
//! Each question reports back as it goes, and counts for as long as nobody
//! has left the page: then all of it is forgotten.

use std::sync::Arc;

use breeze_api::{Device, Found};
use breeze_client::check::{Check, check};
use breeze_client::{Client, Error};
use breeze_words::Language;
use breeze_words::facts::{Section, facts};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::core::Msg;

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Asked {
    pub scan: Option<Scan>,
    pub devices: Option<Devices>,
    pub report: Option<Report>,
    pub checks: Option<Checks>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Scan {
    pub busy: bool,
    pub found: Vec<Found>,
    pub error: Option<String>,
    /// The one that was typed in is being asked who it is.
    pub adding: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Devices {
    pub busy: bool,
    pub all: Vec<DeviceRow>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeviceRow {
    pub id: String,
    pub label: String,
    pub login: u8,
    /// Unix seconds.
    pub seen: Option<u64>,
    pub me: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Report {
    pub busy: bool,
    pub all: Vec<Section>,
    /// As the server said it: to be copied.
    pub raw: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Checks {
    pub busy: bool,
    pub all: Vec<Check>,
}

/// Where a question puts what it finds out.
#[derive(Clone)]
pub(crate) struct Answer {
    pub tell: UnboundedSender<Msg>,
    /// Which time a page was open.
    pub n: u64,
}

impl Answer {
    pub fn set(&self, f: impl FnOnce(&mut Asked) + Send + 'static) {
        let _ = self.tell.send(Msg::Learnt(self.n, Box::new(f)));
    }
}

pub(crate) async fn scan(c: Arc<Client>, a: Answer) {
    #[derive(serde::Deserialize)]
    struct All {
        candidates: Vec<Found>,
    }
    let r = c.get::<All>("/api/units/scan").await;
    a.set(move |x| {
        let s = x.scan.get_or_insert_default();
        s.busy = false;
        match r {
            Ok(r) => s.found = r.candidates,
            Err(e) => s.error = Some(e.to_string()),
        }
    });
}

/// Whether the server sees this phone at home. What only home may ask is not
/// asked from elsewhere: a server behind fail2ban takes it for an attack, and
/// shuts out the whole house.
async fn is_home(c: &Client) -> bool {
    let v = c.get::<Value>("/api/system").await.unwrap_or_default();
    v["connection"]["client_is_private"] == true
}

pub(crate) async fn devices(c: Arc<Client>, l: Language, a: Answer) {
    let r = async {
        if !is_home(&c).await {
            return Err(l.app_only_at_home().to_string());
        }
        let say = |e: Error| e.to_string();
        let (me, all) = tokio::join!(
            c.get::<Device>("/api/auth/whoami"),
            c.with_key(c.api_key(), "GET", "/api/auth/devices", Value::Null)
        );
        let me = me.ok().map(|d| d.id);
        let mut all: Value = all.map_err(say)?;
        // 4.x puts them into an object.
        if let Some(inner) = all.get_mut("devices") {
            all = inner.take();
        }
        let all: Vec<Value> = serde_json::from_value(all).map_err(|e| e.to_string())?;
        let row = |d: &Value| {
            let id = d["token_id"].as_str()?.to_string();
            Some(DeviceRow {
                me: Some(&id) == me.as_ref(),
                id,
                label: d["label"].as_str().unwrap_or_default().into(),
                login: d["auth_version"].as_u64().unwrap_or(1) as u8,
                seen: d["last_used"].as_f64().map(|t| t as u64),
            })
        };
        Ok(all.iter().filter_map(row).collect())
    };
    let r = r.await;
    a.set(move |x| {
        let d = x.devices.get_or_insert_default();
        d.busy = false;
        match r {
            Ok(all) => (d.all, d.error) = (all, None),
            Err(e) => d.error = Some(e),
        }
    });
}

pub(crate) async fn report(c: Arc<Client>, l: Language, a: Answer) {
    let r = c.get::<Value>("/api/system").await;
    a.set(move |x| {
        let p = x.report.get_or_insert_default();
        p.busy = false;
        match r {
            Ok(v) => {
                p.all = facts(l, &v);
                p.raw = serde_json::to_string_pretty(&v).unwrap_or_default();
            }
            Err(e) => p.error = Some(e.to_string()),
        }
    });
}

/// `login` is this phone's, 1, 2 or 3.
pub(crate) async fn checks(c: Arc<Client>, l: Language, login: u8, a: Answer) {
    let who = concat!("Breeze ", env!("CARGO_PKG_VERSION"));
    let said = a.clone();
    let say = move |one: Check| said.set(|x| x.checks.get_or_insert_default().all.push(one));
    check(&c, l, login, who, say).await;
    a.set(|x| x.checks.get_or_insert_default().busy = false);
}
