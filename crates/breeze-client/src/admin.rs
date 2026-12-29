//! What the household's key alone is good for, at home: letting devices in,
//! and putting them out.

use breeze_api::Device;
use serde_json::{Value, json};

use crate::wire::{Trust, Wire};
use crate::{Error, Result, say};

pub struct Admin {
    wire: Wire,
    api_key: String,
}

impl Admin {
    /// With the certificate's key, if it is known. On the server itself,
    /// `http://127.0.0.1` needs none.
    pub fn new(url: &str, api_key: &str, pin: Option<Vec<u8>>) -> Result<Admin> {
        Ok(Admin {
            wire: Wire::new(
                &[url.into()],
                pin.map_or(Trust::Public, |p| Trust::Pinned(vec![p])),
            )?,
            api_key: api_key.into(),
        })
    }

    async fn say(&self, method: &str, path: &str, body: Value) -> Result<Value> {
        say(&self.wire, &self.api_key, method, path, &body).await
    }

    /// Let in the device that shows this code. Its name.
    pub async fn approve(&self, code: &str) -> Result<String> {
        let v = self
            .say("POST", "/api/auth/enroll/approve", json!({"code": code}))
            .await?;
        Ok(v["label"].as_str().unwrap_or_default().into())
    }

    pub async fn devices(&self) -> Result<Vec<Device>> {
        let v = self.say("GET", "/api/auth/devices", Value::Null).await?;
        serde_json::from_value(v).map_err(|e| Error::Garbled(e.to_string()))
    }

    pub async fn revoke(&self, id: &str) -> Result<()> {
        let path = format!("/api/auth/devices/{id}");
        self.say("DELETE", &path, Value::Null).await.map(|_| ())
    }
}
