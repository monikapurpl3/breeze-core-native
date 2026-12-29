//! Breeze Core's web UI.

// How rsx! writes text.
#![allow(clippy::useless_format)]

mod browser;
mod house;
mod pair;
mod parts;
mod programs;
mod settings;
mod unit;
mod when;

use dioxus::prelude::*;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;

use house::{Door, House};
use parts::Icon;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Programs,
    Settings,
    Nerd,
}

/// The page is in the address, after the `#`: so that "back" goes back.
fn page() -> Page {
    match &browser::window().location().hash().unwrap_or_default()[..] {
        "#programs" => Page::Programs,
        "#settings" => Page::Settings,
        "#nerd" => Page::Nerd,
        _ => Page::Home,
    }
}

fn main() {
    launch(App);
}

#[component]
fn App() -> Element {
    let house = use_context_provider(House::new);
    let mut now = use_signal(page);
    use_hook(move || {
        house.likes.peek().apply();
        let turned = Closure::<dyn FnMut()>::new(move || {
            now.set(page());
            browser::window().scroll_to_with_x_and_y(0.0, 0.0);
        });
        browser::window().set_onhashchange(Some(turned.as_ref().unchecked_ref()));
        turned.forget();
        house.look();
    });
    let l = house.words();
    let door = *house.door.read();
    let note = house.note.read().1.clone();
    rsx! {
        match door {
            Door::Looking => rsx! { main { class: "outside", h1 { "Breeze" } span { class: "waiting" } } },
            Door::Outside { thrown_out } => rsx! { pair::Outside { thrown_out } },
            Door::Inside => rsx! {
                nav { "aria-label": l.web_navigation(),
                    for (p, href, icon, name) in [(Page::Home, "#", "home", l.web_home()), (Page::Programs, "#programs", "programs", l.programs_title()), (Page::Settings, "#settings", "settings", l.settings_title())] {
                        a { href, "aria-current": if now() == p { "page" }, Icon { name: icon } span { "{name}" } }
                    }
                }
                main {
                    div { role: "status", if house.lost.read().is_some() { p { class: "lost", {l.home_offline_banner()} } } }
                    match now() {
                        Page::Home => rsx! { Home {} },
                        Page::Programs => rsx! { programs::Programs {} },
                        Page::Settings => rsx! { settings::Settings {} },
                        Page::Nerd => rsx! { settings::Nerd {} },
                    }
                }
            },
        }
        div { class: "note", role: "status", if let Some(n) = note { p { "{n}" } } }
    }
}

#[component]
fn Home() -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let mut adding = use_signal(|| false);
    let stale = !*house.fresh.read();
    let ids = use_memo(move || {
        house
            .cards
            .read()
            .iter()
            .map(|c| c.unit.id.clone())
            .collect::<Vec<_>>()
    });
    rsx! {
        h1 { class: "unseen", {l.web_units()} }
        div { class: "units", "data-stale": "{stale}", for id in ids() { unit::UnitCard { key: "{id}", id } } }
        if ids.read().is_empty() && !stale {
            div { class: "empty",
                p { {l.home_no_units()} }
                button { r#type: "button", onclick: move |_| adding.set(true), Icon { name: "plus" } {l.home_add_a_unit()} }
            }
        }
        if adding() { settings::AddUnit { onclose: move |_| adding.set(false) } }
    }
}
