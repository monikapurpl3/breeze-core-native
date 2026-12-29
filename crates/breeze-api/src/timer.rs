//! Things a unit does once.

use serde::{Deserialize, Serialize};

use crate::Control;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimerKind {
    /// Some minutes from now: off, unless it says something else.
    #[default]
    Sleep,
    /// On a day, at a time: on.
    Start,
}

/// One that is set, as the server shows it. The seconds are the server's to
/// count, because a phone's clock may be wrong.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub id: String,
    /// None at all means every unit.
    pub unit_ids: Vec<String>,
    pub minutes: i64,
    /// Both on the server's wall clock, for showing: `2026-12-29T07:30:00`.
    pub created_at: String,
    pub fires_at: String,
    pub seconds_remaining: i64,
    pub settings: Control,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub kind: TimerKind,
}

/// One that somebody wants: `minutes` from now, or `at` a time (`HH:MM`, on
/// the server's clock) some `days` after the server's today.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub unit_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Control>,
    pub label: String,
}
