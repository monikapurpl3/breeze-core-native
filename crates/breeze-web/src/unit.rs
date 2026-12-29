//! One air conditioner.

use breeze_api::{Abilities, Control, FANS, Kind, Mode, Program, State, Swing, TimerKind, Wish};
use breeze_client::Card;
use breeze_words::Language;
use dioxus::prelude::*;
use serde::Deserialize;

use crate::browser;
use crate::house::{House, refusal};
use crate::parts::{Choice, Dialog, Field, Icon, Sure, Switch};
use crate::when;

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

/// The modes a unit has: all of them, as long as it has not said.
pub fn modes(can: Option<&Abilities>) -> Vec<Mode> {
    let has = |m: &Mode| can.is_none_or(|c| c.operational_modes.contains(m));
    Mode::ALL.iter().copied().filter(has).collect()
}

fn temperature(t: f64) -> Control {
    Control {
        target_temperature: Some(t.clamp(16.0, 30.0)),
        ..Control::default()
    }
}

#[component]
pub fn UnitCard(id: ReadSignal<String>) -> Element {
    let house = use_context::<House>();
    let card = use_memo(move || {
        house
            .cards
            .read()
            .iter()
            .find(|c| c.unit.id == id())
            .cloned()
    });
    let can = use_memo(move || house.can.read().get(&id()).cloned());
    let mut more = use_signal(|| false);
    let mut timing = use_signal(|| false);
    let l = house.words();
    let Some(c) = card() else { return rsx! {} };
    let name = c.unit.name.clone();
    let state = c.state();
    let on = state.as_ref().is_some_and(|s| s.power_state);
    let tone = match &state {
        Some(s) if s.power_state => s.operational_mode.name(),
        _ => "",
    };
    let tell = move |w: Control| house.control(&id.peek(), w);
    let status = match (&state, &c.unit.error) {
        (None, Some(_)) if c.unit.id.is_empty() => String::new(),
        (None, _) if !c.unit.online && c.unit.error.is_some() => l.web_needs_key().into(),
        (None, _) => l.home_tile_connecting().into(),
        (Some(_), _) if !c.unit.online => l.unit_offline_note().into(),
        (Some(s), _) if s.power_state => l.home_tile_on(
            mode_name(l, s.operational_mode),
            house.degrees(s.target_temperature),
        ),
        (Some(s), _) => match s.indoor_temperature {
            Some(t) => l.home_tile_room(house.degrees(t)),
            None => l.state_off().into(),
        },
    };
    rsx! {
        article { class: "unit", "data-tone": tone, "data-away": "{!c.unit.online}", "aria-label": "{name}",
            header {
                div {
                    h2 { "{name}" }
                    p { class: "status", "aria-live": "polite", "{status}" }
                }
                if let Some(s) = &state {
                    button { class: "power", r#type: "button", role: "switch", "aria-checked": "{s.power_state}", "aria-label": "{l.label_power()}, {name}",
                        onclick: move |_| tell(Control::power(!on)),
                        Icon { name: "power" }
                    }
                }
            }
            if let Some(s) = state {
                Target { card: c.clone(), state: s.clone(), onset: move |t| tell(temperature(t)) }
                Choice { label: l.label_mode(), now: Some(s.operational_mode),
                    all: modes(can.read().as_ref()).into_iter().map(|m| (m, mode_name(l, m).to_string(), Some(m.name()))).collect::<Vec<_>>(),
                    onpick: move |m| tell(Control { operational_mode: Some(m), power_state: Some(true), ..Control::default() }),
                }
                Fan { now: s.fan_speed, onset: move |f: u8| tell(Control { fan_speed: Some(f.into()), ..Control::default() }) }
                Extras { state: s.clone(), can: can(), onset: tell }
                Said { card: c.clone(), state: s.clone() }
                div { class: "foot",
                    Timers { id, onopen: move |_| timing.set(true) }
                    button { class: "quiet more", r#type: "button", "aria-expanded": "{more}", onclick: move |_| more.toggle(),
                        {l.web_more()} Icon { name: "down" }
                    }
                }
                if more() {
                    More { id, state: s }
                }
            }
        }
        if timing() {
            TimerDialog { id, name: name.clone(), onclose: move |_| timing.set(false) }
        }
    }
}

/// What went wrong with the last thing somebody asked.
#[component]
fn Said(card: Card, state: State) -> Element {
    let l = use_context::<House>().words();
    let text = match &card.failed {
        Some(f) => Some(f.clone()),
        None if card.refused.is_empty() => None,
        None => Some(refusal(l, &state, &card.refused)),
    };
    rsx! {
        div { role: "status", if let Some(t) = text { p { class: "said", "{t}" } } }
    }
}

// ---- the temperature --------------------------------------------------------------

/// Where temperatures stand on the scale, in percent. It is as long as the
/// settable ones, or longer if the room or the weather is beyond them.
struct Scale {
    from: f64,
    to: f64,
}

impl Scale {
    fn new(readings: [Option<f64>; 2]) -> Scale {
        let real = readings.into_iter().flatten();
        let (from, to) = real.fold((16.0f64, 30.0f64), |(a, b), t| (a.min(t), b.max(t)));
        Scale {
            from: from.floor(),
            to: to.ceil(),
        }
    }

    fn at(&self, t: f64) -> f64 {
        ((t - self.from) / (self.to - self.from) * 100.0).clamp(0.0, 100.0)
    }
}

/// Some sensors that are not there say 255. That is no weather.
fn real(t: Option<f64>) -> Option<f64> {
    t.filter(|t| (-50.0..=80.0).contains(t))
}

/// The target, and the room and the weather around it, on one scale.
#[component]
fn Target(card: Card, state: State, onset: EventHandler<f64>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    // While a finger is on it, it is the finger's.
    let mut held = use_signal(|| None::<f64>);
    let target = held().unwrap_or(state.target_temperature);
    let (indoor, outdoor) = (
        real(state.indoor_temperature),
        real(state.outdoor_temperature),
    );
    let scale = Scale::new([indoor, outdoor]);
    let (a, b) = (scale.at(16.0), scale.at(30.0));
    let gap = indoor.map(|i| (scale.at(i.min(target)), scale.at(i.max(target))));
    let value = move |e: &FormEvent| e.value().parse::<f64>().ok();
    let shown = house.degrees(target);
    rsx! {
        div { class: "target",
            button { class: "step", r#type: "button", "aria-label": l.temp_lower(), disabled: target <= 16.0, onclick: move |_| onset.call(target - 0.5), Icon { name: "minus" } }
            output { class: "big", "aria-live": "polite", "aria-label": l.temp_target_value(&shown), "{shown}" }
            button { class: "step", r#type: "button", "aria-label": l.temp_raise(), disabled: target >= 30.0, onclick: move |_| onset.call(target + 0.5), Icon { name: "plus" } }
        }
        div { class: "scale",
            div { class: "rail" }
            div { class: "reach", left: "{a}%", width: "{b - a}%" }
            if let (Some((from, to)), true) = (gap, state.power_state) {
                div { class: "gap", left: "{from}%", width: "{to - from}%" }
            }
            // As wide as its thumb more, so that the thumb's middle is the value.
            div { class: "hold", left: "calc({a}% - 14px)", width: "calc({b - a}% + 28px)",
                input {
                    r#type: "range",
                    min: "16",
                    max: "30",
                    step: "0.5",
                    value: "{target}",
                    "aria-label": l.temp_target(),
                    "aria-valuetext": "{shown}",
                    oninput: move |e| held.set(value(&e)),
                    onchange: move |e| {
                        held.set(None);
                        if let Some(t) = value(&e) {
                            onset.call(t)
                        }
                    },
                }
            }
            for (t, class, name) in [(indoor, "in", l.temp_indoor_spoken(indoor.map_or(String::new(), |t| house.degrees(t)))), (outdoor, "out", l.temp_outdoor_spoken(outdoor.map_or(String::new(), |t| house.degrees(t))))] {
                if let Some(t) = t {
                    div { class: "mark {class}", left: "{scale.at(t).clamp(9.0, 91.0)}%",
                        i { "aria-hidden": "true" }
                        span { "{name}" }
                    }
                }
            }
        }
    }
}

// ---- the fan, the flaps, the rest -----------------------------------------------------

#[component]
pub fn Fan(now: u8, onset: EventHandler<u8>) -> Element {
    let l = use_context::<House>().words();
    let auto = now > 100;
    rsx! {
        div { class: "fan", role: "group", "aria-label": l.fan_slider_label(),
            span { class: "name", "aria-hidden": "true", {l.label_fan()} }
            div { class: "bars", "data-auto": "{auto}",
                for f in FANS.into_iter().filter(|f| *f <= 100) {
                    button { r#type: "button", "aria-pressed": "{now == f}", "aria-label": fan_name(l, f), title: fan_name(l, f),
                        "data-lit": "{!auto && f <= now}", onclick: move |_| onset.call(f),
                        i { height: "{f}%" }
                    }
                }
            }
            button { class: "auto", r#type: "button", "aria-pressed": "{auto}", onclick: move |_| onset.call(102), {l.fan_auto_pill()} }
        }
    }
}

#[component]
fn Extras(state: State, can: Option<Abilities>, onset: EventHandler<Control>) -> Element {
    let l = use_context::<House>().words();
    let swing = state.swing_mode;
    let (up, side) = (swing.vertical(), swing.horizontal());
    let has = |f: fn(&Abilities) -> bool| can.as_ref().is_none_or(f);
    let all = [
        (
            has(|c| c.supports_eco),
            "eco",
            l.label_eco(),
            state.eco,
            Control {
                eco: Some(!state.eco),
                ..Control::default()
            },
        ),
        (
            has(|c| c.supports_turbo),
            "turbo",
            l.label_turbo(),
            state.turbo,
            Control {
                turbo: Some(!state.turbo),
                ..Control::default()
            },
        ),
        (
            has(|c| c.supports_vertical_swing != Some(false)),
            "vertical",
            l.label_vertical_flap(),
            up,
            Control {
                swing_mode: Some(Swing::of(!up, side)),
                ..Control::default()
            },
        ),
        (
            has(|c| c.supports_horizontal_swing != Some(false)),
            "horizontal",
            l.label_horizontal_flap(),
            side,
            Control {
                swing_mode: Some(Swing::of(up, !side)),
                ..Control::default()
            },
        ),
    ];
    rsx! {
        div { class: "extras",
            for (_, icon, name, on, wish) in all.into_iter().filter(|a| a.0) {
                button { r#type: "button", role: "switch", "aria-checked": "{on}", onclick: move |_| onset.call(wish.clone()), Icon { name: icon } span { "{name}" } }
            }
        }
    }
}

// ---- timers -----------------------------------------------------------------------------

#[component]
fn Timers(id: ReadSignal<String>, onopen: EventHandler<()>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    // Counting down.
    let mut tick = use_signal(browser::now);
    use_future(move || async move {
        loop {
            breeze_client::sleep(10_000).await;
            tick.set(browser::now());
        }
    });
    let timers = house.timers.read();
    let passed = (tick() - timers.0).max(0);
    let mine: Vec<_> = timers
        .1
        .iter()
        .filter(|t| t.unit_ids.is_empty() || t.unit_ids.contains(&id()))
        .cloned()
        .collect();
    let icon = if mine.is_empty() { "timer" } else { "plus" };
    rsx! {
        div { class: "timers",
            for t in mine.iter().cloned() {
                span { class: "chip",
                    Icon { name: "timer" }
                    if t.kind == TimerKind::Sleep {
                        {l.timer_turning_off_in(when::short(l, t.seconds_remaining - passed))}
                    } else {
                        {l.timer_turning_on(when::moment(l, &t))}
                    }
                    button { r#type: "button", "aria-label": if t.kind == TimerKind::Sleep { l.timer_cancel_sleep() } else { l.timer_cancel_start() },
                        onclick: move |_| { let id = t.id.clone(); house.go(|c| async move { c.cancel_timer(&id).await }) },
                        Icon { name: "close" }
                    }
                }
            }
            if mine.len() < 2 {
                button { class: if mine.is_empty() { "quiet" } else { "quiet round" }, r#type: "button", "aria-label": l.unit_timer(), onclick: move |_| onopen.call(()),
                    Icon { name: icon }
                    if mine.is_empty() { {l.unit_timer()} }
                }
            }
        }
    }
}

#[component]
fn TimerDialog(id: ReadSignal<String>, name: String, onclose: EventHandler<()>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let custom = use_signal(String::new);
    let mut day = use_signal(|| "0".to_string());
    let mut time = use_signal(|| "07:00".to_string());
    let set = move |w: Wish| {
        let w = Wish {
            unit_ids: vec![id()],
            ..w
        };
        house.go(move |c| async move { c.set_timer(&w).await.map(|_| ()) });
        onclose.call(());
    };
    let off = move |m: u32| {
        set(Wish {
            minutes: Some(m),
            ..Wish::default()
        })
    };
    let preset = move |m: u32| match (m / 60, m % 60) {
        (0, m) => l.timer_preset_minutes(m),
        (h, 0) => l.timer_preset_hours(h),
        (h, m) => l.timer_preset_hours_minutes(h, m),
    };
    rsx! {
        Dialog { title: "{name}", onclose,
            section {
                h3 { {l.timer_turn_off_later()} }
                p { class: "hint", {l.timer_sleep_idle_blurb(&name)} }
                div { class: "row",
                    for m in [15, 30, 45, 60, 90, 120, 180, 480] {
                        button { class: "quiet", r#type: "button", onclick: move |_| off(m), {preset(m)} }
                    }
                }
                form { class: "row", onsubmit: move |e| { e.prevent_default(); if let Ok(m) = custom.peek().trim().parse() { off(m) } },
                    Field { label: "{l.timer_custom()} ({l.timer_custom_suffix()})", value: custom, kind: "number", hint: l.timer_custom_helper() }
                    button { r#type: "submit", {l.timer_custom_set()} }
                }
            }
            section {
                h3 { {l.timer_turn_on_later()} }
                p { class: "hint", {l.timer_start_idle_blurb(30, &name)} }
                form { class: "row", onsubmit: move |e| {
                        e.prevent_default();
                        set(Wish { days: day.peek().parse().ok(), at: Some(time()), ..Wish::default() });
                    },
                    label { class: "field", span { {l.timer_day_field()} }
                        select { value: "{day}", onchange: move |e| day.set(e.value()),
                            for d in 0..=30i64 {
                                option { value: "{d}", {match d { 0 => l.timer_today().to_string(), 1 => l.timer_tomorrow().to_string(), d => l.timer_in_days(d) }} }
                            }
                        }
                    }
                    label { class: "field", span { {l.timer_picker_help()} }
                        input { r#type: "time", required: true, value: "{time}", oninput: move |e| time.set(e.value()) }
                    }
                    button { r#type: "submit", {l.timer_turn_on_then()} }
                }
            }
        }
    }
}

// ---- more ----------------------------------------------------------------------------------

#[component]
fn More(id: ReadSignal<String>, state: State) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut saving = use_signal(|| false);
    let called = use_signal(String::new);
    let mut save = move |_| {
        let p = Program {
            name: called.peek().trim().to_string(),
            enabled: true,
            unit_ids: vec![id()],
            kind: Kind::Favourite,
            favourite: Some(Control {
                power_state: Some(state.power_state),
                operational_mode: Some(state.operational_mode).filter(|m| *m != Mode::Unknown),
                target_temperature: Some(state.target_temperature),
                fan_speed: Some(state.fan_speed.into())
                    .filter(|f| FANS.iter().any(|k| i64::from(*k) == *f)),
                swing_mode: Some(state.swing_mode).filter(|s| *s != Swing::Unknown),
                eco: Some(state.eco),
                turbo: Some(state.turbo),
                beep: None,
            }),
            schedule: vec![],
            curve: None,
            id: String::new(),
        };
        house.go(move |c| async move {
            let p = c.save(&p).await?;
            house.say(house.words().web_saved_favourite(p.name));
            Ok(())
        });
        saving.set(false);
    };
    rsx! {
        div { class: "beyond",
            Past { id }
            div { class: "row",
                button { class: "quiet", r#type: "button", onclick: move |_| saving.set(true), {l.web_save_favourite()} }
            }
        }
        if saving() {
            Dialog { title: l.web_save_favourite(), onclose: move |_| saving.set(false),
                form { onsubmit: move |e| { e.prevent_default(); if !called.peek().trim().is_empty() { save(()) } },
                    Field { label: l.program_name(), value: called, example: l.program_name_hint_favourite(), autofocus: true }
                    div { class: "row end", button { r#type: "submit", {l.action_save()} } }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
struct Sample {
    t: i64,
    online: bool,
    power_state: bool,
    target_temperature: f64,
    indoor_temperature: Option<f64>,
}

const WIDE: f64 = 600.0;
const HIGH: f64 = 140.0;

/// The room over the last day, and what was asked of the unit while it ran.
#[derive(Debug, PartialEq)]
struct Drawing {
    room: String,
    target: String,
    low: f64,
    high: f64,
}

fn draw(samples: &[Sample], now: i64) -> Option<Drawing> {
    let begin = now - 86_400;
    let all = samples
        .iter()
        .flat_map(|s| {
            [
                real(s.indoor_temperature),
                s.power_state.then_some(s.target_temperature),
            ]
        })
        .flatten();
    let (low, high) = all.fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(t), b.max(t)));
    let rooms = samples.iter().filter_map(|s| real(s.indoor_temperature));
    let (cold, warm) = rooms.fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(t), b.max(t)));
    if cold > warm {
        return None;
    }
    let (low, high) = ((low - 0.5).floor(), (high + 0.5).ceil());
    let x = |t: i64| ((t - begin).max(0) as f64 / 86_400.0 * WIDE * 10.0).round() / 10.0;
    let y = |c: f64| ((high - c) / (high - low) * HIGH * 10.0).round() / 10.0;
    // A value holds until the next one: steps, not slopes. A gap is a gap.
    let line = |of: &dyn Fn(&Sample) -> Option<f64>| {
        let mut path = String::new();
        let mut pen = false;
        for (i, s) in samples.iter().enumerate() {
            let end = samples.get(i + 1).map_or(now, |n| n.t);
            match of(s) {
                Some(c) => {
                    let first = if pen { 'L' } else { 'M' };
                    path += &format!("{first}{} {}H{}", x(s.t), y(c), x(end));
                    pen = true;
                }
                None => pen = false,
            }
        }
        path
    };
    Some(Drawing {
        room: line(&|s| real(s.indoor_temperature).filter(|_| s.online)),
        target: line(&|s| Some(s.target_temperature).filter(|_| s.online && s.power_state)),
        low: cold,
        high: warm,
    })
}

#[component]
fn Past(id: ReadSignal<String>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let past = use_resource(move || async move {
        #[derive(Deserialize)]
        struct Past {
            samples: Vec<Sample>,
        }
        let c = house.client()?;
        let p = c
            .get::<Past>(&format!("/api/units/{}/history", id()))
            .await
            .ok()?;
        draw(&p.samples, browser::now())
    });
    rsx! {
        figure { class: "past",
            figcaption { {l.web_last_day()} }
            match &*past.read() {
                Some(Some(d)) => rsx! {
                    svg { view_box: "0 0 {WIDE} {HIGH}", "preserveAspectRatio": "none", role: "img", "aria-label": l.web_history_summary(house.degrees(d.high), house.degrees(d.low)),
                        for h in 1..4 { path { class: "hour", d: "M{f64::from(h) * WIDE / 4.0} 0V{HIGH}" } }
                        path { class: "wanted", d: "{d.target}" }
                        path { class: "room", d: "{d.room}" }
                    }
                    p { class: "hint", {l.web_history_summary(house.degrees(d.high), house.degrees(d.low))} }
                },
                Some(None) => rsx! { p { class: "hint", {l.web_no_history()} } },
                None => rsx! {},
            }
        }
    }
}

// ---- naming and removing, in the settings ----------------------------------------------------

#[component]
pub fn UnitRow(card: Card) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut naming = use_signal(|| false);
    let mut removing = use_signal(|| false);
    let name = card.unit.name.clone();
    let typed = use_signal(|| name.clone());
    let path = format!("/api/units/{}", card.unit.id);
    let (rename_at, remove_at) = (path.clone(), path);
    rsx! {
        li {
            div { strong { "{name}" } small { "{card.unit.ip}" } }
            div { class: "row",
                button { class: "quiet", r#type: "button", "aria-label": "{l.action_rename()}, {name}", onclick: move |_| naming.set(true), {l.action_rename()} }
                button { class: "quiet", r#type: "button", "aria-label": "{l.action_remove()}, {name}", onclick: move |_| removing.set(true), {l.action_remove()} }
            }
        }
        if naming() {
            Dialog { title: l.home_rename_title(), onclose: move |_| naming.set(false),
                form { onsubmit: move |e| {
                        e.prevent_default();
                        let (path, name) = (rename_at.clone(), typed.peek().clone());
                        house.go(move |c| async move { c.ask::<serde_json::Value>("PATCH", &path, &serde_json::json!({"name": name})).await.map(|_| ()) });
                        naming.set(false);
                    },
                    Field { label: l.home_name_field(), value: typed, autofocus: true }
                    div { class: "row end", button { r#type: "submit", {l.action_save()} } }
                }
            }
        }
        if removing() {
            Sure { title: l.home_remove_title(), body: l.home_remove_body(&name), yes: l.action_remove(), onclose: move |_| removing.set(false),
                onyes: move |_| { let path = remove_at.clone(); house.go(move |c| async move { c.ask::<()>("DELETE", &path, &()).await }) },
            }
        }
    }
}

/// The on/off, for a scene that is being set up.
#[component]
pub fn PowerSwitch(on: bool, onset: EventHandler<bool>) -> Element {
    let l = use_context::<House>().words();
    let label = if on {
        l.scene_switches_on()
    } else {
        l.scene_switches_off()
    };
    let hint = if on {
        l.scene_with_everything_below()
    } else {
        l.scene_settings_still_sent()
    };
    rsx! { Switch { on, label, hint, onset } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_grows_to_what_there_is() {
        let s = Scale::new([Some(24.0), None]);
        assert_eq!((s.at(16.0), s.at(30.0), s.at(23.0)), (0.0, 100.0, 50.0));
        let s = Scale::new([Some(21.5), Some(-4.2)]);
        assert_eq!((s.from, s.to), (-5.0, 30.0));
        assert_eq!(real(Some(255.0)), None);
    }

    #[test]
    fn a_day_is_drawn_in_steps_with_its_gaps() {
        let s = |t, online, on, room| Sample {
            t,
            online,
            power_state: on,
            target_temperature: 24.0,
            indoor_temperature: Some(room),
        };
        let now = 86_400;
        let d = draw(
            &[
                s(-50, true, false, 26.0),
                s(21_600, true, true, 26.0),
                s(43_200, false, true, 26.0),
                s(64_800, true, true, 25.0),
            ],
            now,
        )
        .unwrap();
        assert_eq!((d.low, d.high), (25.0, 26.0));
        assert_eq!(
            d.target,
            "M150 117.5H300M450 117.5H600".replace("117.5", &y_of(24.0))
        );
        assert!(d.room.starts_with("M0 "), "{}", d.room);
        assert_eq!(d.room.matches('M').count(), 2, "gone for a while");
        assert_eq!(draw(&[], now), None);
        assert_eq!(
            draw(
                &[Sample {
                    indoor_temperature: None,
                    ..s(0, true, true, 0.0)
                }],
                now
            ),
            None
        );
    }

    /// From 23 to 27.
    fn y_of(c: f64) -> String {
        format!("{}", (27.0 - c) / 4.0 * HIGH)
    }
}
