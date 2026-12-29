//! Who may come in.

use super::own::{admin, code, here, text};
use super::{Args, Said};
use crate::clock;
use crate::start::Settings;

pub fn api_key(s: &Settings) -> Said<()> {
    println!("{}", here(s)?.api_key);
    Ok(())
}

pub async fn approve(s: &Settings, a: &Args) -> Said<()> {
    let code = code(a)?.trim().to_uppercase();
    let label = admin(s)?.approve(&code).await.map_err(|e| match e {
        breeze_client::Error::Refused { status: 404, .. } => {
            format!("no device is waiting with the code {code}")
        }
        e => e.to_string(),
    })?;
    println!("{label} is in.");
    Ok(())
}

pub async fn devices(s: &Settings) -> Said<()> {
    let all = admin(s)?.devices().await.map_err(text)?;
    if all.is_empty() {
        println!("Nobody is in yet. A new device shows a code: breeze-core approve CODE");
    }
    let wide = all
        .iter()
        .map(|d| d.label.chars().count())
        .max()
        .unwrap_or(0);
    for d in all {
        let seen = match d.last_used {
            Some(t) => format!("last seen {}", clock::text(t as i64).replace('T', " ")),
            None => "not seen yet".into(),
        };
        let old = match d.auth_version {
            v @ ..3 => format!(", old login (v{v})"),
            _ => String::new(),
        };
        let id = d.id.get(..12).unwrap_or(&d.id);
        println!("{id}  {:wide$}  {seen}{old}", d.label);
    }
    Ok(())
}

pub async fn revoke(s: &Settings, a: &Args) -> Said<()> {
    let begin = a.word("revoke ID")?;
    let server = admin(s)?;
    let all = server.devices().await.map_err(text)?;
    let mut like = all.iter().filter(|d| d.id.starts_with(begin));
    let (Some(d), None) = (like.next(), like.next()) else {
        return Err(format!(
            "{begin:?} is not the beginning of exactly one id; see breeze-core devices"
        ));
    };
    server.revoke(&d.id).await.map_err(text)?;
    println!("{} is out.", d.label);
    Ok(())
}
