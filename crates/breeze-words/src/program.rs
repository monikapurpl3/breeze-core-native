//! A program, in words.

use breeze_api::{Control, Entry, Kind, Program, Swing};

use crate::Language;
use crate::unit::{fan_name, mode_name, swing_name};
use crate::when;

/// A scene in a line: "cool, 24°, fan auto, flaps both".
pub fn scene(l: Language, fahrenheit: bool, c: &Control) -> String {
    if c.power_state == Some(false) {
        return l.state_off().into();
    }
    let mut all = Vec::new();
    all.extend(c.operational_mode.map(|m| mode_name(l, m).to_string()));
    all.extend(c.target_temperature.map(|t| l.degrees(t, fahrenheit)));
    all.extend(c.fan_speed.map(|f| l.scene_fan(fan_name(l, f as u8))));
    all.extend(
        c.swing_mode
            .filter(|s| *s != Swing::Off)
            .map(|s| l.scene_flaps(swing_name(l, s))),
    );
    all.extend((c.eco == Some(true)).then(|| l.label_eco().into()));
    all.extend((c.turbo == Some(true)).then(|| l.label_turbo().into()));
    if all.is_empty() {
        l.programs_empty_scene().into()
    } else {
        all.join(", ")
    }
}

/// What it does: a line, or one for each of its times.
pub fn summary(l: Language, fahrenheit: bool, p: &Program) -> String {
    match (p.kind, &p.favourite, &p.curve) {
        (Kind::Favourite, Some(f), _) => scene(l, fahrenheit, f),
        (Kind::Favourite, None, _) => l.programs_empty_scene().into(),
        (Kind::Schedule, ..) if p.schedule.is_empty() => l.programs_no_times().into(),
        (Kind::Schedule, ..) => {
            let mut all: Vec<&Entry> = p.schedule.iter().collect();
            all.sort_by_key(|e| breeze_api::minutes(&e.time));
            let one = |e: &&Entry| {
                let what = scene(l, fahrenheit, &e.settings);
                format!("{} {}: {what}", when::days(l, &e.days), e.time)
            };
            all.iter().map(one).collect::<Vec<_>>().join("\n")
        }
        (Kind::Curve, _, Some(c)) if !c.points.is_empty() => {
            let t = c.points.iter().map(|p| p.temperature);
            let (low, high) = t.fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(t), b.max(t)));
            let range =
                l.programs_curve_range(l.degrees(high, fahrenheit), l.degrees(low, fahrenheit));
            format!("{}, {range}", mode_name(l, c.operational_mode))
        }
        (Kind::Curve, ..) => l.programs_no_points().into(),
    }
}

/// The units it is for, by name. One that is gone has none.
pub fn units<'a>(l: Language, p: &Program, name: impl Fn(&str) -> Option<&'a str>) -> String {
    if p.unit_ids.is_empty() {
        return l.program_all_units().into();
    }
    let names: Vec<&str> = p.unit_ids.iter().filter_map(|id| name(id)).collect();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use breeze_api::Mode;

    #[test]
    fn a_schedule_is_told_in_the_order_of_the_day() {
        let entry = |time: &str, on| Entry {
            days: vec![5, 6],
            time: time.into(),
            settings: Control {
                power_state: Some(on),
                operational_mode: Some(Mode::Heat),
                target_temperature: Some(21.5),
                ..Control::default()
            },
        };
        let p = Program {
            name: "P".into(),
            enabled: true,
            unit_ids: vec!["1".into(), "gone".into()],
            kind: Kind::Schedule,
            favourite: None,
            schedule: vec![entry("22:00", false), entry("07:00", true)],
            curve: None,
            id: String::new(),
        };
        assert_eq!(
            summary(Language::En, false, &p),
            "Weekends 07:00: heat, 21.5°\nWeekends 22:00: off"
        );
        assert!(summary(Language::Hr, true, &p).contains("70,7°"));
        let name = |id: &str| (id == "1").then_some("Kitchen");
        assert_eq!(units(Language::En, &p, name), "Kitchen");
    }
}
