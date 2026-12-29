//! How this browser shows things, the units, and who may come in.

use breeze_api::{Device, Found};
use breeze_client::Admin;
use breeze_words::Language;
use dioxus::prelude::*;
use serde_json::{Value, json};

use crate::browser::{self, COLOURS, Likes, Theme};
use crate::house::House;
use crate::parts::{Choice, Dialog, Field, Icon, Sure, Switch};
use crate::unit::UnitRow;

#[component]
pub fn Settings() -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut leaving = use_signal(|| false);
    let about =
        use_resource(
            move || async move { house.client()?.get::<Value>("/api/version").await.ok() },
        );
    rsx! {
        div { class: "title", h1 { {l.settings_title()} } }
        div { class: "panels",
        Looks {}
        Units {}
        Devices {}
        section { class: "panel",
            h2 { {l.settings_server()} }
            if let Some(Some(v)) = &*about.read() {
                p { {l.diag_server_version_detail(v["commit"].as_str().unwrap_or("?"), v["version"].as_str().unwrap_or("?"))} }
                if v["legacy_logins"] == "allow" { p { class: "said", {l.web_legacy_warning()} } }
            }
            div { class: "row",
                a { class: "button quiet", href: "#nerd", {l.nerd_title()} }
                button { class: "quiet", r#type: "button", onclick: move |_| leaving.set(true), {l.settings_repair()} }
            }
        }
        }
        if leaving() {
            Sure { title: l.settings_repair_title(), body: l.settings_repair_body(), yes: l.settings_confirm(), onyes: move |_| house.leave(false), onclose: move |_| leaving.set(false) }
        }
    }
}

fn change(mut house: House, f: impl FnOnce(&mut Likes)) {
    f(&mut house.likes.write());
    let likes = house.likes.peek();
    likes.save();
    likes.apply();
}

#[component]
fn Looks() -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let likes = house.likes.read().clone();
    rsx! {
        section { class: "panel",
            h2 { {l.settings_display()} }
            label { class: "field", span { {l.language()} }
                select { onchange: move |e| change(house, |k| k.language = Some(e.value()).filter(|v| !v.is_empty())),
                    option { value: "", selected: likes.language.is_none(), {l.language_system()} }
                    for x in Language::ALL {
                        option { value: x.code(), lang: x.code(), selected: likes.language.as_deref() == Some(x.code()), {x.own_name()} }
                    }
                }
            }
            Choice { label: l.settings_theme(), now: Some(likes.theme), onpick: move |t| change(house, |k| k.theme = t),
                all: vec![(Theme::System, l.settings_theme_system().to_string(), None), (Theme::Light, l.settings_theme_light().to_string(), None), (Theme::Dark, l.settings_theme_dark().to_string(), None), (Theme::Black, l.settings_pure_black().to_string(), None)],
            }
            div { class: "colours", role: "group", "aria-label": l.web_colour(),
                for (c, name) in COLOURS.into_iter().zip([l.internal_swatch_teal(), l.internal_swatch_blue(), l.internal_swatch_lavender(), l.internal_swatch_pink(), l.internal_swatch_green(), l.internal_swatch_amber()]) {
                    button { r#type: "button", "aria-pressed": "{likes.colour == c}", "aria-label": name, title: name, background_color: c, onclick: move |_| change(house, |k| k.colour = c.into()) }
                }
                input { r#type: "color", value: "{likes.colour}", "aria-label": l.internal_hex_label(), title: l.internal_hex_label(), oninput: move |e| change(house, |k| k.colour = e.value()) }
            }
            Choice { label: l.settings_temp_unit(), now: Some(likes.fahrenheit), onpick: move |f| change(house, |k| k.fahrenheit = f), all: vec![(false, "°C".to_string(), None), (true, "°F".to_string(), None)] }
            Switch { on: likes.beep, label: l.settings_beep(), hint: l.settings_beep_hint(), onset: move |b| change(house, |k| k.beep = b) }
        }
    }
}

// ---- units ------------------------------------------------------------------------------

#[component]
fn Units() -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut adding = use_signal(|| false);
    let cards = house.cards.read().clone();
    rsx! {
        section { class: "panel",
            h2 { {l.web_units()} }
            if cards.is_empty() { p { class: "hint", {l.home_no_units()} } }
            ul { class: "list", for c in cards { UnitRow { key: "{c.unit.id}{c.unit.name}", card: c } } }
            button { class: "quiet", r#type: "button", onclick: move |_| adding.set(true), Icon { name: "plus" } {l.home_add_a_unit()} }
        }
        if adding() { AddUnit { onclose: move |_| adding.set(false) } }
    }
}

#[component]
pub fn AddUnit(onclose: EventHandler<()>) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut ip = use_signal(String::new);
    let (name, token, key) = (
        use_signal(String::new),
        use_signal(String::new),
        use_signal(String::new),
    );
    let (account, password) = (use_signal(String::new), use_signal(String::new));
    let mut wrong = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut found = use_resource(move || async move {
        let c = house.client()?;
        #[derive(serde::Deserialize)]
        struct All {
            candidates: Vec<Found>,
        }
        Some(
            c.get::<All>("/api/units/scan")
                .await
                .map(|a| a.candidates)
                .map_err(|e| e.to_string()),
        )
    });
    let add = move |e: FormEvent| {
        e.prevent_default();
        let Some(c) = house.client() else { return };
        busy.set(true);
        wrong.set(None);
        spawn(async move {
            let some =
                |s: Signal<String>| Some(s.peek().trim().to_string()).filter(|s| !s.is_empty());
            let mut body = json!({"ip": ip.peek().trim(), "name": some(name), "token": some(token), "key": some(key)});
            if let Some(a) = some(account) {
                body["midea_account"] = json!(a);
                body["midea_password"] = json!(*password.peek());
            }
            match c.ask::<Value>("POST", "/api/units", &body).await {
                Ok(v) => {
                    house.say(l.home_added(v["name"].as_str().unwrap_or_default()));
                    onclose.call(());
                }
                Err(e) => wrong.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };
    rsx! {
        Dialog { title: l.home_add_a_unit(), onclose,
            section {
                h3 { {l.home_scan_title()} }
                match &*found.read() {
                    None => rsx! { p { class: "hint", role: "status", {l.home_scanning()} } },
                    Some(Some(Ok(all))) if !all.is_empty() => rsx! {
                        ul { class: "list",
                            for f in all.iter().cloned() {
                                li {
                                    div { strong { "{f.ip}" } small { "{f.ssid}" } }
                                    if f.known && !f.needs_key { small { {l.home_scan_already_added()} } } else {
                                        button { class: "quiet", r#type: "button", "aria-label": "{l.action_add()}, {f.ip}", onclick: move |_| ip.set(f.ip.clone()), {l.action_add()} }
                                    }
                                }
                            }
                        }
                    },
                    Some(Some(Err(e))) => rsx! { p { class: "said", {l.home_scan_failed(e)} } },
                    _ => rsx! { p { class: "hint", {l.home_scan_none_found()} } },
                }
                button { class: "quiet", r#type: "button", disabled: found.read().is_none(), onclick: move |_| { found.clear(); found.restart() }, {l.home_scan_rescan()} }
            }
            form { onsubmit: add,
                h3 { {l.home_add_ip_title()} }
                Field { label: l.home_unit_ip_field(), value: ip, mono: true }
                Field { label: l.home_name_optional_field(), value: name }
                p { class: "hint", {l.app_midea_hint()} }
                Field { label: l.app_midea_account(), value: account }
                Field { label: l.app_midea_password(), value: password, kind: "password" }
                details {
                    summary { {l.app_have_key()} }
                    Field { label: l.web_token(), value: token, mono: true }
                    Field { label: l.web_key(), value: key, mono: true }
                }
                if let Some(w) = wrong() { p { class: "said", role: "alert", "{w}" } }
                div { class: "row end", button { r#type: "submit", disabled: busy() || ip.read().trim().is_empty(), {if busy() { l.home_discovering() } else { l.action_add() }} } }
            }
        }
    }
}

// ---- devices -------------------------------------------------------------------------------

fn admin() -> Option<Admin> {
    Admin::new("", &browser::api_key()?, None).ok()
}

#[component]
fn Devices() -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut code = use_signal(String::new);
    let all = use_resource(move || async move {
        let _ = house.devices.read();
        let me = match house.client() {
            Some(c) => c.get::<Device>("/api/auth/whoami").await.ok().map(|d| d.id),
            None => None,
        };
        Some((admin()?.devices().await.ok()?, me))
    });
    let approve = move |e: FormEvent| {
        e.prevent_default();
        spawn(async move {
            let Some(a) = admin() else { return };
            let typed = code.peek().trim().to_string();
            match a.approve(&typed).await {
                Ok(name) => {
                    house.say(l.web_let_in_done(name));
                    code.set(String::new());
                }
                Err(breeze_client::Error::Refused { status: 404, .. }) => {
                    house.say(l.web_let_in_wrong())
                }
                Err(e) => house.say(e.to_string()),
            }
        });
    };
    rsx! {
        section { class: "panel",
            h2 { {l.web_devices()} }
            match &*all.read() {
                // Only the home network may see and change this.
                Some(None) => rsx! { p { class: "hint", {l.web_only_at_home()} } },
                Some(Some((all, me))) => rsx! {
                    form { class: "row", onsubmit: approve,
                        Field { label: l.web_let_in(), value: code, mono: true, hint: l.web_let_in_hint() }
                        button { r#type: "submit", disabled: code.read().trim().is_empty(), {l.action_add()} }
                    }
                    ul { class: "list",
                        for d in all.iter().cloned() { DeviceRow { key: "{d.id}", me: me.as_ref() == Some(&d.id), device: d } }
                    }
                },
                None => rsx! {},
            }
        }
    }
}

#[component]
fn DeviceRow(device: Device, me: bool) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut removing = use_signal(|| false);
    let (id, name) = (device.id.clone(), device.label.clone());
    let seen = match device.last_used {
        Some(t) => l.web_last_seen(browser::moment(t as i64, l)),
        None => l.web_never_seen().into(),
    };
    let remove = move |_| {
        let id = id.clone();
        spawn(async move {
            let Some(a) = admin() else { return };
            if let Err(e) = a.revoke(&id).await {
                house.say(e.to_string());
            }
        });
    };
    rsx! {
        li {
            div {
                strong { "{name}" }
                small {
                    "{seen}"
                    if me { " · {l.web_this_one()}" }
                    if device.auth_version < 3 { " · {l.web_old_login(device.auth_version)}" }
                }
            }
            button { class: "quiet", r#type: "button", "aria-label": "{l.action_remove()}, {name}", onclick: move |_| removing.set(true), {l.action_remove()} }
        }
        if removing() {
            Sure { title: l.web_remove_device_title(&name), body: l.web_remove_device_body(), yes: l.action_remove(), onyes: remove, onclose: move |_| removing.set(false) }
        }
    }
}

// ---- everything there is to know ------------------------------------------------------------

/// Whatever the server says about itself, as it says it: what it learns to
/// say later is here at once.
#[component]
pub fn Nerd() -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut all = use_resource(move || async move {
        let c = house.client()?;
        Some(
            c.get::<Value>("/api/system")
                .await
                .map_err(|e| e.to_string()),
        )
    });
    let copy = move |_| {
        if let Some(Some(Ok(v))) = &*all.peek() {
            let text = serde_json::to_string_pretty(v).unwrap_or_default();
            let _ = browser::window().navigator().clipboard().write_text(&text);
            house.say(l.nerd_copied());
        }
    };
    rsx! {
        div { class: "title",
            h1 { {l.nerd_title()} }
            div { class: "row",
                button { class: "quiet", r#type: "button", onclick: move |_| all.restart(), {l.nerd_refresh()} }
                button { class: "quiet", r#type: "button", onclick: copy, {l.nerd_copy_all()} }
            }
        }
        match &*all.read() {
            Some(Some(Ok(Value::Object(sections)))) => rsx! {
                for (name, v) in sections.clone() {
                    section { class: "panel facts", h2 { {name.replace('_', " ")} } Facts { v } }
                }
            },
            Some(Some(Err(e))) => rsx! { p { class: "said", {l.nerd_load_failed(e)} } },
            _ => rsx! {},
        }
    }
}

#[component]
fn Facts(v: Value) -> Element {
    match v {
        Value::Object(all) => rsx! {
            dl { for (k, v) in all { dt { {k.replace('_', " ")} } dd { Facts { v } } } }
        },
        Value::Array(all) if all.iter().any(Value::is_object) => {
            rsx! { for v in all { Facts { v } } }
        }
        Value::Array(all) => {
            let words: Vec<String> = all.iter().map(plain).collect();
            rsx! { {words.join(", ")} }
        }
        v => rsx! { {plain(&v)} },
    }
}

fn plain(v: &Value) -> String {
    match v {
        Value::Null => "–".into(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}
