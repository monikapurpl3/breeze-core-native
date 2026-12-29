//! Two strangers and a code: how a device and a server exchange keys so that
//! a person comparing eight characters is enough to know that nobody sat in
//! between.
//!
//! ```text
//! device -> server   its keys, and a promise: the hash of a random number
//! server -> device   its keys, and a random number of its own
//! device -> server   the number it promised
//! ```
//!
//! Both work the code out from everything they saw. The device shows it; a
//! person already trusted by the server types it in there. Somebody in
//! between has shown each side different keys, so the two codes differ, and
//! the promise keeps them from trying numbers until the codes happen to
//! agree: they must choose theirs before they learn the device's. One guess,
//! in a million million.

use crate::keys::{Identity, PUBLIC_LEN, Public};
use crate::{hash, random, take};

pub const OFFER_LEN: usize = PUBLIC_LEN + 32;
pub const ANSWER_LEN: usize = PUBLIC_LEN + 32;

/// No 0/O and no 1/I.
const LETTERS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

fn promise(number: &[u8; 32]) -> [u8; 32] {
    hash("promise", &[number])[..32]
        .try_into()
        .expect("32 bytes")
}

fn code(device: &Public, server: &Public, theirs: &[u8; 32], ours: &[u8; 32]) -> String {
    let h = hash(
        "code",
        &[device.as_bytes(), server.as_bytes(), theirs, ours],
    );
    let bits = u64::from_le_bytes(h[..8].try_into().expect("8 bytes"));
    let mut s: String = (0..8)
        .map(|i| char::from(LETTERS[(bits >> (5 * i) & 31) as usize]))
        .collect();
    s.insert(4, '-');
    s
}

/// The code as typed: any case, with or without the dash or spaces.
pub fn same_code(typed: &str, code: &str) -> bool {
    let plain = |s: &str| {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect::<String>()
    };
    plain(typed) == plain(code)
}

/// The device's side.
pub struct Device {
    public: Public,
    number: [u8; 32],
}

impl Device {
    /// Begin; the offer goes to the server.
    pub fn offer(identity: &Identity) -> (Device, Vec<u8>) {
        let number = random();
        let mut offer = identity.public().as_bytes().to_vec();
        offer.extend_from_slice(&promise(&number));
        (
            Device {
                public: identity.public().clone(),
                number,
            },
            offer,
        )
    }

    /// The server answered: the number to send it, the code to show, and the
    /// server's keys, to be kept once it says the pairing is approved.
    pub fn answered(self, mut answer: &[u8]) -> Option<([u8; 32], String, Public)> {
        let server = Public::from_bytes(take::<PUBLIC_LEN>(&mut answer)?)?;
        let theirs = take::<32>(&mut answer).filter(|_| answer.is_empty())?;
        let code = code(&self.public, &server, &self.number, theirs);
        Some((self.number, code, server))
    }
}

/// The server's side of one pairing.
pub struct Server {
    device: Public,
    promise: [u8; 32],
    number: [u8; 32],
}

impl Server {
    /// A device asks; the answer goes back to it.
    pub fn answer(identity: &Identity, mut offer: &[u8]) -> Option<(Server, Vec<u8>)> {
        let device = Public::from_bytes(take::<PUBLIC_LEN>(&mut offer)?)?;
        let promise = *take::<32>(&mut offer).filter(|_| offer.is_empty())?;
        let number = random();
        let mut answer = identity.public().as_bytes().to_vec();
        answer.extend_from_slice(&number);
        Some((
            Server {
                device,
                promise,
                number,
            },
            answer,
        ))
    }

    /// The device's number: the code to compare, and whose keys they are.
    /// `None` if it is not the number that was promised.
    pub fn revealed(self, identity: &Identity, number: &[u8]) -> Option<(String, Public)> {
        let number: &[u8; 32] = number.try_into().ok()?;
        (promise(number) == self.promise).then(|| {
            (
                code(&self.device, identity.public(), number, &self.number),
                self.device,
            )
        })
    }
}
