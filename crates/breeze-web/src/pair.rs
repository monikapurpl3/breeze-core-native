//! Letting this browser in.

use breeze_client::{Client, Error, Pairing, pair};
use breeze_login::keys::Identity;
use dioxus::prelude::*;

use crate::browser;
use crate::house::House;
use crate::parts::Field;

/// What this browser is called, to start with: "Firefox on Linux".
fn own_name() -> String {
    let agent = browser::window()
        .navigator()
        .user_agent()
        .unwrap_or_default();
    let first =
        |all: &[(&str, &'static str)]| all.iter().find(|(k, _)| agent.contains(k)).map(|(_, n)| *n);
    let what = first(&[
        ("Edg", "Edge"),
        ("OPR", "Opera"),
        ("Firefox", "Firefox"),
        ("Chrome", "Chrome"),
        ("Safari", "Safari"),
    ]);
    let on = first(&[
        ("Android", "Android"),
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Windows", "Windows"),
        ("Mac OS", "macOS"),
        ("Linux", "Linux"),
    ]);
    match (what, on) {
        (Some(w), Some(o)) => format!("{w}, {o}"),
        (w, o) => w.or(o).unwrap_or("Browser").into(),
    }
}

#[component]
pub fn Outside(thrown_out: bool) -> Element {
    let house = use_context::<House>();
    let l = house.words();
    let key = use_signal(|| browser::api_key().unwrap_or_default());
    let name = use_signal(own_name);
    let mut code = use_signal(|| None::<String>);
    let mut wrong = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let begin = move |e: FormEvent| {
        e.prevent_default();
        busy.set(true);
        wrong.set(None);
        spawn(async move {
            let me = Identity::new();
            let (k, n) = (
                key.peek().trim().to_string(),
                name.peek().trim().to_string(),
            );
            let r = wait(&me, &k, &n, code).await;
            code.set(None);
            busy.set(false);
            match r {
                Ok(p) => match p.finish().await {
                    Ok(profile) => {
                        browser::save_login(&me, &profile);
                        match Client::new(&profile, me) {
                            Ok(c) => house.enter(c),
                            Err(e) => wrong.set(Some(e.to_string())),
                        }
                    }
                    Err(e) => wrong.set(Some(e.to_string())),
                },
                Err(Error::Refused { status: 401, .. }) => {
                    wrong.set(Some(l.onboarding_key_rejected().into()))
                }
                Err(e) => wrong.set(Some(e.to_string())),
            }
        });
    };
    rsx! {
        main { class: "outside",
            h1 { "Breeze" }
            if thrown_out { p { class: "said", {l.web_stranger()} } }
            if let Some(c) = code() {
                h2 { {l.pairing_your_code()} }
                p { class: "code", "aria-label": l.pairing_code_spoken(c.chars().map(String::from).collect::<Vec<_>>().join(" ")), "{c}" }
                p { {l.web_approve_how(format!("breeze-core approve {c}"))} }
                span { class: "waiting" }
            } else {
                p { {l.web_intro()} }
                form { onsubmit: begin,
                    Field { label: l.onboarding_access_key(), value: key, mono: true, autofocus: true, hint: l.web_key_helper("breeze-core api-key") }
                    Field { label: l.onboarding_device_name(), value: name }
                    if let Some(w) = wrong() { p { class: "said", role: "alert", "{w}" } }
                    button { r#type: "submit", disabled: busy() || key.read().trim().is_empty(), {l.pairing_title()} }
                }
            }
        }
    }
}

/// Show the code until somebody has approved it.
async fn wait(
    me: &Identity,
    key: &str,
    name: &str,
    mut code: Signal<Option<String>>,
) -> breeze_client::Result<Pairing> {
    let p = pair("", key, name, me).await?;
    code.set(Some(p.code.clone()));
    loop {
        breeze_client::sleep(1_000).await;
        match p.approved().await {
            Ok(true) => return Ok(p),
            // The server may be away for a moment; the code is still good.
            Ok(false) | Err(Error::Unreachable(_)) => {}
            Err(e) => return Err(e),
        }
    }
}
