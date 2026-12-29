//! 4.x's files, read once and left alone.

use std::path::Path;
use std::{fs, io};

use breeze_api::{Control, Program, TimerKind};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::clock;
use crate::keep::{OldDevice, Unit, midea};
use crate::timers::Timer;

pub struct Found {
    pub api_key: Option<String>,
    pub units: Vec<Unit>,
    pub old: Vec<OldDevice>,
    pub programs: Vec<Program>,
    pub timers: Vec<Timer>,
}

#[derive(Deserialize)]
struct Config4 {
    api_key: Option<String>,
    #[serde(default)]
    units: Vec<Unit4>,
}

#[derive(Deserialize)]
struct Unit4 {
    name: String,
    ip: std::net::IpAddr,
    #[serde(default = "midea")]
    port: u16,
    id: u64,
    token: Option<String>,
    key: Option<String>,
}

#[derive(Deserialize)]
struct Device4 {
    token_id: String,
    label: String,
    #[serde(default = "one")]
    auth_version: u8,
    token_hash: Option<String>,
    public_key: Option<String>,
    created_at: f64,
    expires_at: Option<f64>,
    last_used: Option<f64>,
}

#[derive(Deserialize)]
struct Timer4 {
    id: String,
    #[serde(default)]
    unit_ids: Vec<String>,
    created_at: String,
    fires_at: String,
    settings: Control,
    #[serde(default)]
    label: String,
    #[serde(default)]
    kind: TimerKind,
}

fn one() -> u8 {
    1
}

fn read<T: DeserializeOwned>(dir: &Path, name: &str) -> io::Result<Option<T>> {
    let path = dir.join(name);
    let say = |k, e: String| io::Error::new(k, format!("{}: {e}", path.display()));
    match fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|e| say(io::ErrorKind::InvalidData, e.to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(say(e.kind(), e.to_string())),
    }
}

/// The list inside `{"devices": [...]}` and its like.
fn list<T: DeserializeOwned>(dir: &Path, name: &str) -> io::Result<Vec<T>> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Doc<T> {
        Devices { devices: Vec<T> },
        Programs { programs: Vec<T> },
        Timers { timers: Vec<T> },
    }
    Ok(match read::<Doc<T>>(dir, name)? {
        Some(
            Doc::Devices { devices: v } | Doc::Programs { programs: v } | Doc::Timers { timers: v },
        ) => v,
        None => Vec::new(),
    })
}

/// The same, without the ones that make no sense: a broken program is no
/// reason not to start.
fn usable<T: DeserializeOwned>(dir: &Path, name: &str) -> io::Result<Vec<T>> {
    let read = |v: Value| {
        serde_json::from_value(v)
            .map_err(|e| eprintln!("breeze-core: {name}: one is left out: {e}"))
            .ok()
    };
    Ok(list(dir, name)?.into_iter().filter_map(read).collect())
}

/// What a 4.x server kept in `dir`, or `None` if there never was one.
pub fn from_4x(dir: &Path) -> io::Result<Option<Found>> {
    let Some(c) = read::<Config4>(dir, "config.json")? else {
        return Ok(None);
    };
    let old = list::<Device4>(dir, "devices.json")?
        .into_iter()
        .map(|d| OldDevice {
            id: d.token_id,
            label: d.label,
            version: d.auth_version,
            token_hash: d.token_hash,
            public_key: d.public_key,
            created: d.created_at as u64,
            expires: d.expires_at.map(|t| t as u64),
            seen: d.last_used.map(|t| t as u64),
        })
        .collect();
    let units = c
        .units
        .into_iter()
        .map(|u| Unit {
            id: u.id,
            name: u.name,
            ip: u.ip,
            port: u.port,
            token: u.token,
            key: u.key,
        })
        .collect();
    Ok(Some(Found {
        api_key: c.api_key,
        units,
        old,
        programs: usable(dir, "programs.json")?,
        timers: usable::<Timer4>(dir, "timers.json")?
            .into_iter()
            .map(|t| {
                let at = |s: &str| clock::read(s).map_or(0, clock::moment);
                Timer {
                    id: t.id,
                    kind: t.kind,
                    unit_ids: t.unit_ids,
                    label: t.label,
                    created: at(&t.created_at),
                    at: at(&t.fires_at),
                    settings: t.settings,
                }
            })
            .collect(),
    }))
}
