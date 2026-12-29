//! What a household has set up: a favourite to apply at a touch, a schedule
//! that applies itself, a curve that moves the temperature through the day.
//!
//! The shapes are 4.x's, on the wire and in its file alike.

use serde::{Deserialize, Serialize};

use crate::clock::{self, Minute};
use crate::units::Control;

const NAME: usize = 64;
/// More than a household can keep track of, and an end to a program that
/// keeps adding them.
pub const MOST: usize = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Favourite,
    Schedule,
    Curve,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// 0 is Monday. None at all means every day.
    #[serde(default)]
    pub days: Vec<u8>,
    /// `HH:MM`, on the wall clock of the server.
    pub time: String,
    pub settings: Control,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub time: String,
    pub temperature: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    #[serde(default = "cool")]
    pub operational_mode: String,
    #[serde(default = "auto")]
    pub fan_speed: i64,
    #[serde(default)]
    pub points: Vec<Point>,
}

fn cool() -> String {
    "COOL".into()
}

fn auto() -> i64 {
    102
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// None at all means every unit.
    #[serde(default)]
    pub unit_ids: Vec<String>,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub favourite: Option<Control>,
    #[serde(default)]
    pub schedule: Vec<Entry>,
    #[serde(default)]
    pub curve: Option<Curve>,
    /// The server's to give.
    #[serde(default)]
    pub id: String,
}

impl Program {
    /// Put in order what a client sent, or say what is wrong with it.
    pub fn checked(mut self) -> Result<Program, String> {
        let fits = |c: &Control| c.change().map(|_| ()).map_err(|(_, text)| text);
        let time = |t: &str| {
            clock::minutes(t)
                .map(|_| ())
                .ok_or_else(|| format!("time must be 'HH:MM' (24h), got '{t}'"))
        };
        match self.name.chars().count() {
            0 => return Err("name must not be empty".into()),
            n if n > NAME => {
                return Err(format!("name must be at most {NAME} characters, got {n}"));
            }
            _ => {}
        }
        if let Some(f) = &self.favourite {
            fits(f)?;
        }
        for e in &mut self.schedule {
            if let Some(d) = e.days.iter().find(|d| **d > 6) {
                return Err(format!("days must be 0 (Mon) .. 6 (Sun), got {d}"));
            }
            e.days.sort_unstable();
            e.days.dedup();
            time(&e.time)?;
            fits(&e.settings)?;
        }
        if let Some(c) = &mut self.curve {
            c.operational_mode.make_ascii_uppercase();
            fits(&c.control(None))?;
            for p in &c.points {
                time(&p.time)?;
                if !(16.0..=30.0).contains(&p.temperature) {
                    return Err(format!(
                        "curve temperatures must be between 16 and 30, got {}",
                        p.temperature
                    ));
                }
            }
        }
        Ok(self)
    }

    /// What its schedule asks for at a minute of the wall clock.
    pub fn due(&self, m: Minute) -> impl Iterator<Item = &Entry> {
        self.schedule.iter().filter(move |e| {
            (e.days.is_empty() || e.days.contains(&m.weekday()))
                && clock::minutes(&e.time) == Some(m.of_day())
        })
    }
}

impl Curve {
    /// A curve means "on, in this mode": the temperature alone would do
    /// nothing to a unit that is off.
    pub fn control(&self, target: Option<f64>) -> Control {
        Control {
            power_state: Some(true),
            operational_mode: Some(self.operational_mode.clone()),
            fan_speed: Some(self.fan_speed),
            target_temperature: target,
            ..Control::default()
        }
    }

    /// The temperature at a minute of the day: on the line between the point
    /// before and the point after, and the last point's line leads to the
    /// first one of the next day.
    pub fn at(&self, minute: i64) -> Option<f64> {
        let mut points: Vec<(i64, f64)> = self
            .points
            .iter()
            .filter_map(|p| Some((clock::minutes(&p.time)?, p.temperature)))
            .collect();
        points.sort_by_key(|p| p.0);
        let next = points.iter().position(|p| p.0 > minute).unwrap_or(0);
        let (b, to) = *points.get(next)?;
        let (a, from) = points[(next + points.len() - 1) % points.len()];
        let span = match (b - a).rem_euclid(1440) {
            0 => 1440,
            s => s,
        };
        let part = (minute - a).rem_euclid(1440) as f64 / span as f64;
        // To half degrees, and a quarter goes to the whole one, as Python
        // did when curves were new.
        Some(((from + (to - from) * part) * 2.0).round_ties_even() / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(points: &[(&str, f64)]) -> Curve {
        let points = points
            .iter()
            .map(|(t, d)| Point {
                time: t.to_string(),
                temperature: *d,
            })
            .collect();
        Curve {
            operational_mode: cool(),
            fan_speed: auto(),
            points,
        }
    }

    #[test]
    fn a_curve_goes_round_the_clock() {
        let c = curve(&[("22:00", 26.0), ("08:00", 22.0)]);
        assert_eq!(c.at(8 * 60), Some(22.0));
        assert_eq!(c.at(15 * 60), Some(24.0));
        assert_eq!(c.at(22 * 60), Some(26.0));
        assert_eq!(c.at(3 * 60), Some(24.0), "through midnight");
        assert_eq!(curve(&[]).at(0), None);
        for m in [0, 599, 600, 601, 1439] {
            assert_eq!(curve(&[("10:00", 21.5)]).at(m), Some(21.5));
        }
    }

    /// 4.4.0's own answer for every minute of many curves.
    #[test]
    fn curves_are_as_they_were() {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..200 {
            let n = 1 + next(6);
            let points: Vec<_> = (0..n)
                .map(|_| {
                    let (h, m) = (next(24), next(60));
                    (format!("{h:02}:{m:02}"), 16.0 + next(29) as f64 / 2.0)
                })
                .collect();
            let mut times: Vec<_> = points.iter().map(|p| &p.0).collect();
            times.sort();
            times.dedup();
            if times.len() != points.len() {
                continue; // Two points at one time: no right answer.
            }
            let ours = curve(&points.iter().map(|(t, d)| (&t[..], *d)).collect::<Vec<_>>());
            let theirs: Vec<_> = points
                .iter()
                .map(|(time, temperature)| breeze_store::CurvePoint {
                    time: time.clone(),
                    temperature: *temperature,
                })
                .collect();
            for m in 0..1440 {
                let now = chrono::DateTime::from_timestamp(m * 60, 0)
                    .unwrap()
                    .naive_utc();
                let was = breeze_store::curve_setpoint(&theirs, now);
                assert_eq!(ours.at(m), was, "{points:?} at {m}");
            }
        }
    }

    #[test]
    fn what_a_client_sends_is_put_in_order_or_refused() {
        let read = |v: serde_json::Value| {
            serde_json::from_value::<Program>(v)
                .map_err(|e| e.to_string())
                .and_then(Program::checked)
        };
        let p = read(
            serde_json::json!({"name": "Night", "kind": "schedule", "schedule": [
            {"days": [6, 0, 6], "time": "22:30", "settings": {"power_state": false}}],
            "curve": {"operational_mode": "heat"}}),
        )
        .unwrap();
        assert_eq!(p.schedule[0].days, [0, 6]);
        assert!(p.enabled);
        assert_eq!(p.curve.unwrap().operational_mode, "HEAT");
        for (bad, why) in [
            (serde_json::json!({"name": ""}), "name must not be empty"),
            (
                serde_json::json!({"name": "x".repeat(65)}),
                "name must be at most 64 characters, got 65",
            ),
            (
                serde_json::json!({"name": "x", "schedule": [{"time": "7:30", "settings": {}}]}),
                "time must be 'HH:MM' (24h), got '7:30'",
            ),
            (
                serde_json::json!({"name": "x", "schedule": [{"days": [7], "time": "07:30", "settings": {}}]}),
                "days must be 0 (Mon) .. 6 (Sun), got 7",
            ),
            (
                serde_json::json!({"name": "x", "favourite": {"target_temperature": 12}}),
                "target_temperature must be between 16 and 30",
            ),
            (
                serde_json::json!({"name": "x", "curve": {"operational_mode": "x"}}),
                "Unknown mode: X",
            ),
            (
                serde_json::json!({"name": "x", "curve": {"points": [{"time": "10:00", "temperature": 31}]}}),
                "curve temperatures must be between 16 and 30, got 31",
            ),
        ] {
            assert_eq!(read(bad).unwrap_err(), why);
        }
        assert!(
            read(serde_json::json!({"name": "x", "kind": "party"}))
                .unwrap_err()
                .contains("unknown variant")
        );
    }
}
