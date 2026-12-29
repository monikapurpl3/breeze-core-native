//! The Breeze app without its screen.
//!
//! The phone's side draws a [`Screen`] and says what somebody did, as an
//! [`Action`]. Everything in between is here: the saved servers, the logins,
//! the connection, what is asked for and not done yet. So all of it can be
//! tested against the real server, and nothing of it on a phone.
//!
//! One task owns everything ([`core`]); whatever takes time runs beside it and
//! reports back. Nothing is locked, and nothing here waits for a phone.

mod action;
mod asks;
mod core;
mod keep;
mod link;
mod names;
mod screen;

pub use action::{Action, Choice};
pub use asks::{Asked, Checks, DeviceRow, Devices, Report, Scan};
pub use breeze_client::check::{Check, Level};
pub use core::{App, Shell};
pub use keep::{Likes, Secrets, Theme};
pub use names::suggest;
pub use screen::{Card, Code, Note, Screen, ServerRow, Stage, Timer, Welcome};
