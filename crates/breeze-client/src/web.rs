//! Requests from a page, through the browser. Which certificates are good is
//! the browser's business here; that the server is the right one, the login
//! still finds out.

use js_sys::{Array, Promise, Reflect, Uint8Array};
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortSignal, Headers, ReadableStreamDefaultReader, Request, RequestCache, RequestCredentials,
    RequestInit, RequestRedirect, Response, Window,
};

use crate::{Error, Result};

const ANSWER_MS: u32 = 20_000;
/// The server says something at least every 15 seconds.
const SILENCE_MS: u64 = 40_000;

/// For the same code as elsewhere; the browser does not ask us.
pub enum Trust {
    Public,
    Pinned(#[allow(dead_code)] Vec<Vec<u8>>),
    Anything,
    Old,
}

fn window() -> Window {
    web_sys::window().expect("a page")
}

fn after(ms: u64) -> Promise {
    Promise::new(&mut |done, _| {
        let ms = i32::try_from(ms).unwrap_or(i32::MAX);
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&done, ms);
    })
}

pub async fn sleep(ms: u64) {
    let _ = JsFuture::from(after(ms)).await;
}

fn why(e: JsValue) -> Error {
    let message = Reflect::get(&e, &"message".into()).ok();
    let text = message.and_then(|m| m.as_string());
    Error::Unreachable(text.unwrap_or_else(|| "the browser could not reach it".into()))
}

pub struct Wire {
    /// Empty for the server the page is from.
    base: String,
}

impl Wire {
    /// A page talks to the server it is from, and to no other.
    pub fn new(urls: &[String], _: Trust) -> Result<Wire> {
        let base = urls
            .first()
            .map_or("", |u| u.trim().trim_end_matches('/'))
            .to_string();
        Ok(Wire { base })
    }

    pub fn unknown(&self) -> Option<Vec<u8>> {
        None
    }

    pub fn refresh(&self) {}

    async fn begin(
        &self,
        method: &str,
        path: &str,
        headers: &[(&'static str, String)],
        body: Vec<u8>,
        patience: Option<u32>,
    ) -> Result<Response> {
        let h = Headers::new().map_err(why)?;
        for (k, v) in headers {
            h.set(k, v).map_err(why)?;
        }
        let init = RequestInit::new();
        init.set_method(method);
        init.set_cache(RequestCache::NoStore);
        init.set_credentials(RequestCredentials::Omit);
        // A signed request goes to the server it is for, or nowhere.
        init.set_redirect(RequestRedirect::Error);
        if !body.is_empty() {
            h.set("content-type", "application/json").map_err(why)?;
            init.set_body(&Uint8Array::from(&body[..]));
        }
        init.set_headers(&h);
        if let Some(ms) = patience {
            init.set_signal(Some(&AbortSignal::timeout_with_u32(ms)));
        }
        let url = format!("{}{path}", self.base);
        let r = Request::new_with_str_and_init(&url, &init).map_err(why)?;
        let r = JsFuture::from(window().fetch_with_request(&r)).await;
        r.map_err(why)?.dyn_into().map_err(why)
    }

    pub async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&'static str, String)],
        body: Vec<u8>,
    ) -> Result<(u16, Vec<u8>)> {
        let r = self
            .begin(method, path, headers, body, Some(ANSWER_MS))
            .await?;
        let b = JsFuture::from(r.array_buffer().map_err(why)?)
            .await
            .map_err(why)?;
        Ok((r.status(), Uint8Array::new(&b).to_vec()))
    }

    pub async fn open(
        &self,
        path: &str,
        headers: &[(&'static str, String)],
    ) -> Result<(u16, Body)> {
        let r = self.begin("GET", path, headers, Vec::new(), None).await?;
        let body = r
            .body()
            .ok_or_else(|| Error::Garbled("nothing to listen to".into()))?;
        let reader = body.get_reader().dyn_into().map_err(|e| why(e.into()))?;
        Ok((r.status(), Body(reader)))
    }
}

pub struct Body(ReadableStreamDefaultReader);

impl Body {
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        let first = Array::of2(&self.0.read(), &after(SILENCE_MS));
        let got = JsFuture::from(Promise::race(&first)).await.map_err(why)?;
        if got.is_undefined() {
            return Err(Error::Unreachable("it went silent".into()));
        }
        let value = Reflect::get(&got, &"value".into()).map_err(why)?;
        Ok(value.dyn_ref::<Uint8Array>().map(Uint8Array::to_vec))
    }

    pub async fn rest(mut self) -> Vec<u8> {
        let mut all = Vec::new();
        while let Ok(Some(b)) = self.next().await {
            all.extend(b);
        }
        all
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        // If it broke by itself, this fails, and nobody has to know.
        let over = JsFuture::from(self.0.cancel());
        wasm_bindgen_futures::spawn_local(async move { drop(over.await) });
    }
}
