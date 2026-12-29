//! Favourites, schedules and curves: the list, and setting one up.

use breeze_api::{Control, Curve, Entry, Kind, Mode, Point, Program, Swing, minutes};
use breeze_words::Language;
use breeze_words::unit::{fan_name, mode_name, swing_name};
use breeze_words::when;
use dioxus::prelude::*;

use crate::house::House;
use crate::parts::{Choice, Dialog, Field, Icon, Sure, Switch};
use crate::unit::{Fan, PowerSwitch};

/// A scene in a line: "cool, 24°, fan auto, flaps both".
fn scene(house: House, c: &Control) -> String {
    let l = house.words();
    if c.power_state == Some(false) {
        return l.scene_off().into();
    }
    let mut all = Vec::new();
    all.extend(c.operational_mode.map(|m| mode_name(l, m).to_string()));
    all.extend(c.target_temperature.map(|t| house.degrees(t)));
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

fn summary(house: House, p: &Program) -> String {
    let l = house.words();
    match (p.kind, &p.favourite, &p.curve) {
        (Kind::Favourite, Some(f), _) => scene(house, f),
        (Kind::Favourite, None, _) => l.programs_empty_scene().into(),
        (Kind::Schedule, ..) if p.schedule.is_empty() => l.programs_no_times().into(),
        (Kind::Schedule, ..) => {
            let one = |e: &Entry| {
                format!(
                    "{} {}: {}",
                    when::days(l, &e.days),
                    e.time,
                    scene(house, &e.settings)
                )
            };
            p.schedule.iter().map(one).collect::<Vec<_>>().join("\n")
        }
        (Kind::Curve, _, Some(c)) if !c.points.is_empty() => {
            let t = c.points.iter().map(|p| p.temperature);
            let (low, high) = t.fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(t), b.max(t)));
            let range = l.programs_curve_range(house.degrees(high), house.degrees(low));
            format!("{}, {range}", mode_name(l, c.operational_mode))
        }
        (Kind::Curve, ..) => l.programs_no_points().into(),
    }
}

/// The units it is for, by name.
fn meant(house: House, p: &Program) -> String {
    let l = house.words();
    if p.unit_ids.is_empty() {
        return l.program_all_units().into();
    }
    let cards = house.cards.read();
    let name = |id: &String| {
        cards
            .iter()
            .find(|c| c.unit.id == *id)
            .map(|c| c.unit.name.clone())
    };
    p.unit_ids
        .iter()
        .filter_map(name)
        .collect::<Vec<_>>()
        .join(", ")
}

fn fresh() -> Program {
    Program {
        name: String::new(),
        enabled: true,
        unit_ids: vec![],
        kind: Kind::Favourite,
        favourite: Some(first_scene()),
        schedule: vec![],
        curve: None,
        id: String::new(),
    }
}

fn first_scene() -> Control {
    Control {
        power_state: Some(true),
        operational_mode: Some(Mode::Cool),
        target_temperature: Some(24.0),
        fan_speed: Some(102),
        swing_mode: Some(Swing::Off),
        eco: Some(false),
        turbo: Some(false),
        beep: None,
    }
}

#[component]
pub fn Programs() -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut editing = use_signal(|| None::<Program>);
    let all = house.programs.read().clone();
    rsx! {
        div { class: "title",
            h1 { {l.programs_title()} }
            button { r#type: "button", onclick: move |_| editing.set(Some(fresh())), Icon { name: "plus" } {l.programs_new()} }
        }
        if all.is_empty() {
            div { class: "empty",
                p { strong { {l.programs_empty_title()} } }
                p { {l.programs_empty_favourite()} }
                p { {l.programs_empty_schedule()} }
                p { {l.programs_empty_curve()} }
            }
        }
        for (kind, title) in [(Kind::Favourite, l.programs_group_favourites()), (Kind::Schedule, l.programs_group_schedules()), (Kind::Curve, l.programs_group_curves())] {
            if all.iter().any(|p| p.kind == kind) {
                h2 { class: "group", "{title}" }
                div { class: "programs",
                    for p in all.iter().filter(|p| p.kind == kind).cloned() {
                        ProgramCard { key: "{p.id}", program: p, onedit: move |p| editing.set(Some(p)) }
                    }
                }
            }
        }
        if let Some(p) = editing() {
            Editor { first: p, onclose: move |_| editing.set(None) }
        }
    }
}

#[component]
fn ProgramCard(program: Program, onedit: EventHandler<Program>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut removing = use_signal(|| false);
    let (id, name) = (program.id.clone(), program.name.clone());
    let runs = program.kind != Kind::Favourite;
    let turned = Program {
        enabled: !program.enabled,
        ..program.clone()
    };
    let (apply_id, applied) = (id.clone(), name.clone());
    rsx! {
        article { class: "program", "data-off": "{runs && !program.enabled}",
            header {
                h3 { "{name}" }
                small { {meant(house, &program)} }
            }
            p { class: "summary", {summary(house, &program)} }
            if let Some(c) = program.curve.as_ref().filter(|_| program.kind == Kind::Curve) {
                CurvePicture { curve: c.clone() }
            }
            if runs {
                Switch { on: program.enabled, label: l.program_running(), onset: move |_| { let p = turned.clone(); house.go(move |c| async move { c.save(&p).await.map(|_| ()) }) } }
            }
            div { class: "row",
                if program.kind != Kind::Schedule {
                    button { r#type: "button", "aria-label": l.programs_apply_now_tooltip(&name),
                        onclick: move |_| {
                            let (id, name) = (apply_id.clone(), applied.clone());
                            house.go(move |c| async move {
                                c.apply(&id).await?;
                                house.say(house.words().programs_applied(name));
                                Ok(())
                            })
                        },
                        {l.programs_apply_now()}
                    }
                }
                button { class: "quiet", r#type: "button", "aria-label": "{l.action_edit()}, {name}", onclick: { let p = program.clone(); move |_| onedit.call(p.clone()) }, {l.action_edit()} }
                button { class: "quiet", r#type: "button", "aria-label": "{l.action_delete()}, {name}", onclick: move |_| removing.set(true), {l.action_delete()} }
            }
        }
        if removing() {
            Sure { title: l.programs_delete_title(&name), body: l.programs_delete_body(), yes: l.action_delete(), onclose: move |_| removing.set(false),
                onyes: move |_| { let id = id.clone(); house.go(move |c| async move { c.delete_program(&id).await }) },
            }
        }
    }
}

// ---- setting one up --------------------------------------------------------------------

#[component]
fn Editor(first: Program, onclose: EventHandler<()>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut p = use_signal(|| first.clone());
    let name = use_signal(|| first.name.clone());
    let mut wrong = use_signal(|| None::<String>);
    let kind = p.read().kind;
    let blurb = match kind {
        Kind::Favourite => l.program_blurb_favourite(),
        Kind::Schedule => l.program_blurb_schedule(),
        Kind::Curve => l.program_blurb_curve(),
    };
    let hint = match kind {
        Kind::Favourite => l.program_name_hint_favourite(),
        Kind::Schedule => l.program_name_hint_schedule(),
        Kind::Curve => l.program_name_hint_curve(),
    };
    let turn = move |k: Kind| {
        let mut p = p.write();
        p.kind = k;
        // What the kind needs is there; what another needed is not sent.
        match k {
            Kind::Favourite => {
                p.favourite.get_or_insert_with(first_scene);
            }
            Kind::Curve => {
                p.curve.get_or_insert_with(|| Curve {
                    operational_mode: Mode::Cool,
                    fan_speed: 102,
                    points: vec![],
                });
            }
            Kind::Schedule => {}
        }
    };
    let save = move |e: FormEvent| {
        e.prevent_default();
        let mut done = p.peek().clone();
        done.name = name.peek().trim().to_string();
        let few = done.curve.as_ref().is_none_or(|c| c.points.len() < 2);
        let missing = match done.kind {
            _ if done.name.is_empty() => Some(l.program_needs_name()),
            Kind::Schedule if done.schedule.is_empty() => Some(l.program_needs_time()),
            Kind::Curve if few => Some(l.program_needs_two_points()),
            _ => None,
        };
        if let Some(m) = missing {
            return wrong.set(Some(m.into()));
        }
        match done.kind {
            Kind::Favourite => (done.schedule, done.curve) = (vec![], None),
            Kind::Schedule => (done.favourite, done.curve) = (None, None),
            Kind::Curve => (done.favourite, done.schedule) = (None, vec![]),
        }
        let Some(c) = house.client() else { return };
        spawn(async move {
            match c.save(&done).await {
                Ok(_) => onclose.call(()),
                Err(e) => wrong.set(Some(e.to_string())),
            }
        });
    };
    let title = if first.id.is_empty() {
        l.program_new()
    } else {
        l.program_edit_title()
    };
    rsx! {
        Dialog { title, onclose,
            form { class: "editor", onsubmit: save,
                Choice { label: l.program_kind_label(), now: Some(kind), onpick: turn,
                    all: vec![(Kind::Favourite, l.program_kind_favourite().to_string(), None), (Kind::Schedule, l.program_kind_schedule().to_string(), None), (Kind::Curve, l.program_kind_curve().to_string(), None)],
                }
                p { class: "hint", "{blurb}" }
                Field { label: l.program_name(), value: name, example: hint }
                fieldset { class: "which",
                    legend { {l.program_units()} }
                    label { input { r#type: "checkbox", checked: p.read().unit_ids.is_empty(), onchange: move |_| p.write().unit_ids.clear() } {l.program_all_units()} }
                    for (id, name) in house.cards.read().iter().map(|c| (c.unit.id.clone(), c.unit.name.clone())) {
                        label {
                            input { r#type: "checkbox", checked: p.read().unit_ids.contains(&id),
                                onchange: move |e| {
                                    let ids = &mut p.write().unit_ids;
                                    ids.retain(|i| *i != id);
                                    if e.checked() { ids.push(id.clone()) }
                                },
                            }
                            "{name}"
                        }
                    }
                }
                if kind != Kind::Favourite {
                    Switch { on: p.read().enabled, label: l.program_running(), hint: if kind == Kind::Curve { l.program_off_keeps_curve() } else { l.program_off_keeps_times() }, onset: move |on| p.write().enabled = on }
                }
                match kind {
                    Kind::Favourite => rsx! { Scene { scene: p.read().favourite.clone().unwrap_or_default(), onset: move |s| p.write().favourite = Some(s) } },
                    Kind::Schedule => rsx! { Times { p } },
                    Kind::Curve => rsx! { Points { p } },
                }
                if let Some(w) = wrong() { p { class: "said", role: "alert", "{w}" } }
                div { class: "row end",
                    button { class: "quiet", r#type: "button", onclick: move |_| onclose.call(()), {l.action_cancel()} }
                    button { r#type: "submit", {l.action_save()} }
                }
            }
        }
    }
}

/// All a unit can be told, at once.
#[component]
fn Scene(scene: Control, onset: EventHandler<Control>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let on = scene.power_state != Some(false);
    let swing = scene.swing_mode.unwrap_or(Swing::Off);
    let (up, side) = (swing.vertical(), swing.horizontal());
    let target = scene.target_temperature.unwrap_or(24.0);
    let with = use_callback(move |(w, base): (Control, Control)| {
        let mut s = base;
        s.merge(&w);
        onset.call(s);
    });
    let base = scene.clone();
    let set = move |w: Control| with.call((w, base.clone()));
    // One for each that needs it: they are not copies of a signal.
    let (a, b, c, d, e, f, g, h) = (
        set.clone(),
        set.clone(),
        set.clone(),
        set.clone(),
        set.clone(),
        set.clone(),
        set.clone(),
        set,
    );
    rsx! {
        div { class: "scene",
            PowerSwitch { on, onset: move |on| a(Control::power(on)) }
            Choice { label: l.label_mode(), now: scene.operational_mode, onpick: move |m| b(Control { operational_mode: Some(m), ..Control::default() }),
                all: Mode::ALL.iter().map(|m| (*m, mode_name(l, *m).to_string(), Some(m.name()))).collect::<Vec<_>>(),
            }
            label { class: "slide", span { {l.temp_target()} } output { {house.degrees(target)} }
                input { r#type: "range", min: "16", max: "30", step: "0.5", value: "{target}", "aria-valuetext": house.degrees(target),
                    oninput: move |e| if let Ok(t) = e.value().parse() { c(Control { target_temperature: Some(t), ..Control::default() }) },
                }
            }
            Fan { now: scene.fan_speed.unwrap_or(102) as u8, onset: move |v: u8| d(Control { fan_speed: Some(v.into()), ..Control::default() }) }
            div { class: "extras",
                button { r#type: "button", role: "switch", "aria-checked": "{scene.eco == Some(true)}", onclick: { let v = scene.eco != Some(true); move |_| e(Control { eco: Some(v), ..Control::default() }) }, Icon { name: "eco" } span { {l.label_eco()} } }
                button { r#type: "button", role: "switch", "aria-checked": "{scene.turbo == Some(true)}", onclick: { let v = scene.turbo != Some(true); move |_| f(Control { turbo: Some(v), ..Control::default() }) }, Icon { name: "turbo" } span { {l.label_turbo()} } }
                button { r#type: "button", role: "switch", "aria-checked": "{up}", onclick: move |_| g(Control { swing_mode: Some(Swing::of(!up, side)), ..Control::default() }), Icon { name: "vertical" } span { {l.label_vertical_flap()} } }
                button { r#type: "button", role: "switch", "aria-checked": "{side}", onclick: move |_| h(Control { swing_mode: Some(Swing::of(up, !side)), ..Control::default() }), Icon { name: "horizontal" } span { {l.label_horizontal_flap()} } }
            }
        }
    }
}

#[component]
fn Times(p: Signal<Program>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    // The one that is open: there is room for one.
    let mut open = use_signal(|| p.peek().schedule.is_empty().then_some(0usize));
    let add = move |_| {
        let mut p = p.write();
        p.schedule.push(Entry {
            days: vec![],
            time: "07:00".into(),
            settings: first_scene(),
        });
        open.set(Some(p.schedule.len() - 1));
    };
    let all = p.read().schedule.clone();
    rsx! {
        section { class: "times",
            h3 { {l.program_times()} }
            if all.is_empty() { p { class: "hint", {l.program_no_times_yet()} } }
            for (i, e) in all.into_iter().enumerate() {
                div { class: "time", key: "{i}",
                    div { class: "row",
                        input { r#type: "time", required: true, value: "{e.time}", "aria-label": l.program_time_change(&e.time), oninput: move |v| p.write().schedule[i].time = v.value().chars().take(5).collect() }
                        button { class: "quiet grow", r#type: "button", "aria-expanded": "{open() == Some(i)}", onclick: move |_| open.set((open() != Some(i)).then_some(i)),
                            span { "{when::days(l, &e.days)}: {scene(house, &e.settings)}" } Icon { name: "down" }
                        }
                        button { class: "quiet round", r#type: "button", "aria-label": l.program_delete_time(&e.time), onclick: move |_| { p.write().schedule.remove(i); }, Icon { name: "close" } }
                    }
                    if open() == Some(i) {
                        Days { days: e.days.clone(), onset: move |d| p.write().schedule[i].days = d }
                        Scene { scene: e.settings.clone(), onset: move |s| p.write().schedule[i].settings = s }
                    }
                }
            }
            button { class: "quiet", r#type: "button", onclick: add, Icon { name: "plus" } {l.program_add_time()} }
        }
    }
}

/// The days of the week. None pressed would mean every day, so then all are.
#[component]
fn Days(days: Vec<u8>, onset: EventHandler<Vec<u8>>) -> Element {
    let l = use_context::<House>().words();
    let all = days.is_empty();
    rsx! {
        div { class: "days", role: "group", "aria-label": when::days(l, &days),
            for d in 0..7u8 {
                button { r#type: "button", "aria-pressed": "{all || days.contains(&d)}", "aria-label": when::weekday(l, d.into()),
                    onclick: { let days = days.clone(); move |_| onset.call(turned(&days, d)) },
                    {when::weekday(l, d.into())}
                }
            }
        }
    }
}

fn turned(days: &[u8], d: u8) -> Vec<u8> {
    let mut now: Vec<u8> = if days.is_empty() {
        (0..7).collect()
    } else {
        days.to_vec()
    };
    match now.iter().position(|n| *n == d) {
        Some(i) => drop(now.remove(i)),
        None => now.push(d),
    }
    now.sort_unstable();
    if now.len() == 7 { vec![] } else { now }
}

#[component]
fn Points(p: Signal<Program>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let Some(curve) = p.read().curve.clone() else {
        return rsx! {};
    };
    let mut change = move |f: &dyn Fn(&mut Curve)| {
        if let Some(c) = &mut p.write().curve {
            f(c);
        }
    };
    let add = move |_| {
        change(&|c| {
            let time = free_time(&c.points);
            let at = minutes(&time).unwrap_or(0);
            let temperature = c.at(at).unwrap_or(24.0);
            c.points.push(Point { time, temperature });
            c.points.sort_by(|a, b| a.time.cmp(&b.time));
        })
    };
    rsx! {
        section { class: "times",
            h3 { {l.curve_through_the_day()} }
            CurvePicture { curve: curve.clone() }
            for (i, pt) in curve.points.iter().cloned().enumerate() {
                div { class: "row point", key: "{i}",
                    input { r#type: "time", required: true, value: "{pt.time}", "aria-label": l.curve_point_change_time(&pt.time),
                        onchange: move |v| change(&|c| {
                            c.points[i].time = v.value().chars().take(5).collect();
                            c.points.sort_by(|a, b| a.time.cmp(&b.time));
                        }),
                    }
                    input { r#type: "range", min: "16", max: "30", step: "0.5", value: "{pt.temperature}", "aria-label": l.program_time_change(&pt.time), "aria-valuetext": house.degrees(pt.temperature),
                        oninput: move |v| if let Ok(t) = v.value().parse() { change(&|c| c.points[i].temperature = t) },
                    }
                    output { {house.degrees(pt.temperature)} }
                    button { class: "quiet round", r#type: "button", "aria-label": l.curve_point_delete(&pt.time), onclick: move |_| change(&|c| drop(c.points.remove(i))), Icon { name: "close" } }
                }
            }
            button { class: "quiet", r#type: "button", onclick: add, Icon { name: "plus" } {l.curve_add_point()} }
            h3 { {l.curve_mode_and_fan()} }
            Choice { label: l.label_mode(), now: Some(curve.operational_mode), onpick: move |m| change(&|c| c.operational_mode = m),
                all: Mode::ALL.iter().map(|m| (*m, mode_name(l, *m).to_string(), Some(m.name()))).collect::<Vec<_>>(),
            }
            Fan { now: curve.fan_speed as u8, onset: move |f: u8| change(&|c| c.fan_speed = f.into()) }
        }
    }
}

/// Where the longest stretch without a point is, in its middle.
fn free_time(points: &[Point]) -> String {
    let mut at: Vec<i64> = points.iter().filter_map(|p| minutes(&p.time)).collect();
    at.sort_unstable();
    let m = match at.first() {
        None => 8 * 60,
        Some(first) => {
            let ends = at.iter().skip(1).copied().chain([first + 1440]);
            let widest = at.iter().zip(ends).max_by_key(|(a, b)| b - **a);
            let (a, b) = widest.expect("one at least");
            (a + (b - a) / 2) / 15 * 15 % 1440
        }
    };
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// The curve as the server will follow it, half degrees and all.
#[component]
fn CurvePicture(curve: Curve) -> Element {
    let house = use_context::<House>();
    let l: Language = house.words();
    let t = curve.points.iter().map(|p| p.temperature);
    let (low, high) = t.fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(t), b.max(t)));
    if curve.points.is_empty() {
        return rsx! { p { class: "hint", {l.curve_needs_two_points()} } };
    }
    let (from, to) = (low.min(high - 2.0).floor() - 0.5, high.ceil() + 0.5);
    let y = |t: f64| (to - t) / (to - from) * 100.0;
    let mut path = String::new();
    for m in (0..=1440).step_by(10) {
        if let Some(t) = curve.at(m % 1440) {
            path += &format!("{}{} {:.1}", if m == 0 { 'M' } else { 'L' }, m, y(t));
        }
    }
    rsx! {
        svg { class: "curve", view_box: "0 0 1440 100", "preserveAspectRatio": "none", role: "img", "aria-label": l.curve_chart_summary(curve.points.len() as i64, house.degrees(high), house.degrees(low)),
            for h in 1..4 { path { class: "hour", d: "M{h * 360} 0V100" } }
            path { class: "room", d: "{path}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_turn() {
        assert_eq!(turned(&[], 6), [0, 1, 2, 3, 4, 5]);
        assert!(turned(&[0, 1, 2, 3, 4, 5], 6).is_empty(), "every day");
        assert_eq!(turned(&[4], 1), [1, 4]);
    }

    #[test]
    fn a_new_point_goes_where_there_is_room() {
        let p = |all: &[&str]| {
            free_time(
                &all.iter()
                    .map(|t| Point {
                        time: t.to_string(),
                        temperature: 20.0,
                    })
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(p(&[]), "08:00");
        assert_eq!(p(&["08:00"]), "20:00");
        assert_eq!(p(&["08:00", "20:00", "23:00"]), "14:00");
        assert_eq!(p(&["08:00", "12:00"]), "22:00");
    }
}
