//! 4.x's logins: to talk to a server that is not v5 yet, and to turn one
//! into a v3 login when it is.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::Signer as _;
use sha3::Digest as _;

#[derive(Clone)]
pub enum Old {
    /// v1: a token.
    Token(String),
    /// v2: an Ed25519 key.
    Key { id: String, seed: [u8; 32] },
}

fn unix() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let now = std::time::SystemTime::now();
        now.duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() / 1000.0) as u64
    }
}

impl Old {
    pub(crate) fn headers(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
    ) -> Vec<(&'static str, String)> {
        let (id, seed) = match self {
            Old::Token(t) => return vec![("authorization", format!("Bearer {t}"))],
            Old::Key { id, seed } => (id, seed),
        };
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).expect("the system's random source");
        let (now, nonce) = (unix(), breeze_login::hex(&nonce));
        let body = breeze_login::hex(&sha3::Sha3_512::digest(body));
        let text = format!("breeze-auth-v2\n{method}\n{path}\n{now}\n{nonce}\n{body}");
        let signature = ed25519_dalek::SigningKey::from_bytes(seed).sign(text.as_bytes());
        vec![
            ("x-breeze-auth-version", "2".into()),
            ("x-breeze-key-id", id.clone()),
            ("x-breeze-timestamp", now.to_string()),
            ("x-breeze-nonce", nonce),
            ("x-breeze-signature", STANDARD.encode(signature.to_bytes())),
        ]
    }
}
