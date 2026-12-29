//! The web UI, which is part of the program: there is no folder to look in,
//! and so nothing else to find in it.

use bytes::Bytes;
use http::HeaderValue;
use http::header::{CACHE_CONTROL, CONTENT_ENCODING, CONTENT_SECURITY_POLICY, VARY};
use http_body_util::{BodyExt as _, Full};

use crate::api::{Reply, detail, reply};

include!(concat!(env!("OUT_DIR"), "/pages.rs"));

/// Only what comes from here, and nothing written into a page. WebAssembly
/// has a word of its own, which allows no other code.
const POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; \
     img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub fn get(path: &str) -> Reply {
    let wanted = if path == "/" { "/index.html" } else { path };
    let Some((_, kind, bytes)) = FILES.iter().find(|(p, ..)| *p == wanted) else {
        return match path {
            "/" => detail(404, "this build of Breeze Core has no web UI"),
            _ => detail(404, "Not Found"),
        };
    };
    let mut r = reply(
        200,
        kind,
        Full::new(Bytes::from_static(bytes)).boxed_unsync(),
    );
    let h = r.headers_mut();
    // Compressed, whoever asks: every browser that speaks our TLS reads it.
    h.insert(CONTENT_ENCODING, HeaderValue::from_static("br"));
    h.insert(VARY, HeaderValue::from_static("accept-encoding"));
    h.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    // Their address changes when they do; the page's does not.
    let keep = if path.starts_with("/a/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    h.insert(CACHE_CONTROL, HeaderValue::from_static(keep));
    r
}
