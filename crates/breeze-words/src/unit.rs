//! A unit, in words.

use breeze_api::{Mode, State, Swing};

use crate::Language;

pub fn mode_name(l: Language, m: Mode) -> &'static str {
    match m {
        Mode::Auto => l.mode_auto(),
        Mode::Cool => l.mode_cool(),
        Mode::Dry => l.mode_dry(),
        Mode::Heat => l.mode_heat(),
        Mode::FanOnly => l.mode_fan(),
        Mode::Unknown => "?",
    }
}

pub fn fan_name(l: Language, f: u8) -> String {
    match f {
        20 => l.fan_speed_silent().into(),
        40 => l.fan_speed_low().into(),
        60 => l.fan_speed_medium().into(),
        80 => l.fan_speed_high().into(),
        100 => l.fan_speed_max().into(),
        102 => l.fan_speed_auto().into(),
        other => format!("{other} %"),
    }
}

pub fn swing_name(l: Language, s: Swing) -> &'static str {
    match s {
        Swing::Off => l.swing_off(),
        Swing::Vertical => l.swing_vertical(),
        Swing::Horizontal => l.swing_horizontal(),
        Swing::Both => l.swing_both(),
        Swing::Unknown => "?",
    }
}

/// Why a unit did not do what it was asked, as far as that is known.
pub fn refusal(l: Language, s: &State, fields: &[String]) -> String {
    let names: Vec<&str> = fields
        .iter()
        .map(|f| match &f[..] {
            "swing_mode" => l.control_name_swing(),
            "eco" => l.control_name_eco(),
            "turbo" => l.control_name_turbo(),
            "fan_speed" => l.control_name_fan_speed(),
            "target_temperature" => l.control_name_temperature(),
            "operational_mode" => l.control_name_mode(),
            "power_state" => l.control_name_power(),
            _ => l.control_name_change(),
        })
        .collect();
    let what = match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            let mut list = rest[0].to_string();
            for r in &rest[1..] {
                list = l.control_names_list(r, list);
            }
            l.control_names_and(last, list)
        }
        _ => names.first().copied().unwrap_or_default().to_string(),
    };
    let heating = s.operational_mode == Mode::Heat;
    let mut reasons: Vec<&str> = Vec::new();
    for f in fields {
        let r = match (&f[..], heating) {
            ("swing_mode", _) if !s.power_state => l.control_reason_swing_off(),
            ("swing_mode", true) => l.control_reason_swing_heating(),
            ("swing_mode", false) => l.control_reason_swing_wait(),
            ("eco", true) => l.control_reason_eco_heating(),
            ("eco", false) => l.control_reason_eco_modes(),
            ("turbo", _) => l.control_reason_turbo_modes(),
            _ => l.control_reason_other(),
        };
        if !reasons.contains(&r) {
            reasons.push(r);
        }
    }
    l.control_not_applied(reasons.join(" "), what)
}
