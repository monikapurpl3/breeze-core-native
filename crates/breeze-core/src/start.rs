//! From a folder and a few settings to a running server.

use std::cell::RefCell;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use breeze_api::Program;
use breeze_login::keys::Identity;
use breeze_login::{hex, unhex};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::api::{App, Certificate, VERSION};
use crate::door::{Door, Legacy, UPGRADE_FOR, is_home};
use crate::house::House;
use crate::keep::{self, Devices, Kept, Server};
use crate::proxies::Proxies;
use crate::report::About;
use crate::timers::Timer;
use crate::{clock, import, log, serve, tls};

pub struct Settings {
    pub at: SocketAddr,
    /// v5's own folder.
    pub home: PathBuf,
    /// 4.x's, to read once.
    pub from: PathBuf,
    pub legacy: Legacy,
    /// Names and addresses the certificate should also be good for.
    pub names: String,
    /// Proxies on other machines, whose word about their callers is taken.
    pub proxies: Proxies,
    /// A certificate of the administrator's own: chain and key, PEM.
    pub cert: Option<(PathBuf, PathBuf)>,
    pub state_log: Option<PathBuf>,
    /// In seconds.
    pub log_every: u64,
}

/// Where things are when nobody says otherwise: v5's folder, and 4.x's.
pub fn folders() -> (PathBuf, PathBuf) {
    if cfg!(windows) {
        let all = std::env::var_os("ProgramData").unwrap_or_else(|| "C:\\ProgramData".into());
        let was = PathBuf::from(all).join("breeze-core");
        // Inside the folder whose permissions the installer has seen to.
        (was.join("v5"), was)
    } else {
        ("/var/lib/breeze-core".into(), "/etc/breeze-core".into())
    }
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

/// The first start: somebody new, with what a 4.x server left in `from`, if
/// there is one. Nothing if there has been a start before.
pub fn take_over(home: &Path, from: &Path) -> io::Result<()> {
    let mut server: Kept<Server> = Kept::open(home, "server.json")?;
    if !server.identity.is_empty() {
        return Ok(());
    }
    let found = import::from_4x(from)?;
    let key = found.as_ref().and_then(|f| f.api_key.clone());
    if let Some(f) = found {
        println!(
            "breeze-core: taking over from 4.x in {}: {} units, {} devices, {} programs, {} timers. Its files stay as they are.",
            from.display(),
            f.units.len(),
            f.old.len(),
            f.programs.len(),
            f.timers.len()
        );
        Kept::<Vec<keep::Unit>>::open(home, "units.json")?.change(|u| *u = f.units)?;
        Kept::<Devices>::open(home, "devices.json")?.change(|d| d.old = f.old)?;
        Kept::<Vec<Program>>::open(home, "programs.json")?.change(|p| *p = f.programs)?;
        Kept::<Vec<Timer>>::open(home, "timers.json")?.change(|t| *t = f.timers)?;
    }
    // Last: until this is written, the next start begins again.
    server.change(|v| {
        v.identity = hex(Identity::new().seed());
        v.api_key = key.filter(|k| !k.is_empty()).unwrap_or_else(new_api_key);
        v.since = now();
    })
}

/// Everything there is to know before listening, and the socket.
pub async fn prepare(
    s: &Settings,
) -> io::Result<(TcpListener, std::sync::Arc<rustls::ServerConfig>, Rc<App>)> {
    std::fs::create_dir_all(&s.home)?;
    take_over(&s.home, &s.from)?;
    let mut server: Kept<Server> = Kept::open(&s.home, "server.json")?;
    let devices: Kept<Devices> = Kept::open(&s.home, "devices.json")?;
    let units: Kept<Vec<keep::Unit>> = Kept::open(&s.home, "units.json")?;
    let programs: Kept<Vec<Program>> = Kept::open(&s.home, "programs.json")?;
    let timers: Kept<Vec<Timer>> = Kept::open(&s.home, "timers.json")?;
    let bad = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "server.json: the identity is damaged",
        )
    };
    let identity = Identity::from_seed(&unhex(&server.identity).ok_or_else(bad)?);

    let (tls, public) = match &s.cert {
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
    let at = listener.local_addr()?.to_string();
    if server.at != at {
        server.change(|v| v.at = at)?;
    }
    let vouched = identity.vouch(&public);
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
    let at = listener.local_addr()?;
    let reached = match at.ip() {
        ip if ip.is_unspecified() => breeze_unit::find::own_address().await.map(Into::into),
        ip => Some(ip).filter(|ip| is_home(*ip) && !ip.is_loopback()),
    };
    let addresses = reached.map(|ip| format!("https://{}", SocketAddr::new(ip, at.port())));
    let addresses = addresses.into_iter().collect();
    let app = Rc::new(App {
        door: RefCell::new(door),
        house: RefCell::new(House::new(units)),
        programs: RefCell::new(programs),
        timers: RefCell::new(timers),
        record: RefCell::default(),
        news: watch::Sender::default(),
        finished: tokio::sync::Notify::new(),
        scanning: tokio::sync::Mutex::default(),
        about: About {
            at: listener.local_addr()?,
            addresses,
            home: s.home.clone(),
            own_certificate: s.cert.is_none(),
            state_log: s.state_log.clone(),
            started: clock::unix(),
        },
        proxies: s.proxies.clone(),
        api_key: server.api_key.clone(),
        certificate: Certificate {
            key: STANDARD.encode(public),
            signature: STANDARD.encode(&vouched[..]),
        },
    });
    tokio::task::spawn_local(app.clone().keep_time());
    tokio::task::spawn_local(app.clone().look_for_lost());
    if let Some(path) = &s.state_log {
        tokio::task::spawn_local(log::keep(app.clone(), path.clone(), s.log_every));
    }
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
