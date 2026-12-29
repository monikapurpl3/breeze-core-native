//! The state log, for whoever asks for one with `BREEZE_STATE_LOG`: a line
//! for every unit, every so often, in a CSV file.
//!
//! The file is opened for each round and closed again, so that logrotate, or
//! a person, can take it away at any time. A unit that is gone has a line that
//! says so and nothing else: a log must not repeat temperatures that nobody
//! measured.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use breeze_unit::run::Snapshot;

use crate::api::App;
use crate::clock::{self, Now};
use crate::keep;
use crate::units::{mode_name, swing_name};

const HEADER: &str =
    "time,epoch,unit_id,name,online,power,mode,target,fan_speed,swing,eco,turbo,indoor,outdoor\n";
pub const LEAST: u64 = 30;

/// `on` is a file in the server's own folder, and so is a bare name.
pub fn path(setting: &str, home: &Path) -> Option<PathBuf> {
    let setting = setting.trim();
    match &setting.to_ascii_lowercase()[..] {
        "" | "0" | "off" | "no" | "false" | "none" => None,
        "1" | "on" | "yes" | "true" => Some(home.join("states.csv")),
        _ => Some(home.join(setting)),
    }
}

/// `300`, `90s`, `5m`, `1h`, in seconds.
pub fn seconds(setting: &str) -> Option<u64> {
    let s = setting.trim();
    let (number, unit) = match s.char_indices().last()? {
        (i, 's') => (&s[..i], 1),
        (i, 'm') => (&s[..i], 60),
        (i, 'h') => (&s[..i], 3600),
        _ => (s, 1),
    };
    number.trim().parse::<u64>().ok()?.checked_mul(unit)
}

/// A name with a comma in quotes, and one that a spreadsheet would take for
/// a formula made harmless: anybody can name a unit.
fn quoted(name: &str) -> String {
    let safe = if name.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };
    let name = format!("{safe}{name}");
    if name.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", name.replace('"', "\"\""))
    } else {
        name
    }
}

fn line(now: Now, unit: &keep::Unit, s: Snapshot) -> String {
    let start = format!(
        "{},{},{},{}",
        clock::spelled(now.wall, "%Y-%m-%d %H:%M:%S"),
        now.unix,
        unit.id,
        quoted(&unit.name)
    );
    let (Some(s), None) = (s.state, s.trouble) else {
        return format!("{start},false,,,,,,,,,\n");
    };
    let c = s.setting;
    let degrees = |t: Option<i16>| {
        t.map(|t| format!("{:.1}", f64::from(t) / 10.0))
            .unwrap_or_default()
    };
    format!(
        "{start},true,{},{},{:.1},{},{},{},{},{},{}\n",
        c.power,
        mode_name(c.mode),
        f64::from(c.target_half) / 2.0,
        c.fan,
        swing_name(c.swing),
        c.eco,
        c.turbo,
        degrees(s.indoor),
        degrees(s.outdoor),
    )
}

fn append(path: &Path, lines: &str) -> io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o640);
    let mut f = o.open(path)?;
    let header = if f.metadata()?.len() == 0 { HEADER } else { "" };
    // In one piece, so that nobody reads half a line.
    f.write_all(format!("{header}{lines}").as_bytes())
}

pub async fn keep(app: Rc<App>, path: PathBuf, every: u64) {
    println!(
        "breeze-core: writing every unit's state to {} every {every} s",
        path.display()
    );
    let mut trouble = String::new();
    loop {
        // At :00, :05, :10, not at wherever the server happened to start.
        let now = clock::unix() as u64;
        tokio::time::sleep(Duration::from_secs(every - now % every)).await;
        let now = Now::read();
        let units = app.house.borrow().all();
        let state = |live: &Option<breeze_unit::run::Unit>| {
            live.as_ref().map(|l| l.now()).unwrap_or_default()
        };
        let lines: String = units.iter().map(|(u, l)| line(now, u, state(l))).collect();
        // Said once when it begins and once when it ends.
        let new = append(&path, &lines)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        if new != trouble {
            match new.is_empty() {
                true => println!("breeze-core: writing to {} again", path.display()),
                false => eprintln!("breeze-core: cannot write {}: {new}", path.display()),
            }
            trouble = new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use breeze_unit::state::State;

    #[test]
    fn settings() {
        let home = Path::new("/var/lib/x");
        assert_eq!(path("on", home), Some(home.join("states.csv")));
        assert_eq!(path("a.csv", home), Some(home.join("a.csv")));
        assert_eq!(path(" Off ", home), None);
        for (s, n) in [
            ("300", 300),
            ("90s", 90),
            ("5m", 300),
            ("1h", 3600),
            (" 2 m ", 120),
        ] {
            assert_eq!(seconds(s), Some(n), "{s}");
        }
        for s in ["", "m", "-5", "5d", "99999999999999999999h"] {
            assert_eq!(seconds(s), None, "{s}");
        }
    }

    #[test]
    fn lines_are_4x_s() {
        let dir = crate::testing::Folder::new();
        let file = dir.join("s.csv");
        let u = |name: &str| keep::Unit {
            id: 7,
            name: name.into(),
            ip: "10.0.0.2".parse().unwrap(),
            port: 6444,
            token: None,
            key: None,
        };
        let now = Now {
            unix: 1_767_000_000,
            wall: 1_767_003_600,
        };
        let on = Snapshot {
            state: State::parse(&[
                0xC0,
                1,
                2 << 5 | 8,
                60,
                0,
                0,
                0,
                0,
                0,
                0x10,
                0,
                93,
                0xFF,
                0,
                0,
                0,
                0,
            ]),
            trouble: None,
        };
        append(&file, &line(now, &u("Bed, room"), on)).unwrap();
        append(&file, &line(now, &u("=1+1"), Snapshot::default())).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "time,epoch,unit_id,name,online,power,mode,target,fan_speed,swing,eco,turbo,indoor,outdoor\n\
             2025-12-29 10:20:00,1767000000,7,\"Bed, room\",true,true,COOL,24.0,60,OFF,true,false,21.5,\n\
             2025-12-29 10:20:00,1767000000,7,'=1+1,false,,,,,,,,,\n"
        );
    }
}
