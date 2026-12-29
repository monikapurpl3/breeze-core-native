//! What takes time: reaching a server, listening to it, pairing with it. Each
//! runs beside the core and tells it what happens, with the visit it belongs
//! to: what an earlier one still has to say is nothing any more.

use std::sync::Arc;
use std::time::Duration;

use breeze_client::{Client, Error, Event, Old, Result, pair, pair_old, upgrade};
use breeze_login::keys::Identity;
use breeze_login::{hex, unhex};
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::sleep;

use crate::keep::{Login, Server};

/// What the core hears.
pub(crate) enum Heard {
    /// The way in is there. The login, if it is another one now.
    In(Arc<Client>, Option<Login>),
    Event(Event),
    /// It broke, and how often in a row.
    Broke(Error, u32),
    /// The server does not know this phone (any more).
    Stranger,
    /// A code to show, and how many seconds it is good.
    Code {
        code: String,
        seconds: i64,
        old: bool,
    },
    Paired(Login),
    NotPaired(Error),
}

pub(crate) type Tell = UnboundedSender<(u64, Heard)>;

/// The first wait after a break, and the longest.
const WAIT: (Duration, Duration) = (Duration::from_millis(400), Duration::from_secs(10));

/// The client for a login that needs nothing from the server first.
pub(crate) fn ready(login: &Login) -> Option<Client> {
    let Login::V3 { seed, profile } = login else {
        return None;
    };
    Client::new(profile, Identity::from_seed(&unhex(seed)?)).ok()
}

/// Be at a server, for as long as nobody ends this task.
pub(crate) async fn stay(server: Server, ready: Option<Arc<Client>>, visit: u64, tell: Tell) {
    let say = |h| tell.send((visit, h)).is_ok();
    let mut breaks = 0;
    let mut wait = WAIT.0;
    let mut client = ready;
    loop {
        let e = match &client {
            Some(c) => listen(c, &mut breaks, &mut wait, &say).await,
            None => match enter(&server.login).await {
                Ok((c, login)) => {
                    let c = Arc::new(c);
                    client = Some(c.clone());
                    say(Heard::In(c, login));
                    continue;
                }
                Err(e) => e,
            },
        };
        if e.is_stranger() {
            say(Heard::Stranger);
            return;
        }
        // A 4.x server that broke off, or says no, may be a v5 one from now on:
        // in again from the beginning. The first no is not worth a word.
        if client.as_ref().is_some_and(|c| c.is_old()) {
            client = None;
            if breaks == 0 && matches!(e, Error::Refused { .. }) {
                breaks = 1;
                continue;
            }
        }
        breaks += 1;
        if !say(Heard::Broke(e, breaks)) {
            return;
        }
        sleep(wait).await;
        wait = (wait * 2).min(WAIT.1);
    }
}

async fn listen(
    c: &Client,
    breaks: &mut u32,
    wait: &mut Duration,
    say: &impl Fn(Heard) -> bool,
) -> Error {
    let mut live = match c.listen().await {
        Ok(l) => l,
        Err(e) => return e,
    };
    loop {
        match live.next().await {
            Ok(e) => {
                (*breaks, *wait) = (0, WAIT.0);
                say(Heard::Event(e));
            }
            Err(e) => return e,
        }
    }
}

/// The ways a server that was `http://` can be reached now that it may be a
/// v5 one: encrypted, at the same place.
fn encrypted(url: &str) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.into(),
    }
}

/// With an old login: a v3 one if the server can, or as it always was.
async fn enter(login: &Login) -> Result<(Client, Option<Login>)> {
    if let Some(c) = ready(login) {
        return Ok((c, None));
    }
    let lost = || Error::Refused {
        status: 401,
        code: "unknown_device".into(),
        text: "the saved login is damaged: pair again".into(),
    };
    let (Login::Old { urls, api_key, .. }, Some(old)) = (login, login.old()) else {
        return Err(lost());
    };
    let me = Identity::new();
    for u in urls {
        let new = tokio::select! {
            r = async { upgrade(&encrypted(u), api_key, &old, &me).await } => r,
            () = four(std::slice::from_ref(u)) => break,
        };
        match new {
            Ok(mut profile) => {
                for more in urls.iter().map(|u| encrypted(u)) {
                    if !profile.urls.contains(&more) {
                        profile.urls.push(more);
                    }
                }
                let new = Login::V3 {
                    seed: hex(me.seed()),
                    profile,
                };
                let c = ready(&new).ok_or_else(lost)?;
                return Ok((c, Some(new)));
            }
            // It does not know what that is: a 4.x server.
            Err(Error::Refused { status: 404, .. }) => break,
            // It knows, and says no: it will not know the old way either.
            Err(Error::Refused { status: 401, .. }) => return Err(lost()),
            // Not here, not encrypted, not v5: the old way finds out.
            Err(_) => {}
        }
    }
    let c = Client::old(urls, api_key, old)?;
    c.get::<serde_json::Value>("/api/units")
        .await
        .map_err(|e| match e {
            // A clock that is wrong, a number used twice: another time.
            Error::Refused {
                status: 401,
                ref code,
                ..
            } if !matches!(&code[..], "clock_skew" | "replay" | "incomplete_signature") => lost(),
            e => e,
        })?;
    Ok((c, None))
}

// ---- pairing -------------------------------------------------------------------------

/// Where to look for the server that somebody typed. With `http://` or with
/// nothing in front it is asked for encryption first: that is how 4.x's
/// address was written, and the server there may be a v5 one by now.
pub(crate) fn addresses(typed: &str) -> Vec<String> {
    let t = typed.trim().trim_end_matches('/');
    let bare = match t.split_once("://") {
        Some(("http", rest)) => rest,
        Some(_) => return vec![t.into()],
        None => t,
    };
    // Encrypted, or, to a 4.x server at home, not.
    vec![format!("https://{bare}"), format!("http://{bare}")]
}

pub(crate) async fn pairing(url: String, key: String, label: String, visit: u64, tell: Tell) {
    let say = |h| tell.send((visit, h)).is_ok();
    let done = pair_somehow(&url, &key, &label, &say).await;
    say(match done {
        Ok(l) => Heard::Paired(l),
        Err(e) => Heard::NotPaired(e),
    });
}

async fn pair_somehow(
    url: &str,
    key: &str,
    label: &str,
    say: &impl Fn(Heard) -> bool,
) -> Result<Login> {
    let ways = addresses(url);
    let me = Identity::new();
    let mut wrong = None;
    for w in ways.iter().filter(|w| w.starts_with("https://")) {
        let tried = tokio::select! {
            r = pair(w, key, label, &me) => r,
            () = four(&ways) => Err(Error::Unreachable("it does not encrypt".into())),
        };
        match tried {
            Ok(p) => {
                say(Heard::Code {
                    code: p.code.clone(),
                    seconds: 300,
                    old: false,
                });
                while !patiently(p.approved().await)?.unwrap_or(false) {
                    sleep(Duration::from_millis(1_200)).await;
                }
                return Ok(Login::V3 {
                    seed: hex(me.seed()),
                    profile: p.finish().await?,
                });
            }
            // A 4.x server behind something that encrypts.
            Err(Error::Refused { status: 404, .. }) => {
                return pair_with_4x(w, key, label, say).await;
            }
            Err(e @ Error::Refused { .. }) => return Err(e),
            Err(e) => wrong = wrong.or(Some(e)),
        }
    }
    for w in ways.iter().filter(|w| w.starts_with("http://")) {
        match pair_with_4x(w, key, label, say).await {
            Err(e @ Error::Unreachable(_)) => wrong = wrong.or(Some(e)),
            r => return r,
        }
    }
    Err(wrong.unwrap_or_else(|| Error::Unreachable("no address".into())))
}

/// Ends once somebody at one of the `http://` addresses has shown to be a 4.x
/// server, by not knowing the first word of a v3 login. One at home lets an
/// encrypted greeting hang, and nobody should have to wait until that is
/// given up. It is asked in plain, and so without the key.
async fn four(ways: &[String]) {
    for w in ways.iter().filter(|w| w.starts_with("http://")) {
        let Ok(c) = Client::old(std::slice::from_ref(w), "", Old::Token(String::new())) else {
            continue;
        };
        let hello = c.with_key("", "POST", "/api/v3/hello", serde_json::json!({}));
        if matches!(hello.await, Err(Error::Refused { status: 404, .. })) {
            return;
        }
    }
    std::future::pending().await
}

async fn pair_with_4x(
    url: &str,
    key: &str,
    label: &str,
    say: &impl Fn(Heard) -> bool,
) -> Result<Login> {
    let p = pair_old(url, key, label).await?;
    say(Heard::Code {
        code: p.code.clone(),
        seconds: p.seconds,
        old: true,
    });
    loop {
        if let Some(Old::Key { id, seed }) = patiently(p.approved().await)?.flatten() {
            return Ok(Login::Old {
                urls: vec![url.into()],
                api_key: key.into(),
                token: None,
                key: Some((id, hex(&seed))),
            });
        }
        sleep(Duration::from_millis(1_200)).await;
    }
}

/// The server may be away for a moment; the code is still good.
fn patiently<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(Error::Unreachable(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_people_type() {
        assert_eq!(
            addresses(" https://ac.example.org/ "),
            ["https://ac.example.org"]
        );
        assert_eq!(
            addresses("10.0.0.2:8420"),
            ["https://10.0.0.2:8420", "http://10.0.0.2:8420"]
        );
        // As it is written on 4.x's paper, to a server that may be newer.
        assert_eq!(addresses("http://10.0.0.2"), addresses("10.0.0.2/"));
        assert_eq!(encrypted("http://10.0.0.2:8420"), "https://10.0.0.2:8420");
    }
}
