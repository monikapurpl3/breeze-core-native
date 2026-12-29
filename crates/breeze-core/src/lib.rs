//! Breeze Core v5's server. One thread: every connection, every unit and
//! every timer is a task on it, so that nothing is ever locked or waited for
//! that does not have to be.

pub mod api;
pub mod cli;
pub mod clock;
pub mod door;
pub mod history;
pub mod house;
pub mod import;
pub mod keep;
pub mod legacy;
pub mod log;
pub mod pages;
pub mod plans;
pub mod proxies;
pub mod report;
pub mod serve;
pub mod start;
#[doc(hidden)]
pub mod testing;
pub mod timekeeper;
pub mod timers;
pub mod tls;
pub mod units;
