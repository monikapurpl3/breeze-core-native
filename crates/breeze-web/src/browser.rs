//! What this browser keeps: its login, and how its owner likes things.

use breeze_api::Household;
use breeze_client::{Client, Old, Profile, upgrade, upgrade_by};
use breeze_login::keys::Identity;
use breeze_login::{hex, unhex};
use breeze_words::Language;
use js_sys::Uint8Array;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(module = "/js/old.js")]
extern "C" {
    fn old_key_id() -> js_sys::Promise;
    fn old_sign(text: &str) -> js_sys::Promise;
    fn old_forget() -> js_sys::Promise;
}

pub fn window() -> web_sys::Window {
    web_sys::window().expect("a page")
}

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok()?
}

fn get(key: &str) -> Option<String> {
    storage()?.get_item(key).ok()?.filter(|v| !v.is_empty())
}

fn set(key: &str, v: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, v);
    }
}

fn remove(key: &str) {
    if let Some(s) = storage() {
        let _ = s.remove_item(key);
    }
}

/// Seconds, for measuring how long ago something was heard. Never for saying
/// what time it is.
pub fn now() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

/// A moment as this browser's owner writes it.
pub fn moment(unix: i64, l: Language) -> String {
    let d = js_sys::Date::new(&JsValue::from_f64(unix as f64 * 1000.0));
    d.to_locale_string(l.code(), &JsValue::UNDEFINED).into()
}

// ---- how things look ------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
    /// Dark, on nothing at all: for OLED screens.
    Black,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Likes {
    /// `None` is what the browser asks for.
    pub language: Option<String>,
    pub theme: Theme,
    /// Everything's colour comes from this one: `#4fd1c5`.
    pub colour: String,
    pub fahrenheit: bool,
    /// Whether units chirp when they are told something.
    pub beep: bool,
}

pub const COLOURS: [&str; 6] = [
    "#4fd1c5", "#7aa2f7", "#b48ead", "#ec7fa9", "#7bd88f", "#e0af68",
];

impl Default for Likes {
    fn default() -> Likes {
        Likes {
            language: None,
            theme: Theme::System,
            colour: COLOURS[0].into(),
            fahrenheit: false,
            beep: false,
        }
    }
}

impl Likes {
    pub fn load() -> Likes {
        if let Some(l) = get("breeze-likes").and_then(|s| serde_json::from_str(&s).ok()) {
            return l;
        }
        // As the 4.x panel was set.
        let names = ["teal", "indigo", "violet", "rose", "green", "amber"];
        let old = get("meow_ac_palette").unwrap_or_default();
        let colour = match names.iter().position(|n| *n == old) {
            Some(i) => COLOURS[i].to_string(),
            None => get("meow_ac_custom_seed").unwrap_or_else(|| COLOURS[0].into()),
        };
        Likes {
            colour,
            fahrenheit: get("meow_ac_temp_unit").as_deref() == Some("F"),
            beep: get("meow_ac_beep").as_deref() == Some("1"),
            ..Likes::default()
        }
    }

    pub fn save(&self) {
        set(
            "breeze-likes",
            &serde_json::to_string(self).expect("our own types"),
        );
    }

    pub fn language(&self) -> Language {
        if let Some(l) = &self.language {
            return Language::preferred([&l[..]]);
        }
        let all: Vec<String> = window()
            .navigator()
            .languages()
            .iter()
            .filter_map(|l| l.as_string())
            .collect();
        Language::preferred(all.iter().map(|l| &l[..]))
    }

    /// Put the page's own element in order: the style sheet does the rest.
    pub fn apply(&self) {
        let Some(root) = window().document().and_then(|d| d.document_element()) else {
            return;
        };
        let theme = match self.theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::Black => "black",
        };
        let _ = root.set_attribute("data-theme", theme);
        let _ = root.set_attribute("lang", self.language().code());
        if let Some(e) = root.dyn_ref::<web_sys::HtmlElement>() {
            let _ = e.style().set_property("--seed", &self.colour);
        }
    }

    /// `23,5°`, in the owner's unit and language.
    pub fn degrees(&self, celsius: f64) -> String {
        let t = if self.fahrenheit {
            celsius * 9.0 / 5.0 + 32.0
        } else {
            celsius
        };
        self.language().decimal(t) + "°"
    }
}

// ---- the login --------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct Login {
    /// This browser's two keys, as their seeds.
    seed: String,
    profile: Profile,
}

const LOGIN: &str = "breeze-login";
const LAST: &str = "breeze-last";

pub fn save_login(me: &Identity, profile: &Profile) {
    let l = Login {
        seed: hex(me.seed()),
        profile: profile.clone(),
    };
    set(LOGIN, &serde_json::to_string(&l).expect("our own types"));
}

pub fn forget_login() {
    remove(LOGIN);
    remove(LAST);
}

/// The household as it was last seen here, and when.
pub fn last_seen() -> Option<(i64, Household)> {
    get(LAST).and_then(|s| serde_json::from_str(&s).ok())
}

pub fn remember(at: i64, h: &Household) {
    set(
        LAST,
        &serde_json::to_string(&(at, h)).expect("our own types"),
    );
}

/// The household's key, if this browser was ever told.
pub fn api_key() -> Option<String> {
    let l = get(LOGIN).and_then(|s| serde_json::from_str::<Login>(&s).ok());
    l.map(|l| l.profile.api_key).or_else(|| get("meow_ac_key"))
}

/// The client this browser is, if it is one.
pub fn login() -> Option<Client> {
    let l = get(LOGIN).and_then(|s| serde_json::from_str::<Login>(&s).ok())?;
    let me = Identity::from_seed(&unhex(&l.seed)?);
    Client::new(&l.profile, me).ok()
}

/// The client it becomes, if a 4.x panel left a login here.
pub async fn old_login() -> Option<Client> {
    let key = get("meow_ac_key")?;
    let me = Identity::new();
    let id = JsFuture::from(old_key_id()).await.ok()?.as_string();
    let profile = match (id, get("meow_ac_device_token")) {
        (Some(id), _) => {
            let sign = async |text: &str| {
                let s = JsFuture::from(old_sign(text)).await.ok()?;
                Some(Uint8Array::new(&s).to_vec())
            };
            upgrade_by("", &key, &id, sign, &me).await.ok()?
        }
        (None, Some(token)) => upgrade("", &key, &Old::Token(token), &me).await.ok()?,
        (None, None) => return None,
    };
    save_login(&me, &profile);
    remove("meow_ac_device_token");
    let _ = JsFuture::from(old_forget()).await;
    Client::new(&profile, me).ok()
}
