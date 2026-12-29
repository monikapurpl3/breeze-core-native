//! What a unit is, does, and can do; and the devices that may ask.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{Mode, Program, Swing, Timer};

/// A unit, and what is known of it now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub id: String,
    pub name: String,
    pub ip: String,
    #[serde(default)]
    pub online: bool,
    /// Why it is not, for a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What it does, or did when it was last heard of.
    #[serde(flatten)]
    pub state: Option<State>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub power_state: bool,
    pub operational_mode: Mode,
    pub target_temperature: f64,
    pub indoor_temperature: Option<f64>,
    pub outdoor_temperature: Option<f64>,
    pub fan_speed: u8,
    pub swing_mode: Swing,
    pub eco: bool,
    pub turbo: bool,
    /// After a change: what the unit was asked for and did not do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_applied: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Abilities {
    pub operational_modes: Vec<Mode>,
    pub swing_modes: Vec<Swing>,
    /// `None` is "it did not say": then the control is shown.
    pub supports_vertical_swing: Option<bool>,
    pub supports_horizontal_swing: Option<bool>,
    pub fan_speeds: Vec<String>,
    pub min_target_temperature: f64,
    pub max_target_temperature: f64,
    pub supports_eco: bool,
    pub supports_turbo: bool,
}

/// Everything a screen shows, as it is now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Household {
    pub units: Vec<Unit>,
    /// By the unit's id, for the ones that have said.
    pub abilities: HashMap<String, Abilities>,
    pub programs: Vec<Program>,
    pub timers: Vec<Timer>,
    /// Where the server can be reached at home, without a name.
    pub addresses: Vec<String>,
}

/// A unit that answered a scan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub id: String,
    pub ip: String,
    pub port: u16,
    /// Whether the household has it already.
    pub known: bool,
    /// The unit's own Wi-Fi name.
    pub ssid: String,
    /// It is in, but without the key it obeys: adding it again brings one.
    #[serde(default)]
    pub needs_key: bool,
    /// `V3` ones need a token and a key.
    pub version: String,
}

/// A device that may log in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    #[serde(rename = "token_id")]
    pub id: String,
    pub label: String,
    pub auth_version: u8,
    /// Unix seconds.
    pub created_at: u64,
    pub last_used: Option<u64>,
    #[serde(default)]
    pub expires_at: Option<u64>,
    /// The version of the login it came from, if it is an upgraded one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgraded_from: Option<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_is_gone_may_still_have_a_state() {
        let gone =
            r#"{"id": "1", "name": "A", "ip": "10.0.0.2", "online": false, "error": "gone"}"#;
        let u: Unit = serde_json::from_str(gone).unwrap();
        assert_eq!(
            (u.online, u.state, u.error.as_deref()),
            (false, None, Some("gone"))
        );
        let here = r#"{"id": "1", "name": "A", "ip": "10.0.0.2", "online": true, "power_state": true, "operational_mode": "SELF_CLEAN",
            "target_temperature": 24.0, "indoor_temperature": 21.5, "outdoor_temperature": null, "fan_speed": 102, "swing_mode": "OFF", "eco": false, "turbo": false}"#;
        let s = serde_json::from_str::<Unit>(here).unwrap().state.unwrap();
        assert_eq!(
            (s.operational_mode, s.indoor_temperature),
            (Mode::Unknown, Some(21.5))
        );
    }
}
