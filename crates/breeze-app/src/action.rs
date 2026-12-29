//! What somebody can do.

use breeze_api::{Control, Program};
use serde::{Deserialize, Serialize};

use crate::keep::Likes;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    /// The app is in front, or no longer. Away from it nothing is listened
    /// to: that would only cost the phone its battery.
    Look {
        on: bool,
    },
    /// The phone has another network, or somebody is tired of waiting.
    Again,
    /// The phone speaks another language now, as it says it: `hr-HR`.
    Language {
        wanted: Vec<String>,
    },

    /// Pair with a server.
    Pair {
        url: String,
        key: String,
        label: String,
    },
    /// The code ran out: another one.
    PairAgain,
    /// Back from the code, or from adding another server.
    Leave,
    /// Pair with the same server once more. The old login is good until there
    /// is a new one.
    RePair,
    /// Begin to add another server.
    AddServer,
    ToServer {
        id: String,
    },
    RenameServer {
        id: String,
        name: String,
    },
    ForgetServer {
        id: String,
    },

    Control {
        unit: String,
        control: Control,
    },
    /// This unit is the one on the screen: the app opens on it next time.
    Seen {
        unit: String,
    },
    Rename {
        unit: String,
        name: String,
    },
    Remove {
        unit: String,
    },
    Timer {
        unit: String,
        choice: Choice,
    },
    CancelTimer {
        id: String,
    },

    /// A new one if it has no id.
    SaveProgram {
        program: Program,
    },
    ApplyProgram {
        id: String,
    },
    /// A schedule or a curve, whether it runs.
    RunProgram {
        id: String,
        on: bool,
    },
    DeleteProgram {
        id: String,
    },

    Likes {
        likes: Likes,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// Off, in so many minutes.
    Off(u32),
    /// On, some days from the server's today, at `HH:MM` on its clock.
    On { days: u32, at: String },
}
