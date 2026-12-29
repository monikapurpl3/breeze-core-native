//! What survives the app being closed.
//!
//! The logins are secrets: they leave here as bytes, which the phone encrypts
//! with a key of its own. The rest is not, and lies in the app's folder, so
//! that the first screen need not wait for the phone to unlock anything.

use std::collections::HashMap;
use std::path::Path;

use breeze_api::Household;
use breeze_client::{Old, Profile};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// How its owner likes the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Likes {
    pub theme: Theme,
    /// Dark on nothing at all, for screens that then switch off.
    pub black: bool,
    pub fahrenheit: bool,
    /// Whether units chirp when they are told something.
    pub beep: bool,
    /// Whether the phone is felt when something is done.
    pub haptics: bool,
    /// A language of its own; `None` is the phone's.
    pub language: Option<String>,
    /// A colour of its own, `0xRRGGBB`; `None` is the wallpaper's.
    pub colour: Option<u32>,
    /// How a palette is made of that colour, by Material's names for it.
    pub palette: String,
    /// Whether each unit says its address, and how long it took to answer.
    pub addresses: bool,
    pub latency: bool,
    /// What else the cat knows, and whether it still says what it always did.
    pub cat_facts: Vec<String>,
    pub usual_cat_facts: bool,
}

impl Default for Likes {
    fn default() -> Likes {
        Likes {
            theme: Theme::System,
            black: false,
            fahrenheit: false,
            beep: false,
            haptics: true,
            language: None,
            colour: None,
            palette: "tonalSpot".into(),
            addresses: false,
            latency: false,
            cat_facts: vec![],
            usual_cat_facts: true,
        }
    }
}

/// Before a list, in the settings of 2.x: how Flutter told one from a text.
const LIST: &str = "VGhpcyBpcyB0aGUgcHJlZml4IGZvciBhIGxpc3Qu!";

impl Likes {
    /// What was set in Breeze 2.x, all of it as texts.
    pub(crate) fn from_2x(m: &HashMap<String, String>) -> Likes {
        let get = |k: &str| m.get(&format!("flutter.{k}")).map(|v| &v[..]);
        let yes = |k: &str, unset: bool| get(k).map_or(unset, |v| v == "true");
        let own = get("internal_colour_source") == Some("custom");
        let colour = get("internal_seed").and_then(|v| v.parse::<i64>().ok());
        let usual = Likes::default();
        Likes {
            theme: match get("pref_theme_mode") {
                Some("light") => Theme::Light,
                Some("dark") => Theme::Dark,
                _ => Theme::System,
            },
            black: yes("pref_pure_black", false),
            fahrenheit: get("pref_temp_unit") == Some("F"),
            beep: yes("pref_beep", false),
            haptics: yes("internal_haptics", true),
            language: get("pref_language").map(Into::into),
            // Where none was picked, it was the teal the app always had.
            colour: own.then(|| (colour.unwrap_or(0x4F_D1C5) & 0xFF_FFFF) as u32),
            palette: get("internal_variant").map_or(usual.palette, Into::into),
            addresses: yes("internal_show_ip", false),
            latency: yes("internal_show_latency", false),
            cat_facts: get("internal_cat_facts")
                .and_then(|v| serde_json::from_str(v.strip_prefix(LIST)?).ok())
                .unwrap_or_default(),
            usual_cat_facts: yes("internal_cat_builtin", true),
        }
    }
}

/// The unit that was looked at last in Breeze 2.x.
pub(crate) fn seen_in_2x(m: &HashMap<String, String>) -> Option<String> {
    m.get("flutter.pref_last_unit_id").cloned()
}

/// What the phone has kept for us, when the app starts.
pub enum Secrets {
    /// What [`crate::Shell::keep`] was last given.
    Kept(Vec<u8>),
    /// What Breeze 2.x kept: its names and values, the logins (`p_<id>_url`)
    /// and the settings (`flutter.pref_beep`).
    From2x(HashMap<String, String>),
    Nothing,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Server {
    pub id: String,
    /// What its owner calls it.
    pub name: String,
    /// What this phone is called there.
    pub label: String,
    pub login: Login,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Login {
    V3 {
        /// Both keys, as their seeds, hex.
        seed: String,
        profile: Profile,
    },
    /// To a 4.x server. Turned into the other one as soon as that is not one
    /// any more.
    Old {
        urls: Vec<String>,
        api_key: String,
        /// v1.
        token: Option<String>,
        /// v2: the key's name at the server, and its seed, hex.
        key: Option<(String, String)>,
    },
}

impl Login {
    pub fn urls(&self) -> &[String] {
        match self {
            Login::V3 { profile, .. } => &profile.urls,
            Login::Old { urls, .. } => urls,
        }
    }

    pub fn version(&self) -> u8 {
        match self {
            Login::V3 { .. } => 3,
            Login::Old { key: Some(_), .. } => 2,
            Login::Old { .. } => 1,
        }
    }

    pub fn old(&self) -> Option<Old> {
        let Login::Old { token, key, .. } = self else {
            return None;
        };
        match (key, token) {
            (Some((id, seed)), _) => Some(Old::Key {
                id: id.clone(),
                seed: breeze_login::unhex(seed)?,
            }),
            (None, Some(t)) => Some(Old::Token(t.clone())),
            (None, None) => None,
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Servers {
    pub all: Vec<Server>,
    pub active: Option<String>,
}

pub(crate) fn new_id() -> String {
    let mut b = [0u8; 6];
    getrandom::fill(&mut b).expect("the system's random source");
    breeze_login::hex(&b)
}

/// `ac.example.org:8420`, to call a server by until somebody names it.
pub(crate) fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split('/').next().unwrap_or(rest)
}

impl Servers {
    pub fn read(s: Secrets) -> Servers {
        match s {
            Secrets::Kept(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Secrets::From2x(m) => Servers::from_2x(&m),
            Secrets::Nothing => Servers::default(),
        }
    }

    pub fn active(&self) -> Option<&Server> {
        let id = self.active.as_ref()?;
        self.all.iter().find(|s| s.id == *id)
    }

    /// Breeze 2.x kept each server's things under names like `p_<id>_url`;
    /// and before 2.2.5 only one server's, without the beginning.
    fn from_2x(m: &HashMap<String, String>) -> Servers {
        use base64::Engine as _;
        let list = |s: Option<&String>| -> Vec<String> {
            s.and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default()
        };
        let read = |id: &str, names: [&str; 7]| -> Option<Server> {
            let get = |i: usize| m.get(names[i]).filter(|v| !v.is_empty()).cloned();
            let (url, api_key) = (get(0)?, get(1)?);
            let label = get(2).unwrap_or_else(|| "Breeze".into());
            // As Dart wrote it: with - and _, and without the = at the end.
            let seed = get(3).and_then(|s| {
                let b = base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(s.trim_end_matches('='))
                    .ok()?;
                (b.len() == 32).then(|| breeze_login::hex(&b))
            });
            let mut urls = vec![url];
            for more in ["fallbacks", "lan_addrs"] {
                for u in list(m.get(&format!("p_{id}_{more}"))) {
                    if !urls.contains(&u) {
                        urls.push(u);
                    }
                }
            }
            Some(Server {
                id: id.into(),
                name: get(6).unwrap_or_else(|| host(&urls[0]).into()),
                label,
                login: Login::Old {
                    urls,
                    api_key,
                    token: get(5),
                    key: get(4).zip(seed),
                },
            })
        };
        let mut all = Vec::new();
        for id in list(m.get("profile_index")) {
            let n: Vec<String> = ["url", "api_key", "label", "seed", "key_id", "token", "name"]
                .iter()
                .map(|f| format!("p_{id}_{f}"))
                .collect();
            let n: [&str; 7] = std::array::from_fn(|i| &n[i][..]);
            all.extend(read(&id, n));
        }
        if all.is_empty() {
            let names = [
                "server_url",
                "api_key",
                "device_label",
                "device_priv_seed",
                "device_key_id",
                "device_token",
                "",
            ];
            all.extend(read("default", names));
        }
        // One without a login is only an address: nothing to keep.
        all.retain(|s| s.login.old().is_some());
        let wanted = m.get("active_profile").cloned();
        let active = wanted.filter(|w| all.iter().any(|s| s.id == *w));
        Servers {
            active: active.or_else(|| all.first().map(|s| s.id.clone())),
            all,
        }
    }
}

/// What was on the screen, for the next start.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Last {
    pub server: String,
    pub name: String,
    /// Unix seconds.
    pub at: i64,
    pub household: Household,
    /// The unit that was looked at.
    pub seen: Option<String>,
}

pub(crate) fn read<T: DeserializeOwned + Default>(dir: &Path, name: &str) -> T {
    let b = std::fs::read(dir.join(name)).ok();
    b.and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Whole or not at all. If it does not work, the next start is a little
/// slower, and that is all.
pub(crate) fn write(dir: &Path, name: &str, v: &impl Serialize) {
    let new = dir.join(format!("{name}.new"));
    let text = serde_json::to_vec(v).expect("our own types");
    if std::fs::write(&new, text).is_ok() {
        let _ = std::fs::rename(&new, dir.join(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(all: &[(&str, &str)]) -> HashMap<String, String> {
        all.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn what_2x_kept_comes_along() {
        // As Dart writes it, which is not the usual base64.
        let seed = "-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_v7-_s";
        let s = Servers::from_2x(&map(&[
            ("profile_index", r#"["default","x1","x2"]"#),
            ("active_profile", "x1"),
            ("p_default_url", "https://ac.example.org"),
            ("p_default_api_key", "k"),
            ("p_default_token", "t"),
            ("p_default_auth_version", "1"),
            ("p_x1_url", "http://10.0.0.2:8420"),
            ("p_x1_api_key", "k2"),
            ("p_x1_label", "Gust-1"),
            ("p_x1_name", "Cabin"),
            ("p_x1_seed", seed),
            ("p_x1_key_id", "id"),
            ("p_x1_fallbacks", r#"["https://far.example.org"]"#),
            ("p_x1_lan_addrs", r#"["http://10.0.0.2:8420"]"#),
            // Never finished pairing.
            ("p_x2_url", "http://10.0.0.3:8420"),
            ("p_x2_api_key", "k3"),
        ]));
        assert_eq!(s.all.len(), 2);
        let a = s.active().unwrap();
        assert_eq!((&a.name[..], &a.label[..]), ("Cabin", "Gust-1"));
        assert_eq!(
            a.login.urls(),
            ["http://10.0.0.2:8420", "https://far.example.org"]
        );
        assert!(
            matches!(a.login.old(), Some(Old::Key { id, seed }) if id == "id" && seed == [0xFB; 32])
        );
        assert_eq!(s.all[0].name, "ac.example.org");
        assert!(matches!(s.all[0].login.old(), Some(Old::Token(t)) if t == "t"));
    }

    #[test]
    fn and_so_does_what_was_set() {
        let l = Likes::from_2x(&map(&[
            ("flutter.pref_theme_mode", "dark"),
            ("flutter.pref_temp_unit", "F"),
            ("flutter.pref_pure_black", "true"),
            ("flutter.pref_language", "hr"),
            ("flutter.internal_haptics", "false"),
            ("flutter.internal_colour_source", "custom"),
            ("flutter.internal_seed", "4283421125"),
            ("flutter.internal_variant", "vibrant"),
            (
                "flutter.internal_cat_facts",
                &format!(r#"{LIST}["Cats, \"mostly\", sleep."]"#),
            ),
        ]));
        let want = Likes {
            theme: Theme::Dark,
            black: true,
            fahrenheit: true,
            haptics: false,
            language: Some("hr".into()),
            colour: Some(0x4F_D1C5),
            palette: "vibrant".into(),
            cat_facts: vec![r#"Cats, "mostly", sleep."#.into()],
            ..Likes::default()
        };
        assert_eq!(l, want);
        assert_eq!(Likes::from_2x(&map(&[])), Likes::default());
    }

    #[test]
    fn and_what_the_first_ones_kept() {
        let s = Servers::from_2x(&map(&[
            ("server_url", "https://ac.example.org:8420/"),
            ("api_key", "k"),
            ("device_token", "t"),
        ]));
        assert_eq!(s.active().unwrap().name, "ac.example.org:8420");
        assert!(Servers::from_2x(&map(&[])).all.is_empty());
    }
}
