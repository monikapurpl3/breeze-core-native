//! How the command line comes in: with a login of its own, like any other
//! device. On the server's machine, whoever may read the server's folder has
//! the household's key, and with that it lets itself in, once.

use std::net::SocketAddr;
use std::path::PathBuf;

use breeze_client::{Admin, Client, Profile, pair};
use breeze_login::keys::Identity;
use breeze_login::{hex, unhex};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Args, Said, ask, secret};
use crate::keep::{Kept, Server};
use crate::start::Settings;
use crate::tls;

#[derive(Serialize, Deserialize)]
struct Login {
    seed: String,
    profile: Profile,
}

pub fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn file() -> PathBuf {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(f) = var("BREEZE_CLI_PROFILE") {
        return f;
    }
    let base = var("XDG_CONFIG_HOME")
        .or_else(|| var("HOME").map(|h| h.join(".config")))
        .or_else(|| var("APPDATA"));
    base.unwrap_or_default()
        .join("breeze-core")
        .join("login.json")
}

fn saved() -> Option<Login> {
    serde_json::from_slice(&std::fs::read(file()).ok()?).ok()
}

fn save(l: &Login) -> Said<()> {
    let file = file();
    let dir = file.parent().expect("a folder");
    let text = serde_json::to_vec_pretty(l).map_err(text)?;
    std::fs::create_dir_all(dir)
        .and_then(|()| crate::keep::write_private(&file, &text))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))
}

fn client(l: &Login) -> Said<Client> {
    let seed = unhex(&l.seed).ok_or("the saved login is damaged; log in again")?;
    Client::new(&l.profile, Identity::from_seed(&seed)).map_err(text)
}

/// What the server on this machine keeps about itself.
pub fn here(s: &Settings) -> Said<Kept<Server>> {
    let known: Kept<Server> = Kept::open(&s.home, "server.json").map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => {
            format!(
                "only root and the server itself may read {}: use sudo",
                s.home.display()
            )
        }
        _ => e.to_string(),
    })?;
    if known.api_key.is_empty() {
        return Err(format!(
            "no server has run with {} yet. If it is on another machine: breeze-core login ADDRESS",
            s.home.display()
        ));
    }
    Ok(known)
}

/// Where it listens, as seen from here.
pub fn at(s: &Settings, known: &Server) -> SocketAddr {
    let mut at = known.at.parse().unwrap_or(s.at);
    if at.ip().is_unspecified() {
        at.set_ip([127, 0, 0, 1].into());
    }
    at
}

/// With the household's key, for letting devices in and putting them out.
pub fn admin(s: &Settings) -> Said<Admin> {
    let known = here(s)?;
    let at = at(s, &known);
    // On this machine it needs no encryption; at another of its addresses it
    // does, and we know its key.
    let (url, pin) = match (at.ip().is_loopback(), &s.cert) {
        (true, _) => (format!("http://{at}"), None),
        (false, None) => {
            let (_, key) = tls::config(&known.tls_cert, &known.tls_key).map_err(text)?;
            (format!("https://{at}"), Some(key))
        }
        (false, Some(_)) => (format!("https://{at}"), None),
    };
    Admin::new(&url, &known.api_key, pin).map_err(text)
}

/// Somebody who may ask everything.
pub async fn ours(s: &Settings) -> Said<Client> {
    let local = here(s);
    if let Some(l) = saved() {
        let c = client(&l)?;
        match c.get::<Value>("/api/auth/whoami").await {
            Ok(_) => return Ok(c),
            // Put out, or the server began anew. Here that is soon mended.
            Err(e) if e.is_stranger() && local.is_ok() => {}
            Err(e) if e.is_stranger() => {
                return Err(
                    "the server no longer knows this machine: breeze-core login ADDRESS".into(),
                );
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let known = local?;
    let me = Identity::new();
    let url = format!("https://{}", at(s, &known));
    let name = hostname::get().ok().and_then(|h| h.into_string().ok());
    let label = format!(
        "command line on {}",
        name.as_deref().unwrap_or("the server")
    );
    let p = pair(&url, &known.api_key, &label, &me).await.map_err(|e| {
        let look = match cfg!(windows) {
            true => "services.msc: Breeze Core",
            false => "systemctl status breeze-core",
        };
        format!("{e}. Is it running? ({look})")
    })?;
    admin(s)?.approve(&p.code).await.map_err(text)?;
    while !p.approved().await.map_err(text)? {
        breeze_client::sleep(50).await;
    }
    let l = Login {
        seed: hex(me.seed()),
        profile: p.finish().await.map_err(text)?,
    };
    save(&l)?;
    client(&l)
}

/// `login ADDRESS`: for a machine that is not the server.
pub async fn login(a: &Args) -> Said<()> {
    let typed = a.words.get(1).map(|w| &w[..]).or(a.value("base-url"));
    let url = typed.ok_or("say where: breeze-core login https://breeze.example.org")?;
    let url = match url.contains("://") {
        true => url.trim_end_matches('/').to_string(),
        false => format!("https://{}", url.trim_end_matches('/')),
    };
    println!("The household's key: on the server, `breeze-core api-key` shows it.");
    let key = secret("Key (it is not shown): ", a.has("password-stdin"))?;
    let me = Identity::new();
    let name = hostname::get().ok().and_then(|h| h.into_string().ok());
    let label = name.map_or("command line".into(), |n| format!("command line on {n}"));
    let p = pair(&url, key.trim(), &label, &me).await.map_err(text)?;
    println!(
        "\n  {}\n\nOn the server: breeze-core approve {}",
        p.code, p.code
    );
    println!("Or on a device that is already in: Settings, Devices.");
    while !p.approved().await.map_err(text)? {
        breeze_client::sleep(1_000).await;
    }
    save(&Login {
        seed: hex(me.seed()),
        profile: p.finish().await.map_err(text)?,
    })?;
    println!("In. The other commands work from here now.");
    Ok(())
}

/// A code, from the command line or from whoever is asked.
pub fn code(a: &Args) -> Said<String> {
    let typed = a.words.get(1).cloned();
    let typed = typed.or_else(|| ask("The code the new device shows: "));
    typed.ok_or("say which: breeze-core approve CODE".into())
}
