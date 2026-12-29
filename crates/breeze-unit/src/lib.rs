//! One air conditioner: its wire format ([`wire`]), what it says ([`state`]),
//! the connection to it as a state machine without I/O ([`link`]), and the
//! task that runs that machine on a socket ([`run`]).
//!
//! Everything about waiting comes from measurements of real units
//! (DESIGN-v5.md, "What a unit is like"), not from guesses: a unit answers one
//! request at a time, in about 718 ms, and nothing makes it faster. What is
//! left to win is how many of those a person waits for. The answer here is at
//! most one: the connection is always open, the state always known, and a
//! change goes out at once.

pub mod link;
pub mod run;
pub mod state;
pub mod wire;
