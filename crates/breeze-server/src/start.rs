//! From a folder and a few settings to a running server.

use std::cell::RefCell;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use breeze_login::keys::Identity;
use breeze_login::{hex, unhex};
use serde_json::Value;
use tokio::net::TcpListener;

use crate::api::{App, VERSION};
use crate::door::{Door, Legacy, UPGRADE_FOR};
use crate::keep::{self, Devices, Kept, Server};
use crate::units::Known;
use crate::{import, serve, tls};

pub struct Settings {
    pub at: SocketAddr,
    /// v5's own folder.
    pub home: PathBuf,
    /// 4.x's, to read once.
    pub from: PathBuf,
    pub legacy: Legacy,
    /// Names and addresses the certificate should also be good for.
    pub names: String,
    /// A certificate of the administrator's own: chain and key, PEM.
    pub cert: Option<(PathBuf, PathBuf)>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Like 4.x made them: 24 random bytes, URL-safe.
fn new_api_key() -> String {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).expect("the system's random source");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Everything there is to know before listening, and the socket.
pub async fn prepare(
    s: &Settings,
) -> io::Result<(TcpListener, std::sync::Arc<rustls::ServerConfig>, Rc<App>)> {
    std::fs::create_dir_all(&s.home)?;
    let mut server: Kept<Server> = Kept::open(&s.home, "server.json")?;
    let mut devices: Kept<Devices> = Kept::open(&s.home, "devices.json")?;
    let mut units: Kept<Vec<keep::Unit>> = Kept::open(&s.home, "units.json")?;
    if server.identity.is_empty() {
        let found = import::from_4x(&s.from)?;
        let key = found
            .as_ref()
            .and_then(|f| f.api_key.clone())
            .filter(|k| !k.is_empty());
        if let Some(f) = found {
            println!(
                "breeze-core: taking over from 4.x in {}: {} units, {} devices, {} programs, {} timers. Its files stay as they are.",
                s.from.display(),
                f.units.len(),
                f.old.len(),
                f.programs.len(),
                f.timers.len()
            );
            units.change(|u| *u = f.units)?;
            devices.change(|d| d.old = f.old)?;
            Kept::<Vec<Value>>::open(&s.home, "programs.json")?.change(|p| *p = f.programs)?;
            Kept::<Vec<Value>>::open(&s.home, "timers.json")?.change(|t| *t = f.timers)?;
        }
        // Last: until this is written, the next start begins again.
        server.change(|v| {
            v.identity = hex(Identity::new().seed());
            v.api_key = key.unwrap_or_else(new_api_key);
            v.since = now();
        })?;
    }
    let bad = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "server.json: the identity is damaged",
        )
    };
    let identity = Identity::from_seed(&unhex(&server.identity).ok_or_else(bad)?);

    let tls = match &s.cert {
        Some((cert, key)) => {
            let read = |p: &PathBuf| {
                std::fs::read_to_string(p)
                    .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", p.display())))
            };
            tls::config(&read(cert)?, &read(key)?)?
        }
        None => {
            let own = breeze_unit::find::own_address().await.map(Into::into);
            tls::certify(&mut server, tls::names(own, &s.names), now())?;
            tls::config(&server.tls_cert, &server.tls_key)?
        }
    };
    let listener = TcpListener::bind(s.at)
        .await
        .map_err(|e| io::Error::new(e.kind(), format!("cannot listen on {}: {e}", s.at)))?;
    let door = Door::new(identity, devices, s.legacy, server.since);
    let old = door.devices.old.len();
    println!(
        "breeze-core {VERSION}: {} units, on https://{}",
        units.len(),
        listener.local_addr()?
    );
    match door.legacy(now()) {
        Legacy::Allow => eprintln!(
            "breeze-core: !! BREEZE_LEGACY=allow: v1 and v2 logins work, and unencrypted HTTP with them. They rest on\n\
             breeze-core: !! cryptography that is no longer considered safe. Update every app, then remove this setting."
        ),
        Legacy::Upgrade if old > 0 => {
            let days = (server.since + UPGRADE_FOR).saturating_sub(now()) / 86_400;
            println!(
                "breeze-core: {old} old logins can still move to v3 by themselves, for {days} more days"
            );
        }
        _ => {}
    }
    let app = Rc::new(App {
        door: RefCell::new(door),
        units: RefCell::new(units.iter().cloned().map(Known::start).collect()),
        api_key: server.api_key.clone(),
    });
    Ok((listener, tls, app))
}

/// Run until told to stop.
pub async fn run(s: Settings) -> io::Result<()> {
    let (listener, tls, app) = prepare(&s).await?;
    let done = app.clone();
    tokio::select! {
        r = serve::run(listener, tls, app) => r?,
        () = asked_to_stop() => {}
    }
    // When each device was last seen is only noted while running.
    done.door.borrow().devices.save()
}

async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("signals");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
