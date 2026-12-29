//! Breeze Core's v3 logins, for both ends: what a device and a server are
//! ([`keys`]), how they first come to know each other ([`pair`]), and how a
//! device logs in and then speaks ([`session`]).
//!
//! No I/O and no clock: everything takes bytes and the time, and gives bytes
//! back. The server, the web UI (as WebAssembly), the app and the command line
//! all use this same code.
//!
//! # What it promises
//!
//! - **Both halves have to fall.** Every signature is Ed25519 *and* ML-DSA-65,
//!   every session key comes from X25519 *and* ML-KEM-768. Whoever breaks one
//!   has nothing.
//! - **Nobody in between can speak for a device**, not even a proxy that ends
//!   the TLS connection. The session's secret is worked out by both ends and
//!   never sent, and both sign what they saw while doing so.
//! - **A recorded request is worth nothing**: each is counted, and answered
//!   once.
//! - **No clocks.** Nothing here fails because a phone's time is wrong.

pub mod keys;
pub mod pair;
pub mod session;

use sha3::{Digest as _, Sha3_512};

pub type Hash = [u8; 64];

/// SHA3-512 over fields with their lengths, so that no two different lists of
/// fields are ever the same input; `what` keeps uses apart from each other.
fn hash(what: &str, fields: &[&[u8]]) -> Hash {
    let mut h = Sha3_512::new();
    for f in [b"Breeze Core v3".as_slice(), what.as_bytes()]
        .iter()
        .chain(fields)
    {
        h.update((f.len() as u64).to_le_bytes());
        h.update(f);
    }
    h.finalize().into()
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the system's random source");
    b
}

/// The next `N` bytes of a message, or `None` if it ends before that.
fn take<'a, const N: usize>(b: &mut &'a [u8]) -> Option<&'a [u8; N]> {
    let (head, rest) = b.split_first_chunk::<N>()?;
    *b = rest;
    Some(head)
}
