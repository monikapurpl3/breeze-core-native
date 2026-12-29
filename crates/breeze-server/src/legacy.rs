//! 4.x's logins, v1 and v2: what they were, checked as 4.x checked them, for
//! as long as anybody is let in with one.
//!
//! This is the edge the old world stops at. Nothing else knows how it worked.

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use serde_json::{Value, json};
use sha2::Digest as _;
use subtle::ConstantTimeEq as _;

use crate::keep::OldDevice;

/// How far a v2 request's clock may be off, in seconds.
const SKEW: f64 = 60.0;

/// What a request presents.
#[derive(Default)]
pub struct Presented<'a> {
    pub authorization: Option<&'a str>,
    pub version: Option<&'a str>,
    pub key_id: Option<&'a str>,
    pub timestamp: Option<&'a str>,
    pub nonce: Option<&'a str>,
    pub signature: Option<&'a str>,
}

/// v2's numbers, each good for once.
#[derive(Default)]
pub struct Nonces(HashMap<String, f64>);

/// The reasons are wire contract: apps act on the code, and on `retryable`.
fn no(code: &str, detail: &str) -> Value {
    let retryable = matches!(code, "clock_skew" | "replay" | "incomplete_signature");
    json!({"detail": {"error": code, "detail": detail, "retryable": retryable}})
}

fn unbase64(s: &str) -> Option<Vec<u8>> {
    // Both alphabets, as clients have always sent both.
    let s: String = s
        .trim_end_matches('=')
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    STANDARD_NO_PAD.decode(s).ok()
}

/// Whose request this is, or the 401 to answer it with.
pub fn check<'a>(
    devices: &'a [OldDevice],
    nonces: &mut Nonces,
    p: &Presented<'_>,
    method: &str,
    path: &str,
    body: &[u8],
    now: f64,
) -> Result<&'a OldDevice, Value> {
    let current = |d: &&OldDevice| d.expires.is_none_or(|e| e as f64 >= now);
    if p.version != Some("2") {
        let token = p
            .authorization
            .and_then(|h| h.split_once(' '))
            .filter(|(s, _)| s.eq_ignore_ascii_case("bearer"))
            .map_or("", |(_, t)| t.trim());
        let hash = breeze_login::hex(&sha2::Sha256::digest(token));
        // Every one is compared, so that how long it takes says nothing.
        let mut found = None;
        for d in devices {
            if d.version == 1
                && d.token_hash
                    .as_ref()
                    .is_some_and(|h| bool::from(h.as_bytes().ct_eq(hash.as_bytes())))
            {
                found = Some(d);
            }
        }
        let code = if token.is_empty() {
            "no_credential"
        } else {
            "unknown_key"
        };
        return found.filter(current).ok_or_else(|| {
            no(
                code,
                "missing, invalid, or expired device token — enroll this device to get one",
            )
        });
    }
    let full = |v: Option<&'_ str>| v.filter(|s| !s.is_empty()).map(str::to_string);
    let (Some(id), Some(at), Some(nonce), Some(signature)) = (
        full(p.key_id),
        full(p.timestamp),
        full(p.nonce),
        full(p.signature),
    ) else {
        return Err(no("incomplete_signature", "incomplete signature headers"));
    };
    let device = devices
        .iter()
        .find(|d| d.version == 2 && d.id == id)
        .filter(current);
    let device =
        device.ok_or_else(|| no("unknown_key", "unknown, expired, or non-v2 device key"))?;
    // The clock before the signature, with ours in the answer: a phone whose
    // clock drifted can then help itself, instead of giving up its login.
    if !at.parse::<f64>().is_ok_and(|t| (t - now).abs() <= SKEW) {
        let mut v = no(
            "clock_skew",
            "request timestamp outside the allowed window — check the device clock",
        );
        v["detail"]["server_time"] = json!((now * 1000.0).round() / 1000.0);
        v["detail"]["client_time"] = json!(at);
        v["detail"]["max_skew_seconds"] = json!(SKEW as u64);
        return Err(v);
    }
    let text = format!(
        "breeze-auth-v2\n{}\n{path}\n{at}\n{nonce}\n{}",
        method.to_uppercase(),
        breeze_login::hex(&sha3::Sha3_512::digest(body))
    );
    let good = || {
        let key: [u8; 32] = unbase64(device.public_key.as_deref()?)?.try_into().ok()?;
        let signature: [u8; 64] = unbase64(&signature)?.try_into().ok()?;
        let key = ed25519_dalek::VerifyingKey::from_bytes(&key).ok()?;
        key.verify_strict(
            text.as_bytes(),
            &ed25519_dalek::Signature::from_bytes(&signature),
        )
        .ok()
    };
    if good().is_none() {
        return Err(no("bad_signature", "bad request signature"));
    }
    // The signature before the nonce: or anybody could use up somebody
    // else's.
    nonces.0.retain(|_, t| *t > now);
    if nonces.0.insert(nonce, now + 2.0 * SKEW).is_some() {
        return Err(no(
            "replay",
            "replayed request (nonce already used) — retry with a fresh nonce",
        ));
    }
    Ok(device)
}
