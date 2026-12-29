//! Small things every page is made of.

use std::sync::atomic::{AtomicU32, Ordering};

use dioxus::prelude::*;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;
use web_sys::HtmlDialogElement;

use crate::house::House;

/// A drawing in a 24 by 24 box, in the colour of the text around it. Never
/// alone: whatever has one also has a name.
#[component]
pub fn Icon(name: &'static str) -> Element {
    let lines: &[&str] = match name {
        "power" => &["M12 3v9", "M6.3 7a8 8 0 1 0 11.4 0"],
        "AUTO" => &[
            "M4 12a8 8 0 0 1 13.7-5.7L20 8.5",
            "M20 4v4.5h-4.5",
            "M20 12a8 8 0 0 1-13.7 5.7L4 15.5",
            "M4 20v-4.5h4.5",
        ],
        "COOL" => &[
            "M12 2.5v19",
            "M3.8 7.2l16.4 9.6",
            "M20.2 7.2L3.8 16.8",
            "M9.5 4.5L12 7l2.5-2.5",
            "M9.5 19.5L12 17l2.5 2.5",
        ],
        "DRY" => &["M12 3.2c4 4.9 6 7.9 6 10.8a6 6 0 0 1-12 0c0-2.9 2-5.9 6-10.8z"],
        "HEAT" => &[
            "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z",
            "M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.5 1.5M17.2 17.2l1.5 1.5M18.7 5.3l-1.5 1.5M6.8 17.2l-1.5 1.5",
        ],
        "FAN_ONLY" => &[
            "M12 12c-1.2-3.4-.6-8 2.6-8.4 3-.3 3.6 4.4-2.6 8.4z",
            "M12 12c3.6-.7 7.9 1.2 6.6 4.2-1.3 2.7-5.6 1-6.6-4.200z",
            "M12 12c-2.4 2.7-6.6 4.7-8.3 2-1.5-2.6 2.2-5.5 8.3-2z",
        ],
        "eco" => &[
            "M5 19.500C5 10.5 10 5 20 5c0 10-5.5 15-13.5 14",
            "M5 19.500l8-8",
        ],
        "turbo" => &["M13 2.500L5 14h6l-1 7.500L18.5 10H12z"],
        "vertical" => &["M12 4v16", "M8 8l4-4 4 4", "M8 16l4 4 4-4"],
        "horizontal" => &["M4 12h16", "M8 8l-4 4 4 4", "M16 8l4 4-4 4"],
        "timer" => &[
            "M12 6a7.5 7.5 0 1 0 0 15 7.5 7.5 0 0 0 0-15z",
            "M12 10v4l2.5 1.5",
            "M9.5 2.500h5",
        ],
        "down" => &["M6 9.500l6 6 6-6"],
        "close" => &["M6 6l12 12", "M18 6L6 18"],
        "plus" => &["M12 5v14", "M5 12h14"],
        "minus" => &["M5 12h14"],
        "home" => &["M4 11l8-7 8 7", "M6 9.500V20h12V9.5"],
        "programs" => &["M4 5h16v15H4z", "M4 10h16", "M8 2.500V6M16 2.500V6"],
        _ => &[
            "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z",
            "M12 3v2.500M12 18.500V21M4.2 7.500l2.2 1.300M17.6 15.200l2.2 1.300M4.2 16.500l2.2-1.300M17.6 8.800l2.2-1.3",
        ],
    };
    rsx! {
        svg { class: "icon", view_box: "0 0 24 24", "aria-hidden": "true",
            for d in lines { path { d: "{d}" } }
        }
    }
}

/// On or off. The whole of it is the switch, not just the knob.
#[component]
pub fn Switch(
    on: bool,
    label: String,
    #[props(default)] hint: Option<String>,
    #[props(default)] disabled: bool,
    onset: EventHandler<bool>,
) -> Element {
    rsx! {
        button { class: "switch", r#type: "button", role: "switch", "aria-checked": "{on}", "aria-label": "{label}", disabled, onclick: move |_| onset.call(!on),
            span { class: "words",
                span { "{label}" }
                if let Some(h) = hint { small { "{h}" } }
            }
            span { class: "knob", "aria-hidden": "true" }
        }
    }
}

/// One of a few. `now` is the one that is chosen, if one is.
#[component]
pub fn Choice<T: PartialEq + Clone + 'static>(
    label: String,
    now: Option<T>,
    all: Vec<(T, String, Option<&'static str>)>,
    onpick: EventHandler<T>,
) -> Element {
    rsx! {
        div { class: "choice", role: "group", "aria-label": "{label}",
            for (v, name, icon) in all {
                button { r#type: "button", "aria-pressed": "{now.as_ref() == Some(&v)}", title: "{name}", onclick: move |_| onpick.call(v.clone()),
                    if let Some(i) = icon { Icon { name: i } }
                    span { "{name}" }
                }
            }
        }
    }
}

/// The browser's own dialog: it keeps the keyboard inside, closes on Escape,
/// and gives the focus back.
#[component]
pub fn Dialog(title: String, onclose: EventHandler<()>, children: Element) -> Element {
    let house = use_context::<House>();
    let mut element = use_signal(|| None::<HtmlDialogElement>);
    let shown = move |e: MountedEvent| {
        let Some(d) = e
            .downcast::<web_sys::Element>()
            .and_then(|e| e.dyn_ref::<HtmlDialogElement>())
        else {
            return;
        };
        let _ = d.show_modal();
        let closed = Closure::<dyn FnMut()>::new(move || onclose.call(()));
        d.set_onclose(Some(closed.as_ref().unchecked_ref()));
        closed.forget();
        element.set(Some(d.clone()));
    };
    let close = move |_| {
        if let Some(d) = &*element.peek() {
            d.close();
        }
    };
    rsx! {
        dialog { onmounted: shown, "aria-label": "{title}",
            header {
                h2 { "{title}" }
                button { class: "quiet round", r#type: "button", "aria-label": house.words().action_close(), onclick: close, Icon { name: "close" } }
            }
            div { class: "body", {children} }
        }
    }
}

/// "Are you sure?", for what cannot be undone.
#[component]
pub fn Sure(
    title: String,
    body: String,
    yes: String,
    onyes: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let l = use_context::<House>().words();
    rsx! {
        Dialog { title, onclose,
            p { "{body}" }
            div { class: "row end",
                button { class: "quiet", r#type: "button", onclick: move |_| onclose.call(()), {l.action_cancel()} }
                button { class: "danger", r#type: "button", onclick: move |_| { onyes.call(()); onclose.call(()) }, "{yes}" }
            }
        }
    }
}

/// A line of text to type, with its name above it and a word of help below.
#[component]
pub fn Field(
    label: String,
    value: Signal<String>,
    #[props(default)] hint: Option<String>,
    /// What somebody might type, shown until they do.
    #[props(default)]
    example: Option<String>,
    #[props(default)] kind: Option<&'static str>,
    #[props(default)] autofocus: bool,
    #[props(default)] mono: bool,
) -> Element {
    let id = use_hook(|| {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        format!("f{}", COUNT.fetch_add(1, Ordering::Relaxed))
    });
    rsx! {
        div { class: "field",
            label { r#for: "{id}", "{label}" }
            input {
                id: "{id}",
                r#type: kind.unwrap_or("text"),
                class: if mono { "mono" },
                value: "{value}",
                placeholder: example,
                autofocus,
                autocomplete: "off",
                autocapitalize: "off",
                spellcheck: "false",
                "aria-describedby": if hint.is_some() { "{id}h" },
                oninput: move |e| value.set(e.value()),
            }
            if let Some(h) = &hint {
                small { id: "{id}h", "{h}" }
            }
        }
    }
}
