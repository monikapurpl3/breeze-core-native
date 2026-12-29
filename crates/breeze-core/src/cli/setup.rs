//! `pair`: from an empty server to one with the units of the house. And
//! `fetch`: the keys of those that have none, from Midea.

use breeze_client::Client;
use breeze_midea::{Cloud, Session, whose};
use serde::Deserialize;
use serde_json::{Value, json};

use super::own::{here, ours, text};
use super::{Args, Said, ask, secret, sure};
use crate::start::Settings;

/// A unit, as the server's own list of them has it.
#[derive(Deserialize)]
struct Known {
    id: String,
    name: String,
    ip: String,
    #[serde(default)]
    has_v3_credentials: bool,
}

async fn known(c: &Client) -> Said<Vec<Known>> {
    #[derive(Deserialize)]
    struct All {
        units: Vec<Known>,
    }
    Ok(c.get::<All>("/api/config").await.map_err(text)?.units)
}

pub async fn pair(s: &Settings, a: &Args) -> Said<()> {
    let c = ours(s).await?;
    let quiet = a.has("no-prompt");
    let found: Vec<Value> = match a.value("ip") {
        // It says itself what it is, once it is asked to be added.
        Some(ip) if !ip.contains('/') => {
            vec![json!({"ip": ip, "known": false, "version": "?"})]
        }
        // Or a network: a server in a container is not in the one of the house.
        net => {
            println!("Looking for air conditioners. This takes a few seconds.");
            let at = net.map_or(String::new(), |n| {
                format!("?subnet={}", n.replace('/', "%2F"))
            });
            let v: Value = c.get(&format!("/api/units/scan{at}")).await.map_err(text)?;
            v["candidates"].as_array().cloned().unwrap_or_default()
        }
    };
    if found.is_empty() {
        println!("None answered. They have to be on, and in the same network as this machine.");
        println!("If you know the address of one: breeze-core pair --ip 192.168.1.50");
        println!("If this is a container: breeze-core pair --ip 192.168.1.0/24, with your network");
    }
    let mut keyless = 0;
    for f in &found {
        let ip = f["ip"].as_str().unwrap_or_default();
        if f["known"] == true {
            println!("  {ip}  is in already");
            continue;
        }
        let named = match quiet {
            true => None,
            false => {
                println!("  {ip}  is new{}", wifi(f));
                ask("    What is it called? (nothing: leave it out) ")
            }
        };
        let name = match named.as_deref().or(a.value("name")) {
            // Nobody to ask, or asked not to: it has a name for now.
            None => None,
            Some("") => continue,
            Some(n) => Some(n.to_string()),
        };
        let v: Value = c
            .ask("POST", "/api/units", &json!({"ip": ip, "name": name}))
            .await
            .map_err(|e| format!("{ip}: {e}"))?;
        println!("    {} is in.", v["name"].as_str().unwrap_or(ip));
        keyless += usize::from(v["has_v3_credentials"] != true && f["version"] != "V2");
    }
    if keyless > 0 {
        println!("\nMost units do nothing without a key, and only Midea has it.");
        if !quiet && sure("Fetch it now, with the account of the app the unit is paired with?") {
            fetch(s, a).await?;
        } else {
            println!("When you have the account at hand: breeze-core fetch");
        }
    }
    let mut at = super::own::at(s, &*here(s)?);
    let everywhere = here(s)?.at.starts_with("0.0.0.0");
    if let Some(ip) = breeze_unit::find::own_address()
        .await
        .filter(|_| everywhere)
    {
        at.set_ip(ip.into());
    }
    println!("\nThe server is at https://{at}. For a phone or a browser:");
    println!("  breeze-core api-key       what it asks for first");
    println!("  breeze-core approve CODE  the code it shows then");
    if at.ip().is_loopback() {
        println!("It only listens to this machine.");
        if cfg!(windows) {
            println!("For the home network, run its setup again and choose the local network.");
        } else {
            println!("For the home network, set BREEZE_HOST=0.0.0.0 in");
            println!("/etc/breeze-core/breeze-core.env; for a name of its own: breeze-core proxy");
        }
    }
    Ok(())
}

fn wifi(f: &Value) -> String {
    let ssid = f["ssid"].as_str().filter(|s| !s.is_empty());
    ssid.map(|s| format!(" (it calls itself {s})"))
        .unwrap_or_default()
}

fn cloud(name: &str) -> Said<Cloud> {
    match &name.to_lowercase().replace(['-', ' ', '_'], "")[..] {
        "smarthome" | "msmarthome" => Ok(Cloud::SmartHome),
        "meiju" => Ok(Cloud::Meiju),
        "nethome" | "nethomeplus" => Err(breeze_midea::Error::NetHomeOnly.to_string()),
        _ => Err(format!("{name:?} is neither smarthome nor meiju")),
    }
}

pub async fn fetch(s: &Settings, a: &Args) -> Said<()> {
    let c = ours(s).await?;
    let all = known(&c).await?;
    let mut wanted = Vec::new();
    // Those that were named, or those without one.
    let named = match a.words.first().map(|w| &w[..]) {
        Some("fetch") => &a.words[1..],
        _ => &[],
    };
    for n in named {
        let is = |u: &&Known| u.name.to_lowercase() == n.to_lowercase() || u.ip == *n || u.id == *n;
        wanted.push(
            all.iter()
                .find(is)
                .ok_or(format!("no unit is called {n:?}"))?,
        );
    }
    if named.is_empty() {
        wanted.extend(all.iter().filter(|u| !u.has_v3_credentials));
    }
    if wanted.is_empty() {
        println!("Every unit has its key. To fetch one again: breeze-core fetch NAME");
        return Ok(());
    }
    let names: Vec<_> = wanted.iter().map(|u| &u.name[..]).collect();
    println!("For: {}.", names.join(", "));
    println!("Midea gives a unit's key only to the account it is paired with in Midea's app.");
    println!("The password is for one login there. It is not kept, and not shown.\n");

    let account = match a.value("account") {
        Some(n) => n.to_string(),
        None => ask("That account (e-mail or telephone number): ")
            .filter(|n| !n.is_empty())
            .ok_or("say which account: --account someone@example.org")?,
    };
    let from = match a.value("cloud") {
        Some(n) => {
            let from = cloud(n)?;
            if !from.knows(&account).await.map_err(text)? {
                return Err(format!("{} does not know that account", from.name()));
            }
            from
        }
        None => whose(&account).await.map_err(text)?,
    };
    println!("{} has that account.", from.name());
    let session = login(from, &account, a.has("password-stdin")).await?;
    let theirs = session.units().await.map_err(text)?;
    let mut missing = Vec::new();
    for u in wanted {
        let id: u64 = u.id.parse().map_err(text)?;
        if !theirs.iter().any(|t| t.id == id) {
            println!("  {}: not one of this account's units", u.name);
            missing.push(&u.name[..]);
            continue;
        }
        let token = match session.token(id).await {
            Ok(t) => t,
            Err(e) => {
                println!("  {}: {e}", u.name);
                missing.push(&u.name[..]);
                continue;
            }
        };
        let body = json!({"ip": u.ip, "name": u.name, "token": token.token, "key": token.key});
        c.ask::<Value>("POST", "/api/units", &body)
            .await
            .map_err(|e| format!("{}: {e}", u.name))?;
        println!("  {}: {}", u.name, answers(&c, &u.id).await);
    }
    match missing.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "still without a key: {}. If somebody else set it up, it takes their account",
            missing.join(", ")
        )),
    }
}

async fn login(from: Cloud, account: &str, from_input: bool) -> Said<Session> {
    let mut tries = if from_input { 1 } else { 3 };
    loop {
        let p = secret("Its password (it is not shown): ", from_input)?;
        tries -= 1;
        match from.login(account, &p).await {
            Err(
                e @ breeze_midea::Error::Refused {
                    code: 3101 | 3102, ..
                },
            ) if tries > 0 => println!("{e}."),
            r => return r.map_err(text),
        }
    }
}

/// Whether the unit takes its key: it does if it says anything at all.
async fn answers(c: &Client, id: &str) -> &'static str {
    for _ in 0..16 {
        breeze_client::sleep(500).await;
        let all = c.units().await.unwrap_or_default();
        if all.iter().any(|u| u.id == id && u.online) {
            return "has its key, and answers";
        }
    }
    "has its key, but does not answer yet. Is it on? It is tried again by itself"
}
