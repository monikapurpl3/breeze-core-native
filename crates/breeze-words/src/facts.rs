//! What a server says about itself (`/api/system`), to be read by a person.
//! What it learns to say later is there at once, by the name it gives it.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::Language;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Section {
    pub title: String,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub what: String,
    pub how: String,
}

fn name(l: Language, key: &str) -> String {
    let known = match key {
        "server" => l.nerd_section_server(),
        "os" => l.nerd_section_host(),
        "components" => l.nerd_section_server_components(),
        "connection" => l.nerd_section_connection(),
        "settings" => l.nerd_section_settings(),
        "storage" => l.nerd_section_storage(),
        "units" => l.nerd_section_units(),
        "devices" => l.nerd_section_devices(),
        "programs" => l.nerd_section_programs(),
        "version" => l.nerd_version(),
        "commit" => l.nerd_build_commit(),
        "uptime_seconds" => l.nerd_uptime(),
        "machine_uptime_seconds" => l.nerd_machine_uptime(),
        "started_at" => l.nerd_started(),
        "installed_at" => l.nerd_installed(),
        "server_time" => l.nerd_server_time(),
        "features" => l.nerd_features(),
        "auth_versions" => l.nerd_auth_versions(),
        "auth_version" => l.nerd_auth_version(),
        "pretty_name" => l.nerd_os(),
        "kernel" => l.nerd_kernel(),
        "hostname" => l.nerd_hostname(),
        "arch" => l.nerd_architecture(),
        "cores" => l.nerd_cores(),
        "pid" => l.nerd_process_id(),
        "rss_bytes" => l.nerd_memory(),
        "client_ip" => l.nerd_seen_as(),
        "client_is_private" => l.nerd_private_network(),
        "host_header" => l.nerd_host_header(),
        "scheme" => l.nerd_scheme(),
        "created_at" => l.nerd_enrolled(),
        "last_used" => l.nerd_last_used(),
        "expires_at" => l.nerd_expires(),
        "modified_at" => l.nerd_modified(),
        "capabilities" => l.nerd_capabilities(),
        _ => return key.replace('_', " "),
    };
    known.into()
}

fn duration(l: Language, s: i64) -> String {
    let (d, h, m) = (s / 86_400, s / 3600 % 24, s / 60 % 60);
    match (d, h, m) {
        (0, 0, 0) => l.nerd_duration_seconds(s),
        (0, 0, m) => l.nerd_duration_minutes(m, s % 60),
        (0, h, m) => l.nerd_duration_hours(h, m),
        _ => l.nerd_duration_days(d, h, m),
    }
}

/// `2026-12-29 07:30`, on the clock of the server.
fn moment(unix: i64, offset: i64) -> String {
    let t = unix + offset;
    let (day, s) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    // Days since 1970 to a date, counting years from March.
    let z = day + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let d = doy - (153 * mp + 2) / 5 + 1;
    format!("{y}-{m:02}-{d:02} {:02}:{:02}", s / 3600, s / 60 % 60)
}

fn plain(l: Language, key: &str, v: &Value, offset: i64) -> String {
    let when = key.ends_with("_at") || matches!(key, "last_used" | "server_time" | "last_run");
    match v {
        Value::Null => "–".into(),
        Value::Bool(true) => l.nerd_yes().into(),
        Value::Bool(false) => l.nerd_no().into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64().map(|n| n as i64) {
            Some(n) if when && n > 1_000_000_000 => moment(n, offset),
            Some(n) if key.ends_with("uptime_seconds") => duration(l, n),
            Some(n) if key.ends_with("_bytes") && n >= 1 << 20 => {
                l.decimal(n as f64 / f64::from(1 << 20)) + " MB"
            }
            Some(n) if key.ends_with("_bytes") && n >= 1 << 10 => {
                l.decimal(n as f64 / f64::from(1 << 10)) + " KB"
            }
            _ => n.to_string(),
        },
        Value::Array(all) if all.is_empty() => l.nerd_none().into(),
        Value::Array(all) => {
            let all: Vec<_> = all.iter().map(|v| plain(l, key, v, offset)).collect();
            all.join(", ")
        }
        Value::Object(o) => {
            let one =
                |(k, v): (&String, &Value)| format!("{}: {}", name(l, k), plain(l, k, v, offset));
            o.iter().map(one).collect::<Vec<_>>().join(", ")
        }
    }
}

/// Of one of many, what it is called.
fn called(o: &Map<String, Value>) -> Option<&str> {
    ["name", "label"].iter().find_map(|k| o.get(*k)?.as_str())
}

pub fn facts(l: Language, all: &Value) -> Vec<Section> {
    let Value::Object(all) = all else {
        return vec![];
    };
    let offset = all
        .get("server")
        .and_then(|s| s["utc_offset_seconds"].as_i64());
    let offset = offset.unwrap_or(0);
    let lines = |o: &Map<String, Value>| -> Vec<Line> {
        o.iter()
            .map(|(k, v)| Line {
                what: name(l, k),
                how: plain(l, k, v, offset),
            })
            .collect()
    };
    let mut out = Vec::new();
    let mut loose = Vec::new();
    for (k, v) in all {
        match v {
            Value::Object(o) => out.push(Section {
                title: name(l, k),
                lines: lines(o),
            }),
            Value::Array(many) if many.iter().any(Value::is_object) => {
                for o in many.iter().filter_map(Value::as_object) {
                    let which = called(o).map(|c| format!(": {c}")).unwrap_or_default();
                    out.push(Section {
                        title: name(l, k) + &which,
                        lines: lines(o),
                    });
                }
            }
            v => loose.push(Line {
                what: name(l, k),
                how: plain(l, k, v, offset),
            }),
        }
    }
    if !loose.is_empty() {
        out.push(Section {
            title: "…".into(),
            lines: loose,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_report_is_read_by_a_person() {
        let all = json!({
            "server": {"version": "5.0.0", "uptime_seconds": 90_061, "utc_offset_seconds": 3600, "started_at": 1_798_527_600},
            "process": {"rss_bytes": 13_002_342, "something_new": null},
            "units": [{"name": "Kitchen", "online": true, "capabilities": {"modes": ["COOL", "HEAT"]}}],
            "machine_uptime_seconds": 59.4,
        });
        let s = facts(Language::En, &all);
        let find = |title: &str, what: &str| {
            let s = s.iter().find(|s| s.title == title).unwrap();
            s.lines.iter().find(|l| l.what == what).unwrap().how.clone()
        };
        assert_eq!(find("Server", "Uptime"), "1d 1h 1m");
        assert_eq!(find("Server", "Started"), "2026-12-29 08:00");
        assert_eq!(find("process", "Memory (RSS)"), "12.4 MB");
        assert_eq!(find("process", "something new"), "–");
        assert_eq!(find("Air conditioners: Kitchen", "online"), "yes");
        assert_eq!(
            find("Air conditioners: Kitchen", "capabilities"),
            "modes: COOL, HEAT"
        );
        assert_eq!(find("…", "Machine uptime"), "59s");
        assert!(facts(Language::Hr, &json!(null)).is_empty());
        assert_eq!(moment(951_782_400, 0), "2000-02-29 00:00");
    }
}
