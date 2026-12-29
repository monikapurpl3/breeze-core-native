//! Becoming a device a server knows: by a code that somebody at home types
//! in, or with a login from 4.x.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use breeze_login::keys::{Identity, Public};
use breeze_login::pair::Device;
use serde_json::{Value, json};

use crate::old::Unsigned;
use crate::wire::{Trust, Wire};
use crate::{Error, Old, Profile, Result, say};

/// Under way: the server knows this device wants in, and waits for somebody
/// to approve it.
pub struct Pairing {
    wire: Wire,
    url: String,
    api_key: String,
    name: String,
    server: Public,
    /// To show. Whoever types it in at the server vouches for this device,
    /// and that nobody is in between.
    pub code: String,
}

fn bytes(v: &Value) -> Result<Vec<u8>> {
    let b = v.as_str().and_then(|s| STANDARD.decode(s).ok());
    b.ok_or_else(|| Error::Garbled("something is missing".into()))
}

fn expired() -> Error {
    Error::Refused {
        status: 404,
        code: "expired".into(),
        text: "nobody approved this device in time: start again".into(),
    }
}

/// `label` is what this device is called in the server's list.
pub async fn pair(url: &str, api_key: &str, label: &str, me: &Identity) -> Result<Pairing> {
    let wire = Wire::new(&[url.into()], Trust::Anything)?;
    let (device, offer) = Device::offer(me);
    let body = json!({"offer": STANDARD.encode(offer), "label": label});
    let v = say(&wire, api_key, "POST", "/api/v3/pair", &body).await?;
    let (number, code, server) = device
        .answered(&bytes(&v["answer"])?)
        .ok_or_else(|| Error::Garbled("it does not pair".into()))?;
    let name = v["pairing"].as_str().unwrap_or_default().to_string();
    let body = json!({"number": STANDARD.encode(number)});
    say(
        &wire,
        api_key,
        "POST",
        &format!("/api/v3/pair/{name}/reveal"),
        &body,
    )
    .await?;
    Ok(Pairing {
        wire,
        url: url.trim_end_matches('/').into(),
        api_key: api_key.into(),
        name,
        server,
        code,
    })
}

impl Pairing {
    /// Whether it has been approved yet. An error if it no longer can be.
    pub async fn approved(&self) -> Result<bool> {
        let path = format!("/api/v3/pair/{}", self.name);
        let v = say(&self.wire, &self.api_key, "GET", &path, &Value::Null).await?;
        match v["status"].as_str() {
            Some("approved") => Ok(true),
            Some("pending") => Ok(false),
            _ => Err(expired()),
        }
    }

    /// Once it is approved: what to remember. Fails if the certificate is
    /// neither one that everybody trusts nor the server's own.
    pub async fn finish(&self) -> Result<Profile> {
        known(&self.wire, &self.url, &self.api_key, &self.server).await
    }

    /// The same, with whatever certificate there is: for a proxy that has one
    /// only this household knows. Only for a person to decide.
    pub fn finish_anyway(&self) -> Profile {
        let pins = self.wire.unknown().into_iter().collect();
        profile(&self.url, &self.api_key, &self.server, pins)
    }
}

fn profile(url: &str, api_key: &str, server: &Public, pins: Vec<Vec<u8>>) -> Profile {
    Profile {
        urls: vec![url.into()],
        api_key: api_key.into(),
        server: STANDARD.encode(server.as_bytes()),
        pins: pins.iter().map(|p| STANDARD.encode(p)).collect(),
    }
}

/// A profile of a server whose identity is known, if the certificate it was
/// reached with is its own, or needs nobody's word. Its own is remembered in
/// any case: at home it may be reached without the proxy.
async fn known(wire: &Wire, url: &str, api_key: &str, server: &Public) -> Result<Profile> {
    let v = say(wire, api_key, "GET", "/api/v3/certificate", &Value::Null).await?;
    let own = bytes(&v["key"])?;
    let vouched = server.vouched(&own, &bytes(&v["signature"])?);
    if !vouched || wire.unknown().is_some_and(|seen| seen != own) {
        return Err(Error::Untrusted(
            "its certificate is not its own: somebody may be in between".into(),
        ));
    }
    Ok(profile(url, api_key, server, vec![own]))
}

/// Turn a login from 4.x into a v3 one, for `me`. The old one is gone then.
///
/// Nobody types a code, so the server is believed to be the right one this
/// once.
pub async fn upgrade(url: &str, api_key: &str, old: &Old, me: &Identity) -> Result<Profile> {
    let body = registration(me);
    let headers = old.headers("POST", UPGRADE, &body);
    register(url, api_key, headers, body).await
}

/// The same, for a v2 key that only signs: `sign` gets the text.
pub async fn upgrade_by(
    url: &str,
    api_key: &str,
    id: &str,
    sign: impl AsyncFnOnce(&str) -> Option<Vec<u8>>,
    me: &Identity,
) -> Result<Profile> {
    let body = registration(me);
    let request = Unsigned::new(id, "POST", UPGRADE, &body);
    let signature = sign(&request.text).await;
    let signature = signature.ok_or_else(|| Error::Garbled("the old key does not sign".into()))?;
    register(url, api_key, request.signed(&signature), body).await
}

const UPGRADE: &str = "/api/v3/upgrade";

fn registration(me: &Identity) -> Vec<u8> {
    let public = STANDARD.encode(me.public().as_bytes());
    json!({ "public": public }).to_string().into_bytes()
}

async fn register(
    url: &str,
    api_key: &str,
    mut headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
) -> Result<Profile> {
    let wire = Wire::new(&[url.into()], Trust::Anything)?;
    headers.push(("x-api-key", api_key.into()));
    let v: Value = match wire.send("POST", UPGRADE, &headers, body).await? {
        (200, b) => serde_json::from_slice(&b).map_err(|e| Error::Garbled(e.to_string()))?,
        (status, b) => return Err(Error::read(status, &b)),
    };
    let server = Public::from_bytes(&bytes(&v["server"])?);
    let server = server.ok_or_else(|| Error::Garbled("it has no identity".into()))?;
    known(&wire, url.trim_end_matches('/'), api_key, &server).await
}

// ---- with a server that is still 4.x -------------------------------------------

/// The same with a 4.x server, which knows v2 logins at best.
pub struct OldPairing {
    wire: Wire,
    api_key: String,
    session: String,
    seed: [u8; 32],
    pub code: String,
    /// How long the code is good.
    pub seconds: i64,
}

pub async fn pair_old(url: &str, api_key: &str, label: &str) -> Result<OldPairing> {
    let wire = Wire::new(&[url.into()], Trust::Old)?;
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("the system's random source");
    let public = ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key();
    let body = json!({"label": label, "auth_version": 2, "public_key": STANDARD.encode(public.as_bytes())});
    let v = say(&wire, api_key, "POST", "/api/auth/enroll/start", &body).await?;
    let text = |k: &str| v[k].as_str().map(str::to_string);
    let (Some(session), Some(code)) = (text("session_id"), text("user_code")) else {
        return Err(Error::Garbled("it does not pair".into()));
    };
    Ok(OldPairing {
        wire,
        api_key: api_key.into(),
        session,
        seed,
        code,
        seconds: v["expires_in"].as_f64().map_or(300, |s| s as i64),
    })
}

impl OldPairing {
    /// The login, once somebody has approved it.
    pub async fn approved(&self) -> Result<Option<Old>> {
        let body = json!({"session_id": self.session});
        let v = say(
            &self.wire,
            &self.api_key,
            "POST",
            "/api/auth/enroll/poll",
            &body,
        )
        .await?;
        match (v["status"].as_str(), v["token_id"].as_str()) {
            (Some("approved"), Some(id)) => Ok(Some(Old::Key {
                id: id.into(),
                seed: self.seed,
            })),
            (Some("pending"), _) => Ok(None),
            _ => Err(expired()),
        }
    }
}
