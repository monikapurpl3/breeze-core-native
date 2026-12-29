//! How a unit looks to a client, and what a client can ask of it: the same
//! names and shapes as in 4.x.

use std::time::Duration;

use breeze_api::{self as api, Control};
use breeze_unit::abilities::Abilities;
use breeze_unit::link::Trouble;
use breeze_unit::run::{Done, Snapshot, Unit};
use breeze_unit::state::{Change, Mode, Setting, State, Swing};
use serde::Serialize;
use serde_json::{Value, json};

use crate::keep;

/// How long a request waits for a unit that has not said anything yet: the
/// first seconds after a start.
const FIRST: Duration = Duration::from_secs(4);

pub fn mode(m: u8) -> api::Mode {
    match m {
        1 => api::Mode::Auto,
        2 => api::Mode::Cool,
        3 => api::Mode::Dry,
        4 => api::Mode::Heat,
        5 => api::Mode::FanOnly,
        _ => api::Mode::Unknown,
    }
}

pub fn swing(s: u8) -> api::Swing {
    match s {
        0x0 => api::Swing::Off,
        0x3 => api::Swing::Horizontal,
        0xC => api::Swing::Vertical,
        0xF => api::Swing::Both,
        _ => api::Swing::Unknown,
    }
}

/// A [`breeze_api::Unit`] with a state, without copying what is in it.
#[derive(Serialize)]
pub struct View<'a> {
    pub id: String,
    pub name: &'a str,
    pub ip: std::net::IpAddr,
    online: bool,
    power_state: bool,
    operational_mode: api::Mode,
    target_temperature: f64,
    indoor_temperature: Option<f64>,
    outdoor_temperature: Option<f64>,
    fan_speed: u8,
    swing_mode: api::Swing,
    eco: bool,
    turbo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    not_applied: Option<Vec<&'static str>>,
}

/// A [`breeze_api::Unit`] without one.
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
            operational_mode: mode(c.mode),
            target_temperature: f64::from(c.target_half) / 2.0,
            indoor_temperature: s.indoor.map(|t| f64::from(t) / 10.0),
            outdoor_temperature: s.outdoor.map(|t| f64::from(t) / 10.0),
            fan_speed: c.fan,
            swing_mode: swing(c.swing),
            eco: c.eco,
            turbo: c.turbo,
            error: None,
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

    /// The same for whoever is watching: what a unit that is gone did last
    /// is still something to show.
    pub fn last(&self, now: Snapshot) -> Result<View<'_>, Away<'_>> {
        match now {
            Snapshot {
                trouble: Some(t),
                state: Some(s),
            } => Ok(View {
                online: false,
                error: Some(why(t)),
                ..self.view(&s)
            }),
            _ => self.look(now),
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

/// What it asks of a unit, or the words to refuse it with.
pub fn change(c: &Control) -> Result<Change, String> {
    c.check()?;
    let mode = c.operational_mode.map(|m| match m {
        api::Mode::Cool => Mode::Cool,
        api::Mode::Dry => Mode::Dry,
        api::Mode::Heat => Mode::Heat,
        api::Mode::FanOnly => Mode::FanOnly,
        api::Mode::Auto | api::Mode::Unknown => Mode::Auto,
    });
    let swing = c.swing_mode.map(|s| match s {
        api::Swing::Horizontal => Swing::Horizontal,
        api::Swing::Vertical => Swing::Vertical,
        api::Swing::Both => Swing::Both,
        api::Swing::Off | api::Swing::Unknown => Swing::Off,
    });
    Ok(Change {
        power: c.power_state,
        mode,
        target_half: c.target_temperature.map(|t| (t * 2.0) as u8),
        fan: c.fan_speed.map(|f| f as u8),
        swing,
        eco: c.eco,
        turbo: c.turbo,
        beep: c.beep == Some(true),
        ..Change::default()
    })
}

/// Which of the things asked for the unit did not do. Units do refuse:
/// no flap moves while the unit is off, and eco is often for cooling only.
///
/// Against what was *sent*: a value a later request overtook is not the
/// unit refusing anything.
fn not_applied(c: &Control, asked: &Setting, got: &Setting) -> Vec<&'static str> {
    [
        (
            "power_state",
            c.power_state.is_some() && asked.power != got.power,
        ),
        (
            "operational_mode",
            c.operational_mode.is_some() && asked.mode != got.mode,
        ),
        (
            "target_temperature",
            c.target_temperature.is_some() && asked.target_half != got.target_half,
        ),
        ("fan_speed", c.fan_speed.is_some() && asked.fan != got.fan),
        (
            "swing_mode",
            c.swing_mode.is_some() && asked.swing != got.swing,
        ),
        ("eco", c.eco.is_some() && asked.eco != got.eco),
        ("turbo", c.turbo.is_some() && asked.turbo != got.turbo),
    ]
    .into_iter()
    .filter_map(|(name, refused)| refused.then_some(name))
    .collect()
}

pub fn outcome<'a>(c: &Control, unit: &'a keep::Unit, done: &Done) -> View<'a> {
    View {
        not_applied: Some(not_applied(c, &done.asked, &done.state.setting)),
        ..unit.view(&done.state)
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
