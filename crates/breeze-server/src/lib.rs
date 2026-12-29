//! Breeze Core v5's server. One thread: every connection, every unit and
//! every timer is a task on it, so that nothing is ever locked or waited for
//! that does not have to be.

pub mod api;
pub mod door;
pub mod import;
pub mod keep;
pub mod legacy;
pub mod serve;
pub mod start;
#[doc(hidden)]
pub mod testing;
pub mod tls;
pub mod units;
