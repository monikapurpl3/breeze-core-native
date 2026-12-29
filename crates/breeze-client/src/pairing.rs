//! Becoming a device a server knows: by a code that somebody at home types
//! in, or with a login from 4.x.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use breeze_login::keys::{Identity, Public};
use breeze_login::pair::Device;
use serde_json::{Value, json};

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

/// `label` is what this device is called in the server's list.
pub async fn pair(url: &str, api_key: &str, label: &str, me: &Identity) -> Result<Pairing> {
    let wire = Wire::new(url, Trust::Anything)?;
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
            _ => Err(Error::Refused {
                status: 404,
                code: "expired".into(),
                text: "nobody approved this device in time: start again".into(),
            }),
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
        profile(&self.url, &self.api_key, &self.server, self.wire.unknown())
    }
}

fn profile(url: &str, api_key: &str, server: &Public, pin: Option<Vec<u8>>) -> Profile {
    Profile {
        url: url.into(),
        api_key: api_key.into(),
        server: STANDARD.encode(server.as_bytes()),
        pin: pin.map(|p| STANDARD.encode(p)),
    }
}

/// A profile of a server whose identity is known, if the certificate it was
/// reached with is its own, or needs nobody's word.
async fn known(wire: &Wire, url: &str, api_key: &str, server: &Public) -> Result<Profile> {
    let seen = wire.unknown();
    if let Some(seen) = &seen {
        let v = say(wire, api_key, "GET", "/api/v3/certificate", &Value::Null).await?;
        if bytes(&v["key"])? != *seen || !server.vouched(seen, &bytes(&v["signature"])?) {
            return Err(Error::Untrusted(
                "its certificate is not its own: somebody may be in between".into(),
            ));
        }
    }
    Ok(profile(url, api_key, server, seen))
}

/// Turn a login from 4.x into a v3 one, for `me`. The old one is gone then.
///
/// Nobody types a code, so the server is believed to be the right one this
/// once.
pub async fn upgrade(url: &str, api_key: &str, old: &Old, me: &Identity) -> Result<Profile> {
    let wire = Wire::new(url, Trust::Anything)?;
    let path = "/api/v3/upgrade";
    let body = json!({"public": STANDARD.encode(me.public().as_bytes())})
        .to_string()
        .into_bytes();
    let mut headers = old.headers("POST", path, &body);
    headers.push(("x-api-key", api_key.into()));
    let v: Value = match wire.send("POST", path, &headers, body).await? {
        (200, b) => serde_json::from_slice(&b).map_err(|e| Error::Garbled(e.to_string()))?,
        (status, b) => return Err(Error::read(status, &b)),
    };
    let server = Public::from_bytes(&bytes(&v["server"])?);
    let server = server.ok_or_else(|| Error::Garbled("it has no identity".into()))?;
    known(&wire, url.trim_end_matches('/'), api_key, &server).await
}
