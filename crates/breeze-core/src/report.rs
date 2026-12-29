//! What the server can say about itself and the machine it is on: for a
//! person looking for the reason something does not work, and for Prometheus.
//!
//! Never a secret: no API key, no token, no key of any kind.

use std::fmt::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use breeze_api::Kind;
use bytes::Bytes;
use http_body_util::{BodyExt as _, Full};
use serde_json::{Value, json};

use crate::api::{App, FEATURES, Reply, Request, VERSION, answer, reply};
use crate::clock::Now;
use crate::door::is_home;

/// What it was started with.
pub struct About {
    pub at: SocketAddr,
    /// Where it can be reached at home, if it listens to more than this
    /// machine: for an app that knows it by a name from outside.
    pub addresses: Vec<String>,
    pub home: PathBuf,
    pub own_certificate: bool,
    pub state_log: Option<PathBuf>,
    pub started: i64,
}

pub fn commit() -> &'static str {
    option_env!("BREEZE_COMMIT").unwrap_or("unknown")
}

fn read(path: &str) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn seconds(t: SystemTime) -> Option<u64> {
    Some(t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs())
}

fn file(dir: &Path, name: &str) -> Value {
    let path = dir.join(name);
    let meta = std::fs::metadata(&path).ok();
    let mut v = json!({"path": path, "exists": meta.is_some()});
    if let Some(m) = meta {
        v["size_bytes"] = json!(m.len());
        v["modified_at"] = json!(m.modified().ok().and_then(seconds));
        #[cfg(unix)]
        {
            let mode = std::os::unix::fs::MetadataExt::mode(&m) & 0o777;
            v["mode"] = json!(format!("0o{mode:o}"));
        }
    }
    v
}

fn os() -> Value {
    let release = read("/etc/os-release").unwrap_or_default();
    let of = |key: &str| {
        let line = release
            .lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        line.map(|v| v.trim_matches('"').to_string())
    };
    json!({
        "system": if cfg!(target_os = "linux") { "Linux" } else { std::env::consts::OS },
        "pretty_name": of("PRETTY_NAME"),
        "distro_id": of("ID"),
        "distro_version": of("VERSION_ID"),
        "kernel": read("/proc/sys/kernel/osrelease"),
        "arch": std::env::consts::ARCH,
        "hostname": hostname::get().ok().and_then(|h| h.into_string().ok()),
    })
}

fn cpu() -> Value {
    let info = read("/proc/cpuinfo").unwrap_or_default();
    let model = info.lines().find(|l| l.starts_with("model name"));
    json!({
        "model": model.and_then(|l| Some(l.split_once(':')?.1.trim().to_string())),
        "cores": std::thread::available_parallelism().map(|n| n.get()).ok(),
        "arch": std::env::consts::ARCH,
    })
}

fn process() -> Value {
    let status = read("/proc/self/status").unwrap_or_default();
    let rss = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
    let kb = rss.and_then(|l| l.trim().strip_suffix("kB")?.trim().parse::<u64>().ok());
    json!({"pid": std::process::id(), "rss_bytes": kb.map(|k| k * 1024)})
}

impl App {
    pub fn system(&self, r: &Request) -> Reply {
        let now = Now::read();
        let door = self.door.borrow();
        let house = self.house.borrow();
        let programs = self.programs.borrow();
        let a = &self.about;
        let units: Vec<_> = house
            .all()
            .into_iter()
            .map(|(u, live)| {
                let snap = live.as_ref().map(|l| l.now()).unwrap_or_default();
                let history = house.history(u.id);
                let mut v = crate::house::view(&u);
                v["online"] = json!(snap.state.is_some() && snap.trouble.is_none());
                v["samples"] = json!(history.as_ref().map_or(0, |h| h.borrow().len()));
                v["last_change"] = json!(history.and_then(|h| h.borrow().last()));
                let able = live.as_ref().and_then(|l| l.known_abilities());
                v["capabilities"] = able.map_or(Value::Null, |a| crate::units::abilities(u.id, &a));
                v
            })
            .collect();
        let new = door.devices.devices.iter().map(|d| {
            json!({"token_id": d.id, "label": d.label, "auth_version": 3, "created_at": d.created, "last_used": d.seen})
        });
        let old = door.devices.old.iter().map(|d| {
            json!({"token_id": d.id, "label": d.label, "auth_version": d.version, "created_at": d.created, "last_used": d.seen, "expires_at": d.expires})
        });
        let count = |k| programs.iter().filter(|p| p.kind == k).count();
        let client = r.client();
        let exe = std::env::current_exe().ok();
        let installed = exe
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
        answer(
            200,
            &json!({
                "server": {
                    "name": "Breeze Core",
                    "version": VERSION,
                    "commit": commit(),
                    "started_at": a.started,
                    "installed_at": installed.and_then(seconds),
                    "uptime_seconds": now.unix - a.started,
                    "server_time": now.unix,
                    "utc_offset_seconds": now.wall - now.unix,
                    "features": FEATURES,
                    "auth_versions": self.logins(now.unix as u64),
                },
                "os": os(),
                "cpu": cpu(),
                "machine_uptime_seconds": read("/proc/uptime")
                    .and_then(|u| u.split(' ').next()?.parse::<f64>().ok()),
                "components": {
                    "language": "rust",
                    "http": "hyper",
                    "tls": "rustls with aws-lc: TLS 1.3, X25519MLKEM768",
                    "certificate": if a.own_certificate { "the server's own (ECDSA P-384)" } else { "yours" },
                    "logins": "Ed25519 with ML-DSA-65; sessions by X25519 with ML-KEM-768",
                },
                "network": {"bind_host": a.at.ip(), "bind_port": a.at.port()},
                "process": process(),
                "connection": {
                    "client_ip": client,
                    "client_is_private": is_home(client),
                    "forwarded_for": r.header("x-forwarded-for"),
                    "host_header": r.header("host"),
                    "user_agent": r.header("user-agent"),
                    // By us, or by a proxy that says so.
                    "scheme": if r.from.tls { "https" } else { r.header("x-forwarded-proto").unwrap_or("http") },
                },
                "paths": {"home": a.home, "package": exe},
                "settings": {
                    "legacy_logins": door.legacy(now.unix as u64).name(),
                    "state_log": a.state_log,
                },
                "storage": {
                    "server": file(&a.home, "server.json"),
                    "units": file(&a.home, "units.json"),
                    "devices": file(&a.home, "devices.json"),
                    "programs": file(&a.home, "programs.json"),
                    "timers": file(&a.home, "timers.json"),
                },
                "units": units,
                "devices": new.chain(old).collect::<Vec<_>>(),
                "programs": {"total": programs.len(), "by_kind": {
                    "favourite": count(Kind::Favourite), "schedule": count(Kind::Schedule), "curve": count(Kind::Curve),
                }},
                "scheduler": self.programs_view(),
                "stream": {"subscribers": self.news.receiver_count().saturating_sub(1)},
            }),
        )
    }

    /// For Prometheus. From what is known already: a scrape does not ask a
    /// unit anything, and one that has not said anything yet is not there
    /// rather than at 0 °C.
    pub fn metrics(&self) -> Reply {
        let label = |s: &str| {
            s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', " ")
        };
        let mut out = String::new();
        let mut family = |name: &str, kind: &str, help: &str, rows: &[(String, String)]| {
            if rows.is_empty() {
                return;
            }
            let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} {kind}");
            for (labels, value) in rows {
                let _ = writeln!(out, "{name}{labels} {value}");
            }
        };
        let one = |v: u64| vec![(String::new(), v.to_string())];
        let build = format!("{{version=\"{VERSION}\",commit=\"{}\"}}", label(commit()));
        family(
            "breeze_build_info",
            "gauge",
            "Build info (constant 1).",
            &[(build, "1".into())],
        );
        let house = self.house.borrow();
        let (mut online, mut indoor, mut target, mut outdoor) = (vec![], vec![], vec![], vec![]);
        for (u, live) in house.all() {
            let Some(snap) = live.map(|l| l.now()) else {
                continue;
            };
            let Some(s) = snap.state else { continue };
            let l = format!("{{unit=\"{}\",name=\"{}\"}}", u.id, label(&u.name));
            online.push((l.clone(), u8::from(snap.trouble.is_none()).to_string()));
            target.push((
                l.clone(),
                format!("{:.1}", f64::from(s.setting.target_half) / 2.0),
            ));
            for (t, rows) in [(s.indoor, &mut indoor), (s.outdoor, &mut outdoor)] {
                rows.extend(t.map(|t| (l.clone(), format!("{:.1}", f64::from(t) / 10.0))));
            }
        }
        family(
            "breeze_unit_online",
            "gauge",
            "1 if the unit is reachable.",
            &online,
        );
        family(
            "breeze_unit_indoor_temperature_celsius",
            "gauge",
            "Last indoor temperature.",
            &indoor,
        );
        family(
            "breeze_unit_target_temperature_celsius",
            "gauge",
            "Last target temperature.",
            &target,
        );
        family(
            "breeze_unit_outdoor_temperature_celsius",
            "gauge",
            "Last outdoor temperature.",
            &outdoor,
        );
        family(
            "breeze_units_total",
            "gauge",
            "Configured units.",
            &one(house.units.len() as u64),
        );
        let r = self.record.borrow();
        family(
            "breeze_scheduler_runs_total",
            "counter",
            "Times it was looked at what is due.",
            &one(r.rounds()),
        );
        family(
            "breeze_scheduler_errors_total",
            "counter",
            "Programs and timers a unit did not follow.",
            &one(r.failures()),
        );
        let start = self.about.started.max(0) as u64;
        family(
            "breeze_start_time_seconds",
            "gauge",
            "When the server started.",
            &one(start),
        );
        reply(
            200,
            "text/plain; version=0.0.4",
            Full::new(Bytes::from(out)).boxed_unsync(),
        )
    }
}
