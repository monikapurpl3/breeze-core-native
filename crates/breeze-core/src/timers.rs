//! Things a unit does once: off in half an hour, on again on Monday at 07:00.
//!
//! A unit has at most one of each. Kept as moments, not as times on a clock,
//! so that "in an hour" is an hour even in the night the clocks change.

use breeze_api::{Control, TimerKind as Kind, Wish};
use serde::{Deserialize, Serialize};

use crate::clock::{self, GRACE, Now};

/// "I am going to sleep", not a way to plan. Longer is a program's work.
const MINUTES: u32 = 24 * 60;
/// A long holiday.
const DAYS: u32 = 30;
const UNITS: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub id: String,
    pub kind: Kind,
    /// None at all means every unit.
    pub unit_ids: Vec<String>,
    pub label: String,
    /// Unix seconds.
    pub created: i64,
    pub at: i64,
    pub settings: Control,
}

impl Timer {
    /// The timer a wish asks for. It has to ask for exactly one thing: "you
    /// did not say when" is not "now".
    pub fn new(wish: Wish, id: String, now: Now) -> Result<Timer, String> {
        if wish.unit_ids.len() > UNITS {
            return Err(format!(
                "at most {UNITS} units, got {}",
                wish.unit_ids.len()
            ));
        }
        if let Some(s) = &wish.settings {
            s.check()?;
        }
        let (kind, at, settings) = match (wish.minutes, wish.at.as_deref()) {
            (Some(_), Some(_)) => return Err("give minutes or at, not both".into()),
            (None, None) if wish.days.is_some() => {
                return Err("days needs at (an HH:MM)".into());
            }
            (None, None) => return Err("say when: minutes, or at (with days)".into()),
            (Some(_), None) if wish.days.is_some() => {
                return Err("days goes with at, not with minutes".into());
            }
            (Some(m), None) if !(1..=MINUTES).contains(&m) => {
                return Err(format!("minutes must be between 1 and {MINUTES}, got {m}"));
            }
            (Some(m), None) => {
                let off = wish.settings.unwrap_or_else(|| Control::power(false));
                (Kind::Sleep, now.unix + i64::from(m) * 60, off)
            }
            (None, Some(_)) if wish.settings.is_some() => {
                return Err(
                    "a scheduled start only switches the unit on; settings are for sleep timers"
                        .into(),
                );
            }
            (None, Some(at)) => {
                let days = wish.days.unwrap_or(0);
                if days > DAYS {
                    return Err(format!("days must be between 0 and {DAYS}, got {days}"));
                }
                // A person types "7:30".
                let full = if at.trim().len() == 4 {
                    format!("0{}", at.trim())
                } else {
                    at.trim().into()
                };
                let minutes = breeze_api::minutes(&full)
                    .ok_or_else(|| format!("at must be a time as HH:MM, got {at:?}"))?;
                let day = now.wall.div_euclid(86_400) + i64::from(days);
                let wall = day * 86_400 + minutes * 60;
                let at = clock::moment(wall);
                if at <= now.unix {
                    // Not moved to tomorrow: guessing which day was meant is
                    // how a unit comes on a day early or late.
                    return Err(format!(
                        "{} has already passed on the server's clock",
                        clock::spelled(wall, "%H:%M on %Y-%m-%d")
                    ));
                }
                (Kind::Start, at, Control::power(true))
            }
        };
        Ok(Timer {
            id,
            kind,
            unit_ids: wish.unit_ids,
            label: wish.label,
            created: now.unix,
            at,
            settings,
        })
    }

    /// Too late to still do it. "Off, late" is the safe way to be wrong, for
    /// a day; "on, at some other time" is not.
    pub fn missed(&self, now: i64) -> bool {
        let late = now - self.at;
        match self.kind {
            Kind::Sleep => late > 86_400,
            Kind::Start => late > GRACE,
        }
    }

    /// Whether the two promise something about the same unit, of the same
    /// kind. Then the later one is meant, not both.
    pub fn replaces(&self, old: &Timer) -> bool {
        self.kind == old.kind
            && (self.unit_ids.is_empty()
                || old.unit_ids.is_empty()
                || self.unit_ids.iter().any(|u| old.unit_ids.contains(u)))
    }

    pub fn view(&self, now: i64) -> breeze_api::Timer {
        breeze_api::Timer {
            id: self.id.clone(),
            unit_ids: self.unit_ids.clone(),
            minutes: (self.at - self.created + 59) / 60,
            created_at: clock::text(self.created),
            fires_at: clock::text(self.at),
            seconds_remaining: (self.at - now).max(0),
            settings: self.settings.clone(),
            label: self.label.clone(),
            kind: self.kind,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn wish(v: Value) -> Wish {
        serde_json::from_value(v).unwrap()
    }

    fn at(text: &str) -> Now {
        let wall = clock::read(text).unwrap();
        Now {
            unix: clock::moment(wall),
            wall,
        }
    }

    #[test]
    fn a_wish_has_to_make_sense() {
        let now = at("2026-12-29T17:30:00");
        for (bad, why) in [
            (json!({}), "say when: minutes, or at (with days)"),
            (json!({"days": 1}), "days needs at (an HH:MM)"),
            (
                json!({"minutes": 5, "at": "10:00"}),
                "give minutes or at, not both",
            ),
            (
                json!({"minutes": 5, "days": 1}),
                "days goes with at, not with minutes",
            ),
            (
                json!({"minutes": 0}),
                "minutes must be between 1 and 1440, got 0",
            ),
            (
                json!({"minutes": 1441}),
                "minutes must be between 1 and 1440, got 1441",
            ),
            (
                json!({"days": 31, "at": "10:00"}),
                "days must be between 0 and 30, got 31",
            ),
            (
                json!({"at": "25:00"}),
                "at must be a time as HH:MM, got \"25:00\"",
            ),
            (
                json!({"at": "17:29"}),
                "17:29 on 2026-12-29 has already passed on the server's clock",
            ),
            (
                json!({"at": "18:00", "settings": {}}),
                "a scheduled start only switches the unit on; settings are for sleep timers",
            ),
            (
                json!({"minutes": 5, "settings": {"fan_speed": 1}}),
                "fan_speed 1 is not one of [20, 40, 60, 80, 100, 102]",
            ),
        ] {
            assert_eq!(Timer::new(wish(bad), "x".into(), now).unwrap_err(), why);
        }
    }

    #[test]
    fn when_and_what() {
        let now = at("2026-12-29T17:30:10");
        let t = Timer::new(wish(json!({"minutes": 30})), "a".into(), now).unwrap();
        assert_eq!(
            (t.at - now.unix, t.settings.power_state),
            (1800, Some(false))
        );
        let v = json!(t.view(now.unix + 60));
        assert_eq!(
            (&v["minutes"], &v["seconds_remaining"], &v["settings"]),
            (&json!(30), &json!(1740), &json!({"power_state": false}))
        );
        assert_eq!(v["fires_at"], "2026-12-29T18:00:10");
        let t = Timer::new(wish(json!({"days": 3, "at": "7:05"})), "b".into(), now).unwrap();
        let v = json!(t.view(now.unix));
        assert_eq!(
            (&v["fires_at"], &v["kind"], &v["settings"]),
            (
                &json!("2027-01-01T07:05:00"),
                &json!("start"),
                &json!({"power_state": true})
            )
        );
    }

    #[test]
    fn one_promise_of_a_kind_for_a_unit() {
        let t = |kind, units: &[&str]| Timer {
            id: String::new(),
            kind,
            unit_ids: units.iter().map(|s| s.to_string()).collect(),
            label: String::new(),
            created: 0,
            at: 0,
            settings: Control::default(),
        };
        use Kind::*;
        assert!(t(Sleep, &["1"]).replaces(&t(Sleep, &["2", "1"])));
        assert!(t(Sleep, &["1"]).replaces(&t(Sleep, &[])));
        assert!(t(Sleep, &[]).replaces(&t(Sleep, &["1"])));
        assert!(!t(Sleep, &["1"]).replaces(&t(Sleep, &["2"])));
        assert!(!t(Sleep, &["1"]).replaces(&t(Start, &["1"])));
        assert!(t(Start, &[]).missed(GRACE + 1) && !t(Start, &[]).missed(GRACE));
        assert!(!t(Sleep, &[]).missed(80_000) && t(Sleep, &[]).missed(90_000));
    }
}
