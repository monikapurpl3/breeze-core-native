//! Telling a unit something.

use serde::{Deserialize, Serialize};

use crate::names;

names! {
    Mode {
        Auto = "AUTO",
        Cool = "COOL",
        Dry = "DRY",
        Heat = "HEAT",
        FanOnly = "FAN_ONLY",
    } or Unknown
}

names! {
    Swing {
        Off = "OFF",
        Horizontal = "HORIZONTAL",
        Vertical = "VERTICAL",
        Both = "BOTH",
    } or Unknown
}

impl Swing {
    pub fn of(vertical: bool, horizontal: bool) -> Swing {
        match (vertical, horizontal) {
            (true, true) => Swing::Both,
            (true, false) => Swing::Vertical,
            (false, true) => Swing::Horizontal,
            (false, false) => Swing::Off,
        }
    }

    pub fn vertical(self) -> bool {
        matches!(self, Swing::Vertical | Swing::Both)
    }

    pub fn horizontal(self) -> bool {
        matches!(self, Swing::Horizontal | Swing::Both)
    }
}

/// The fan's steps, in percent; 102 is "as it sees fit".
pub const FANS: [u8; 6] = [20, 40, 60, 80, 100, 102];

/// The temperatures that can be asked for, in steps of half a degree.
pub const TARGETS: std::ops::RangeInclusive<f64> = 16.0..=30.0;

/// What somebody wants of a unit. Only what is there is changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_state: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operational_mode: Option<Mode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fan_speed: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swing_mode: Option<Swing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eco: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turbo: Option<bool>,
    /// Absent is silent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beep: Option<bool>,
}

impl Control {
    pub fn power(on: bool) -> Control {
        Control {
            power_state: Some(on),
            ..Control::default()
        }
    }

    /// What is wrong with it, if something is.
    pub fn check(&self) -> Result<(), String> {
        if let Some(t) = self.target_temperature {
            if !TARGETS.contains(&t) {
                return Err("target_temperature must be between 16 and 30".into());
            }
            if (t * 2.0).fract() != 0.0 {
                return Err("target_temperature must be in 0.5 degree steps".into());
            }
        }
        if let Some(f) = self.fan_speed
            && !FANS.iter().any(|k| i64::from(*k) == f)
        {
            return Err(format!("fan_speed {f} is not one of {FANS:?}"));
        }
        if self.operational_mode == Some(Mode::Unknown) {
            return Err(format!(
                "operational_mode must be one of {}",
                list(Mode::ALL.iter().map(|m| m.name()))
            ));
        }
        if self.swing_mode == Some(Swing::Unknown) {
            return Err(format!(
                "swing_mode must be one of {}",
                list(Swing::ALL.iter().map(|m| m.name()))
            ));
        }
        Ok(())
    }

    /// Lay a later wish over this one: what it names wins, the rest stays.
    pub fn merge(&mut self, later: &Control) {
        macro_rules! over { ($($f:ident)*) => { $( if later.$f.is_some() { self.$f = later.$f; } )* } }
        over!(power_state operational_mode target_temperature fan_speed swing_mode eco turbo beep);
    }
}

fn list(names: impl Iterator<Item = &'static str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_asked() {
        let read = |s: &str| serde_json::from_str::<Control>(s).unwrap();
        let c = read(
            r#"{"operational_mode": "heat", "target_temperature": 21.5, "fan_speed": 102, "swing_mode": "Both"}"#,
        );
        assert_eq!(c.check(), Ok(()));
        assert_eq!(
            (c.operational_mode, c.swing_mode),
            (Some(Mode::Heat), Some(Swing::Both))
        );
        for (bad, why) in [
            (
                r#"{"target_temperature": 15.5}"#,
                "target_temperature must be between 16 and 30",
            ),
            (
                r#"{"target_temperature": 21.3}"#,
                "target_temperature must be in 0.5 degree steps",
            ),
            (
                r#"{"fan_speed": 55}"#,
                "fan_speed 55 is not one of [20, 40, 60, 80, 100, 102]",
            ),
            (
                r#"{"operational_mode": "FREEZE"}"#,
                "operational_mode must be one of AUTO, COOL, DRY, HEAT, FAN_ONLY",
            ),
            (
                r#"{"swing_mode": "x"}"#,
                "swing_mode must be one of OFF, HORIZONTAL, VERTICAL, BOTH",
            ),
        ] {
            assert_eq!(read(bad).check().unwrap_err(), why);
        }
        let mut a = read(r#"{"fan_speed": 40, "eco": true}"#);
        a.merge(&read(r#"{"fan_speed": 60}"#));
        assert_eq!((a.fan_speed, a.eco), (Some(60), Some(true)));
    }
}
