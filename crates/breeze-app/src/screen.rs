//! What there is to show, ready to be drawn. Whoever draws it decides
//! nothing.

use breeze_api::{Mode, Program, Swing};
use breeze_client::Card as Inner;
use breeze_words::{Language, when};
use serde::Serialize;

use crate::asks::Asked;
use crate::keep::Likes;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Nothing is known yet: the logins are still locked.
    #[default]
    Starting,
    Welcome,
    Pairing,
    Home,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Screen {
    pub stage: Stage,
    pub welcome: Welcome,
    pub code: Option<Code>,
    /// The server's name.
    pub server: String,
    /// What is shown is how it was last time.
    pub stale: bool,
    /// Why the server cannot be reached, once that has lasted for a while.
    pub lost: Option<String>,
    /// How many milliseconds a question takes, if somebody wants to know.
    pub took: Option<u64>,
    pub units: Vec<Card>,
    /// The unit that was on the screen last.
    pub seen: Option<String>,
    pub note: Option<Note>,
    pub programs: Vec<ProgramRow>,
    /// Counts up when something that was filled in has been taken: then it
    /// can be put away.
    pub saved: u64,
    pub servers: Vec<ServerRow>,
    pub asked: Asked,
    pub likes: Likes,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Welcome {
    pub url: String,
    /// What this phone is to be called.
    pub label: String,
    pub busy: bool,
    pub error: Option<String>,
    /// Whether there is something to go back to.
    pub adding: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Code {
    /// Empty once it is no longer good.
    pub code: String,
    /// How long it was good for when it was made.
    pub seconds: i64,
    /// The server is a 4.x one: a code is approved there and nowhere else.
    pub old: bool,
}

/// Something to say once. `n` tells two of the same text apart.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub n: u64,
    pub text: String,
    /// Something did not work: worth more time, and to be felt.
    pub bad: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServerRow {
    pub id: String,
    pub name: String,
    pub url: String,
    /// All of them, the one it was paired at first.
    pub urls: Vec<String>,
    pub label: String,
    /// 2 is a login to a server that is still 4.x.
    pub login: u8,
    pub active: bool,
}

/// A favourite, a schedule or a curve.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProgramRow {
    /// As the server has it, to be filled in and sent back.
    pub program: Program,
    /// What it does, a line for each of its times, and for which units.
    pub what: String,
    pub units: String,
}

/// A unit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub online: bool,
    /// Whether anything is known of what it does. If not, the rest is only
    /// there to fill the place.
    pub known: bool,
    /// Something is under way.
    pub busy: bool,
    pub power: bool,
    pub mode: Mode,
    pub target: f64,
    pub indoor: Option<f64>,
    pub outdoor: Option<f64>,
    pub fan: u8,
    pub vertical: bool,
    pub horizontal: bool,
    pub eco: bool,
    pub turbo: bool,
    /// What it has. All of it, as long as it has not said.
    pub modes: Vec<Mode>,
    pub has_eco: bool,
    pub has_turbo: bool,
    pub has_vertical: bool,
    pub has_horizontal: bool,
    pub off_timer: Option<Timer>,
    pub on_timer: Option<Timer>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Timer {
    pub id: String,
    /// `42m`, or `Fri 07:30`: short enough to stand beside a switch.
    pub short: String,
    /// `23:15`, or `tomorrow at 07:30`.
    pub at: String,
}

/// Some sensors that are not there say 255. That is no weather.
fn real(t: Option<f64>) -> Option<f64> {
    t.filter(|t| (-50.0..=80.0).contains(t))
}

impl Card {
    pub(crate) fn new(
        c: &Inner,
        can: Option<&breeze_api::Abilities>,
        timers: &[breeze_api::Timer],
        passed: i64,
        l: Language,
    ) -> Card {
        let state = c.state();
        let s = state.as_ref();
        let swing = s.map_or(Swing::Off, |s| s.swing_mode);
        let mine = |kind| {
            let t = timers.iter().find(|t| {
                t.kind == kind && (t.unit_ids.is_empty() || t.unit_ids.contains(&c.unit.id))
            })?;
            let left = t.seconds_remaining - passed;
            (left > 0).then(|| match kind {
                breeze_api::TimerKind::Sleep => Timer {
                    id: t.id.clone(),
                    short: when::short(l, left),
                    at: when::clock(&t.fires_at).into(),
                },
                breeze_api::TimerKind::Start => Timer {
                    id: t.id.clone(),
                    short: when::soon(l, t),
                    at: when::moment(l, t),
                },
            })
        };
        let has = |f: fn(&breeze_api::Abilities) -> bool| can.is_none_or(f);
        Card {
            id: c.unit.id.clone(),
            name: c.unit.name.clone(),
            ip: c.unit.ip.clone(),
            online: c.unit.online,
            known: s.is_some(),
            busy: c.is_busy(),
            power: s.is_some_and(|s| s.power_state),
            mode: s.map_or(Mode::Auto, |s| s.operational_mode),
            target: s.map_or(22.0, |s| s.target_temperature),
            indoor: real(s.and_then(|s| s.indoor_temperature)),
            outdoor: real(s.and_then(|s| s.outdoor_temperature)),
            fan: s.map_or(102, |s| s.fan_speed),
            vertical: swing.vertical(),
            horizontal: swing.horizontal(),
            eco: s.is_some_and(|s| s.eco),
            turbo: s.is_some_and(|s| s.turbo),
            modes: Mode::ALL
                .iter()
                .copied()
                .filter(|m| can.is_none_or(|c| c.operational_modes.contains(m)))
                .collect(),
            has_eco: has(|c| c.supports_eco),
            has_turbo: has(|c| c.supports_turbo),
            has_vertical: has(|c| c.supports_vertical_swing != Some(false)),
            has_horizontal: has(|c| c.supports_horizontal_swing != Some(false)),
            off_timer: mine(breeze_api::TimerKind::Sleep),
            on_timer: mine(breeze_api::TimerKind::Start),
        }
    }
}
