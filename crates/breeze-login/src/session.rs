//! Logging in, and speaking afterwards.
//!
//! ```text
//! device -> server   HELLO   who I am, a random number, X25519 and ML-KEM keys for this once
//! server -> device   REPLY   a session, a random number, its half of both, SIGNED by the server
//! device -> server   FINISH  the session, SIGNED by the device
//! ```
//!
//! Each signature covers both identities and everything either side sent, so
//! neither can be made to finish a conversation the other did not have. The
//! session's secret comes out of both key exchanges; it is never sent, and
//! forgotten with the session.
//!
//! Signing every request instead, as v2 did, would prove the same thing about
//! each one at 4.5 KB a time. Here a request carries a count and an
//! HMAC-SHA3-512 with that secret, 32 bytes of it. What that gives up is only
//! that a stored request would prove to a *third* party who sent it, which
//! nothing here ever used.

use std::collections::HashMap;

use hmac::{KeyInit as _, Mac as _, SimpleHmac};
use ml_kem::MlKem768;
use ml_kem::kem::{Decapsulate as _, Encapsulate as _, FromSeed as _, KeyExport as _};
use ml_kem::ml_kem_768::{Ciphertext, DecapsulationKey, EncapsulationKey};
use sha3::Sha3_512;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::keys::{Id, Identity, Public, SIGNATURE_LEN};
use crate::{Hash, hash, random, take};

const EK_LEN: usize = 1184;
const CT_LEN: usize = 1088;
pub const HELLO_LEN: usize = 32 + 32 + 32 + EK_LEN;
const UNSIGNED_LEN: usize = 16 + 32 + 32 + CT_LEN;
pub const REPLY_LEN: usize = UNSIGNED_LEN + SIGNATURE_LEN;
pub const FINISH_LEN: usize = 16 + SIGNATURE_LEN;

/// Milliseconds on a clock that only goes forward.
pub type Ms = u64;
type Name = [u8; 16];
type Secret = Zeroizing<[u8; 32]>;

/// A session's life, however busy: then the device logs in again, unasked.
const LIFE: Ms = 24 * 3_600_000;
const IDLE: Ms = 2 * 3_600_000;
/// The three messages follow each other at once, or not at all.
const FINISH_WITHIN: Ms = 15_000;
/// Logins begun and not finished. Each cost the server two signatures, so
/// somebody only starting them must run into a wall, not fill the memory.
const MAX_PENDING: usize = 32;
/// One device rarely has more than one; a browser has a few tabs.
const MAX_PER_DEVICE: usize = 8;

fn secret(what: &Hash, kem: &[u8], x: &[u8]) -> Secret {
    let all = Zeroizing::new(hash("session", &[what, kem, x]));
    Zeroizing::new(all[..32].try_into().expect("32 bytes"))
}

/// The one thing both sign, each in its own role.
fn transcript(server: &Id, hello: &[u8], unsigned: &[u8]) -> Hash {
    hash("login", &[server, hello, unsigned])
}

fn mac(secret: &Secret, count: u64, method: &str, path: &str, body: &[u8]) -> SimpleHmac<Sha3_512> {
    let mut m = SimpleHmac::<Sha3_512>::new_from_slice(&secret[..]).expect("any length");
    for f in [
        b"request".as_slice(),
        &count.to_le_bytes(),
        method.as_bytes(),
        path.as_bytes(),
        body,
    ] {
        m.update(&(f.len() as u64).to_le_bytes());
        m.update(f);
    }
    m
}

// ---- the device --------------------------------------------------------------

/// A login under way, on the device.
pub struct Login {
    hello: Vec<u8>,
    x: StaticSecret,
    kem: Box<DecapsulationKey>,
}

/// An open session, on the device.
pub struct Speaker {
    name: Name,
    secret: Secret,
    count: u64,
}

impl Login {
    /// The first message.
    pub fn new(device: &Identity) -> (Login, Vec<u8>) {
        let x = StaticSecret::from(random::<32>());
        let (kem, ek) = MlKem768::from_seed(&random::<64>().into());
        let mut hello = Vec::with_capacity(HELLO_LEN);
        hello.extend_from_slice(&device.public().id());
        hello.extend_from_slice(&random::<32>());
        hello.extend_from_slice(PublicKey::from(&x).as_bytes());
        hello.extend_from_slice(&ek.to_bytes());
        (
            Login {
                hello: hello.clone(),
                x,
                kem: Box::new(kem),
            },
            hello,
        )
    }

    /// The server's reply: the last message, and the session it opens. `None`
    /// if this is not `server`, the one this device was paired with.
    pub fn reply(
        self,
        device: &Identity,
        server: &Public,
        reply: &[u8],
    ) -> Option<(Speaker, Vec<u8>)> {
        let (unsigned, signature) = reply.split_at_checked(UNSIGNED_LEN)?;
        let what = transcript(&server.id(), &self.hello, unsigned);
        if !server.verify("server", &what, signature) {
            return None;
        }
        let mut b = unsigned;
        let name = *take::<16>(&mut b)?;
        let _number = take::<32>(&mut b)?;
        let x = self
            .x
            .diffie_hellman(&PublicKey::from(*take::<32>(&mut b)?));
        if !x.was_contributory() {
            return None;
        }
        let kem = self.kem.decapsulate(&Ciphertext::try_from(b).ok()?);
        let mut finish = name.to_vec();
        finish.extend_from_slice(&device.sign("device", &what)[..]);
        Some((
            Speaker {
                name,
                secret: secret(&what, &kem, x.as_bytes()),
                count: 0,
            },
            finish,
        ))
    }
}

impl Speaker {
    /// The `Authorization` header for one request. Every call is for a new
    /// one: a request sent again must be signed again.
    pub fn header(&mut self, method: &str, path: &str, body: &[u8]) -> String {
        self.count += 1;
        let tag = mac(&self.secret, self.count, method, path, body)
            .finalize()
            .into_bytes();
        format!(
            "Breeze3 {}.{}.{}",
            hex(&self.name),
            self.count,
            hex(&tag[..32])
        )
    }
}

// ---- the server --------------------------------------------------------------

/// Why a request or a login was turned away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Not a message of this protocol.
    Malformed,
    /// No such session (any more): log in again.
    NoSession,
    /// Not signed by who it says.
    Forged,
    /// This very request was here before.
    Replayed,
    /// Too many logins at once: a moment later, again.
    Busy,
}

struct Pending {
    device: Id,
    what: Hash,
    secret: Secret,
    since: Ms,
}

struct Open {
    device: Id,
    secret: Secret,
    since: Ms,
    used: Ms,
    /// The highest count seen, and which of the 128 before it. Requests of one
    /// connection overtake each other, so they need not come in order.
    top: u64,
    seen: u128,
}

/// The server's door: logins under way and open sessions. In memory only; a
/// restart makes every device log in again, which it does by itself.
#[derive(Default)]
pub struct Gate {
    pending: HashMap<Name, Pending>,
    open: HashMap<Name, Open>,
}

/// Who a `HELLO` says it is from, to look its keys up with.
pub fn who(hello: &[u8]) -> Option<Id> {
    (hello.len() == HELLO_LEN).then(|| hello[..32].try_into().expect("32 bytes"))
}

/// The session a `FINISH` is for.
fn name(finish: &[u8]) -> Option<(Name, &[u8])> {
    let (n, signature) = finish.split_first_chunk::<16>()?;
    Some((*n, signature))
}

impl Gate {
    /// Answer a `HELLO` from a device that is known. Nothing it can do yet:
    /// it has not proved anything.
    pub fn hello(&mut self, server: &Identity, hello: &[u8], now: Ms) -> Result<Vec<u8>, Refusal> {
        let device = who(hello).ok_or(Refusal::Malformed)?;
        self.pending.retain(|_, p| now - p.since < FINISH_WITHIN);
        if self.pending.len() >= MAX_PENDING {
            return Err(Refusal::Busy);
        }
        let theirs = PublicKey::from(<[u8; 32]>::try_from(&hello[64..96]).expect("32 bytes"));
        let ek: &[u8; EK_LEN] = hello[96..].try_into().map_err(|_| Refusal::Malformed)?;
        let ek = EncapsulationKey::new(ek.into()).map_err(|_| Refusal::Malformed)?;
        let x = StaticSecret::from(random::<32>());
        let shared = x.diffie_hellman(&theirs);
        if !shared.was_contributory() {
            return Err(Refusal::Malformed);
        }
        let mut rng = getrandom::rand_core::UnwrapErr(getrandom::SysRng);
        let (ct, kem) = ek.encapsulate_with_rng(&mut rng);
        let name: Name = random();
        let mut reply = Vec::with_capacity(REPLY_LEN);
        reply.extend_from_slice(&name);
        reply.extend_from_slice(&random::<32>());
        reply.extend_from_slice(PublicKey::from(&x).as_bytes());
        reply.extend_from_slice(&ct);
        let what = transcript(&server.public().id(), hello, &reply);
        reply.extend_from_slice(&server.sign("server", &what)[..]);
        let secret = secret(&what, &kem, shared.as_bytes());
        self.pending.insert(
            name,
            Pending {
                device,
                what,
                secret,
                since: now,
            },
        );
        Ok(reply)
    }

    /// Who the login a `FINISH` completes was begun by.
    pub fn finishing(&self, finish: &[u8]) -> Option<Id> {
        self.pending.get(&name(finish)?.0).map(|p| p.device)
    }

    /// Complete a login. `device` is the one [`Gate::finishing`] named, as
    /// the server knows it.
    pub fn finish(&mut self, device: &Public, finish: &[u8], now: Ms) -> Result<(), Refusal> {
        let (name, signature) = name(finish).ok_or(Refusal::Malformed)?;
        // One try each: whatever comes of it, the login is no longer pending.
        let p = self
            .pending
            .remove(&name)
            .filter(|p| now - p.since < FINISH_WITHIN)
            .ok_or(Refusal::NoSession)?;
        if p.device != device.id() || !device.verify("device", &p.what, signature) {
            return Err(Refusal::Forged);
        }
        self.tidy(now);
        let mut own: Vec<(Ms, Name)> = self
            .open
            .iter()
            .filter(|(_, o)| o.device == p.device)
            .map(|(n, o)| (o.used, *n))
            .collect();
        own.sort_unstable();
        for (_, old) in own.iter().rev().skip(MAX_PER_DEVICE - 1) {
            self.open.remove(old);
        }
        self.open.insert(
            name,
            Open {
                device: p.device,
                secret: p.secret,
                since: now,
                used: now,
                top: 0,
                seen: 0,
            },
        );
        Ok(())
    }

    /// Whose request this is. `header` is its `Authorization`, `path`
    /// everything after the host, as it was sent.
    pub fn check(
        &mut self,
        header: &str,
        method: &str,
        path: &str,
        body: &[u8],
        now: Ms,
    ) -> Result<Id, Refusal> {
        let mut parts = header
            .strip_prefix("Breeze3 ")
            .ok_or(Refusal::Malformed)?
            .split('.');
        let (Some(name), Some(count), Some(tag), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(Refusal::Malformed);
        };
        let name: Name = unhex(name).ok_or(Refusal::Malformed)?;
        let tag: [u8; 32] = unhex(tag).ok_or(Refusal::Malformed)?;
        let count: u64 = count
            .parse()
            .ok()
            .filter(|c| *c > 0)
            .ok_or(Refusal::Malformed)?;
        let o = self.open.get_mut(&name).ok_or(Refusal::NoSession)?;
        if now - o.since >= LIFE || now - o.used >= IDLE {
            self.open.remove(&name);
            return Err(Refusal::NoSession);
        }
        // First that it is genuine, only then that it is new: or anybody
        // could use up a device's next number for it.
        mac(&o.secret, count, method, path, body)
            .verify_truncated_left(&tag)
            .map_err(|_| Refusal::Forged)?;
        if count > o.top {
            let ahead = count - o.top;
            o.seen = if ahead >= 128 { 0 } else { o.seen << ahead };
            o.seen |= 1;
            o.top = count;
        } else {
            let behind = o.top - count;
            if behind >= 128 || o.seen >> behind & 1 == 1 {
                return Err(Refusal::Replayed);
            }
            o.seen |= 1 << behind;
        }
        o.used = now;
        Ok(o.device)
    }

    /// The device was revoked, or got new keys: out, now.
    pub fn expel(&mut self, device: &Id) {
        self.open.retain(|_, o| o.device != *device);
        self.pending.retain(|_, p| p.device != *device);
    }

    fn tidy(&mut self, now: Ms) {
        self.open
            .retain(|_, o| now - o.since < LIFE && now - o.used < IDLE);
    }

    /// How many sessions are open.
    pub fn len(&self) -> usize {
        self.open.len()
    }

    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }
}

fn hex(b: &[u8]) -> String {
    b.iter()
        .flat_map(|b| [b >> 4, b & 15])
        .map(|n| char::from(b"0123456789abcdef"[usize::from(n)]))
        .collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let (s, mut out) = (s.as_bytes(), [0u8; N]);
    if s.len() != N * 2 {
        return None;
    }
    let digit = |c: u8| {
        char::from(c)
            .to_digit(16)
            .filter(|_| !c.is_ascii_uppercase())
    };
    for (o, p) in out.iter_mut().zip(s.chunks(2)) {
        *o = (digit(p[0])? << 4 | digit(p[1])?) as u8;
    }
    Some(out)
}
