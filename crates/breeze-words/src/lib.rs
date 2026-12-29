//! Everything Breeze says to a person, in seven languages.
//!
//! `Language::Hr.home_no_units()` is a message; the ones that are told
//! something take it in the alphabetical order of the names in them. They are written in
//! `words/`, and `build.rs` makes the functions.

pub mod facts;
pub mod program;
pub mod unit;
pub mod when;

use std::fmt::{Display, Write as _};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    En,
    Fr,
    Hr,
    It,
    Sl,
    /// In Cyrillic.
    Sr,
    /// Mandarin, in simplified characters.
    Zh,
}

impl Language {
    pub const ALL: [Language; 7] = [
        Language::En,
        Language::Fr,
        Language::Hr,
        Language::It,
        Language::Sl,
        Language::Sr,
        Language::Zh,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Fr => "fr",
            Language::Hr => "hr",
            Language::It => "it",
            Language::Sl => "sl",
            Language::Sr => "sr",
            Language::Zh => "zh",
        }
    }

    /// What its speakers call it.
    pub fn own_name(self) -> &'static str {
        match self {
            Language::En => "English",
            Language::Fr => "Français",
            Language::Hr => "Hrvatski",
            Language::It => "Italiano",
            Language::Sl => "Slovenščina",
            Language::Sr => "Српски",
            Language::Zh => "中文",
        }
    }

    /// The best of what a system or browser asks for: `hr-HR`, `en-GB`. A
    /// Bosnian or Montenegrin reads Croatian more easily than English.
    pub fn preferred<'a>(wanted: impl IntoIterator<Item = &'a str>) -> Language {
        let known = |w: &str| {
            let w = w.split(['-', '_']).next().unwrap_or(w).to_ascii_lowercase();
            match &w[..] {
                "bs" | "cnr" | "sh" => Some(Language::Hr),
                w => Language::ALL.into_iter().find(|l| l.code() == w),
            }
        };
        wanted.into_iter().find_map(known).unwrap_or_default()
    }

    /// `23.5°`, in what its owner measures in.
    pub fn degrees(self, celsius: f64, fahrenheit: bool) -> String {
        let t = if fahrenheit {
            celsius * 9.0 / 5.0 + 32.0
        } else {
            celsius
        };
        self.decimal(t) + "°"
    }

    /// A number with one decimal, as it is written there.
    pub fn decimal(self, n: f64) -> String {
        let s = format!("{n:.1}");
        match self {
            Language::En | Language::Zh => s,
            _ => s.replace('.', ","),
        }
    }
}

/// Which form a word takes after a number.
fn form(l: Language, n: i64) -> &'static str {
    let n = n.abs();
    let (d, c) = (n % 10, n % 100);
    match l {
        Language::Zh => "other",
        Language::En | Language::It if n == 1 => "one",
        Language::Fr if n < 2 => "one",
        Language::En | Language::It | Language::Fr => "other",
        Language::Sl => match c {
            1 => "one",
            2 => "two",
            3 | 4 => "few",
            _ => "other",
        },
        Language::Hr | Language::Sr => match d {
            1 if c != 11 => "one",
            2..=4 if !(12..=14).contains(&c) => "few",
            _ => "other",
        },
    }
}

#[allow(clippy::all)]
mod said {
    use super::*;
    include!(concat!(env!("OUT_DIR"), "/words.rs"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_take_their_forms() {
        use Language::*;
        let days = |l: Language, n: i64| l.timer_in_days(n);
        assert_eq!(
            (days(En, 1), days(En, 2)),
            ("In 1 day".into(), "In 2 days".into())
        );
        let hr: Vec<_> = [1, 2, 5, 11, 12, 21, 22, 25].map(|n| form(Hr, n)).into();
        assert_eq!(
            hr,
            [
                "one", "few", "other", "other", "other", "one", "few", "other"
            ]
        );
        let sl: Vec<_> = [1, 2, 3, 5, 101, 102, 11].map(|n| form(Sl, n)).into();
        assert_eq!(sl, ["one", "two", "few", "other", "one", "two", "other"]);
        assert_eq!((form(Fr, 0), form(En, 0)), ("one", "other"));
        assert_ne!(days(Hr, 1), days(Hr, 2).replace('2', "1"));
    }

    #[test]
    fn the_language_a_browser_asks_for() {
        let p = |s: &str| Language::preferred(s.split(','));
        assert_eq!(p("hr-HR,en-US"), Language::Hr);
        assert_eq!(p("de,sr-Latn-RS,en"), Language::Sr);
        assert_eq!(p("bs-BA"), Language::Hr);
        assert_eq!(p("de"), Language::En);
        assert_eq!(p(""), Language::En);
        assert_eq!(Language::Hr.decimal(23.5), "23,5");
    }

    #[test]
    fn a_message_is_told_things() {
        assert_eq!(
            Language::En.home_unit_position(3, 2, "Attic"),
            "Unit 2 of 3, Attic"
        );
        for l in Language::ALL {
            assert!(
                l.timer_sleep_active_blurb("Attic", "23:15")
                    .contains("23:15")
            );
        }
    }
}
