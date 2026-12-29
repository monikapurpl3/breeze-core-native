//! The household's units, and how they look to a client: the same names and
//! shapes as in 4.x.

use std::time::Duration;

use breeze_unit::abilities::Abilities;
use breeze_unit::link::{Timing, Trouble};
use breeze_unit::run::{Config, Done, Snapshot, Unit};
use breeze_unit::state::{Change, Mode, Setting, State, Swing};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::keep;

/// How long a request waits for a unit that has not said anything yet: the
/// first seconds after a start.
const FIRST: Duration = Duration::from_secs(4);

pub struct Known {
    pub unit: keep::Unit,
    /// Running, if there is a token and key to run it with.
    pub live: Option<Unit>,
}

impl Known {
    pub fn start(unit: keep::Unit) -> Known {
        let secret = |s: &Option<String>| -> Option<Vec<u8>> {
            let s = s.as_deref()?;
            (!s.is_empty() && s.is_ascii() && s.len().is_multiple_of(2)).then(|| {
                (0..s.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
                    .collect()
            })?
        };
        let live = secret(&unit.token)
            .filter(|t| t.len() == 64)
            .zip(secret(&unit.key).and_then(|k| k.try_into().ok()))
            .map(|(token, key)| {
                Unit::start(
                    Config {
                        id: unit.id,
                        at: (unit.ip, unit.port).into(),
                        token,
                        key,
                    },
                    Timing::default(),
                )
            });
        Known { unit, live }
    }
}

pub fn mode_name(m: u8) -> &'static str {
    match m {
        1 => "AUTO",
        2 => "COOL",
        3 => "DRY",
        4 => "HEAT",
        5 => "FAN_ONLY",
        // Never a guess: confidently wrong is worse than visibly unknown.
        _ => "UNKNOWN",
    }
}

pub fn swing_name(s: u8) -> &'static str {
    match s {
        0x0 => "OFF",
        0x3 => "HORIZONTAL",
        0xC => "VERTICAL",
        0xF => "BOTH",
        _ => "UNKNOWN",
    }
}

#[derive(Serialize)]
pub struct View<'a> {
    pub id: String,
    pub name: &'a str,
    pub ip: std::net::IpAddr,
    online: bool,
    power_state: bool,
    operational_mode: &'static str,
    target_temperature: f64,
    indoor_temperature: Option<f64>,
    outdoor_temperature: Option<f64>,
    fan_speed: u8,
    swing_mode: &'static str,
    eco: bool,
    turbo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    not_applied: Option<Vec<&'static str>>,
}

#[derive(Serialize)]
pub struct Away<'a> {
    pub id: String,
    pub name: &'a str,
    pub ip: std::net::IpAddr,
    online: bool,
    error: &'static str,
}

fn why(t: Trouble) -> &'static str {
    match t {
        Trouble::Unreachable => "the unit does not answer: is it switched on, and on the network?",
        Trouble::Refused => "the unit refuses its token and key",
    }
}

pub const NO_KEY: &str = "unit has no V3 token and key configured";

impl keep::Unit {
    pub fn view(&self, s: &State) -> View<'_> {
        let c = s.setting;
        View {
            id: self.id.to_string(),
            name: &self.name,
            ip: self.ip,
            online: true,
            power_state: c.power,
            operational_mode: mode_name(c.mode),
            target_temperature: f64::from(c.target_half) / 2.0,
            indoor_temperature: s.indoor.map(|t| f64::from(t) / 10.0),
            outdoor_temperature: s.outdoor.map(|t| f64::from(t) / 10.0),
            fan_speed: c.fan,
            swing_mode: swing_name(c.swing),
            eco: c.eco,
            turbo: c.turbo,
            not_applied: None,
        }
    }

    pub fn away(&self, error: &'static str) -> Away<'_> {
        Away {
            id: self.id.to_string(),
            name: &self.name,
            ip: self.ip,
            online: false,
            error,
        }
    }

    /// What is known now: its state, or why there is none.
    pub fn look(&self, now: Snapshot) -> Result<View<'_>, Away<'_>> {
        match now {
            Snapshot {
                trouble: Some(t), ..
            } => Err(self.away(why(t))),
            Snapshot { state: Some(s), .. } => Ok(self.view(&s)),
            _ => Err(self.away("not reached yet")),
        }
    }
}

/// What a unit is doing, at once if that is known, or as soon as it has said
/// so for the first time.
pub async fn known(live: &Unit) -> Snapshot {
    let mut news = live.follow();
    let first = news.wait_for(|s| s.state.is_some() || s.trouble.is_some());
    match tokio::time::timeout(FIRST, first).await {
        Ok(Ok(s)) => *s,
        _ => live.now(),
    }
}

// ---- changing one -------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub power_state: Option<bool>,
    pub operational_mode: Option<String>,
    pub target_temperature: Option<f64>,
    pub fan_speed: Option<i64>,
    pub swing_mode: Option<String>,
    pub eco: Option<bool>,
    pub turbo: Option<bool>,
    /// Absent is silent.
    pub beep: Option<bool>,
}

const FANS: [i64; 6] = [20, 40, 60, 80, 100, 102];

impl Control {
    /// What it asks of a unit, or the status and words to refuse it with (the
    /// ones 4.x used: apps show them).
    pub fn change(&self) -> Result<Change, (u16, String)> {
        let target_half = match self.target_temperature {
            Some(t) if !(16.0..=30.0).contains(&t) => {
                return Err((422, "target_temperature must be between 16 and 30".into()));
            }
            Some(t) if (t * 2.0).fract() != 0.0 => {
                return Err((422, "target_temperature must be in 0.5 degree steps".into()));
            }
            t => t.map(|t| (t * 2.0) as u8),
        };
        let fan = match self.fan_speed {
            Some(f) if !FANS.contains(&f) => {
                return Err((422, format!("fan_speed {f} is not one of {FANS:?}")));
            }
            f => f.map(|f| f as u8),
        };
        let mode = match self
            .operational_mode
            .as_deref()
            .map(|m| (m, m.to_uppercase()))
        {
            None => None,
            Some((m, up)) => Some(match up.as_str() {
                "AUTO" => Mode::Auto,
                "COOL" => Mode::Cool,
                "DRY" => Mode::Dry,
                "HEAT" => Mode::Heat,
                "FAN_ONLY" => Mode::FanOnly,
                _ => return Err((400, format!("Unknown mode: {m}"))),
            }),
        };
        let swing = match self.swing_mode.as_deref().map(|m| (m, m.to_uppercase())) {
            None => None,
            Some((m, up)) => Some(match up.as_str() {
                "OFF" => Swing::Off,
                "HORIZONTAL" => Swing::Horizontal,
                "VERTICAL" => Swing::Vertical,
                "BOTH" => Swing::Both,
                _ => return Err((400, format!("Unknown swing mode: {m}"))),
            }),
        };
        let (power, eco, turbo) = (self.power_state, self.eco, self.turbo);
        Ok(Change {
            power,
            mode,
            target_half,
            fan,
            swing,
            eco,
            turbo,
            beep: self.beep == Some(true),
            ..Change::default()
        })
    }

    /// Which of the things asked for the unit did not do. Units do refuse:
    /// no flap moves while the unit is off, and eco is often for cooling only.
    ///
    /// Against what was *sent*: a value a later request overtook is not the
    /// unit refusing anything.
    fn not_applied(&self, asked: &Setting, got: &Setting) -> Vec<&'static str> {
        [
            (
                "power_state",
                self.power_state.is_some() && asked.power != got.power,
            ),
            (
                "operational_mode",
                self.operational_mode.is_some() && asked.mode != got.mode,
            ),
            (
                "target_temperature",
                self.target_temperature.is_some() && asked.target_half != got.target_half,
            ),
            (
                "fan_speed",
                self.fan_speed.is_some() && asked.fan != got.fan,
            ),
            (
                "swing_mode",
                self.swing_mode.is_some() && asked.swing != got.swing,
            ),
            ("eco", self.eco.is_some() && asked.eco != got.eco),
            ("turbo", self.turbo.is_some() && asked.turbo != got.turbo),
        ]
        .into_iter()
        .filter_map(|(name, refused)| refused.then_some(name))
        .collect()
    }

    pub fn outcome<'a>(&self, unit: &'a keep::Unit, done: &Done) -> View<'a> {
        View {
            not_applied: Some(self.not_applied(&done.asked, &done.state.setting)),
            ..unit.view(&done.state)
        }
    }
}

pub fn failed(t: Trouble) -> &'static str {
    why(t)
}

/// What a unit can do, as 4.x said it.
pub fn abilities(id: u64, a: &Abilities) -> Value {
    let pick = |all: &[(&'static str, bool)]| {
        all.iter()
            .filter(|(_, has)| *has)
            .map(|(n, _)| *n)
            .collect::<Vec<_>>()
    };
    let (h, v) = (a.swing_horizontal, a.swing_vertical);
    // Nothing said about flaps is "unknown, show them", not "none".
    let flap = |has: bool| if h || v { json!(has) } else { Value::Null };
    let degrees = |half: u8| {
        if half.is_multiple_of(2) {
            json!(half / 2)
        } else {
            json!(f64::from(half) / 2.0)
        }
    };
    json!({
        "id": id.to_string(),
        "operational_modes": pick(&[("FAN_ONLY", true), ("DRY", a.dry), ("COOL", a.cool), ("HEAT", a.heat), ("AUTO", a.auto)]),
        "swing_modes": pick(&[("OFF", true), ("HORIZONTAL", h), ("VERTICAL", v), ("BOTH", h && v)]),
        "supports_vertical_swing": flap(v),
        "supports_horizontal_swing": flap(h),
        "fan_speeds": pick(&[("SILENT", a.fan[0]), ("LOW", a.fan[1]), ("MEDIUM", a.fan[2]), ("HIGH", a.fan[3]), ("AUTO", a.fan[4]), ("MAX", a.fan_any)]),
        "supports_custom_fan_speed": a.fan_any,
        "min_target_temperature": degrees(a.range_half.0),
        "max_target_temperature": degrees(a.range_half.1),
        "supports_eco": a.eco,
        "supports_turbo": a.turbo,
        "supports_display_control": a.display,
        "supports_freeze_protection": a.freeze_protection,
        "supports_humidity": a.humidity,
        "unrecognised_capability_ids": a.unknown.iter().map(|id| format!("0x{id:04X}")).collect::<Vec<_>>(),
    })
}
