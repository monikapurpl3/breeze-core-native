use std::env::var;
use std::path::PathBuf;
use std::process::ExitCode;

use breeze_client::Admin;
use breeze_server::door::Legacy;
use breeze_server::keep::{Kept, Server};
use breeze_server::start::{Settings, run};
use breeze_server::{clock, log, tls};

const HELP: &str = "\
breeze-core: control Midea air conditioners at home

  breeze-core serve         run the server

On the server itself, with sudo if need be:
  breeze-core approve CODE  let in the device that shows this code
  breeze-core devices       the devices that may log in
  breeze-core revoke ID     put one out; the beginning of its id is enough
  breeze-core api-key       show the household's key, to type into a new device

Settings, from the environment:
  BREEZE_HOST          the address to listen on (127.0.0.1)
  BREEZE_PORT          the port (8420)
  BREEZE_HOME          where v5 keeps its files (/var/lib/breeze-core)
  BREEZE_FROM          4.x's folder, read once on the first start (/etc/breeze-core)
  BREEZE_NAMES         more names for the certificate, separated by commas
  BREEZE_CERT, BREEZE_CERT_KEY
                       your own certificate and its key, PEM, instead of the server's
  BREEZE_LEGACY        what v1 and v2 logins may do: upgrade (themselves to v3, for 30
                       days; the default), allow (everything: not recommended), refuse
  BREEZE_STATE_LOG     write every unit's state to this CSV file (on: states.csv in
                       BREEZE_HOME)
  BREEZE_STATE_LOG_INTERVAL
                       how often: 90s, 5m (the default), 1h
";

fn settings() -> Result<Settings, String> {
    let get = |k: &str, or: &str| {
        var(k)
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| or.to_string())
    };
    let (host, port) = (get("BREEZE_HOST", "127.0.0.1"), get("BREEZE_PORT", "8420"));
    let host = host
        .parse()
        .map_err(|_| format!("BREEZE_HOST: {host:?} is not an address"))?;
    let port = port
        .parse()
        .map_err(|_| format!("BREEZE_PORT: {port:?} is not a port"))?;
    let legacy = get("BREEZE_LEGACY", "upgrade");
    let cert = match (var("BREEZE_CERT"), var("BREEZE_CERT_KEY")) {
        (Ok(c), Ok(k)) => Some((PathBuf::from(c), PathBuf::from(k))),
        (Err(_), Err(_)) => None,
        _ => return Err("BREEZE_CERT and BREEZE_CERT_KEY go together".into()),
    };
    let home = PathBuf::from(get("BREEZE_HOME", "/var/lib/breeze-core"));
    let every = get("BREEZE_STATE_LOG_INTERVAL", "5m");
    let every = log::seconds(&every)
        .filter(|s| *s >= log::LEAST)
        .ok_or(format!(
            "BREEZE_STATE_LOG_INTERVAL: {every:?} is not a time of at least {} s",
            log::LEAST
        ))?;
    Ok(Settings {
        at: std::net::SocketAddr::new(host, port),
        state_log: log::path(&get("BREEZE_STATE_LOG", ""), &home),
        log_every: every,
        home,
        from: get("BREEZE_FROM", "/etc/breeze-core").into(),
        // A word it does not know must not quietly become the default.
        legacy: Legacy::parse(&legacy).ok_or(format!(
            "BREEZE_LEGACY: {legacy:?} is not upgrade, allow or refuse"
        ))?,
        names: get("BREEZE_NAMES", ""),
        cert,
    })
}

/// The commands for a server that is running on this machine.
async fn admin(s: &Settings, args: &[String]) -> Result<(), String> {
    let known: Kept<Server> = Kept::open(&s.home, "server.json").map_err(|e| e.to_string())?;
    if known.api_key.is_empty() {
        return Err(format!("no server has run with {} yet", s.home.display()));
    }
    let one = |what: &str| {
        args.get(1)
            .cloned()
            .ok_or(format!("say which: breeze-core {what}"))
    };
    if args[0] == "api-key" {
        println!("{}", known.api_key);
        return Ok(());
    }
    let host = if s.at.ip().is_unspecified() {
        [127, 0, 0, 1].into()
    } else {
        s.at.ip()
    };
    let at = std::net::SocketAddr::new(host, s.at.port());
    // On this machine it needs no encryption; at another of its addresses it
    // does, and we know its key.
    let (url, pin) = match (host.is_loopback(), &s.cert) {
        (true, _) => (format!("http://{at}"), None),
        (false, None) => {
            let (_, key) =
                tls::config(&known.tls_cert, &known.tls_key).map_err(|e| e.to_string())?;
            (format!("https://{at}"), Some(key))
        }
        (false, Some(_)) => (format!("https://{at}"), None),
    };
    let server = Admin::new(&url, &known.api_key, pin).map_err(|e| e.to_string())?;
    let said = |e: breeze_client::Error| e.to_string();
    match &args[0][..] {
        "approve" => {
            let label = server.approve(&one("approve CODE")?).await.map_err(said)?;
            println!("{label} may log in now.");
        }
        "devices" => {
            for d in server.devices().await.map_err(said)? {
                let seen = d
                    .last_used
                    .map_or("never".into(), |t| clock::text(t as i64).replace('T', " "));
                let old = if d.auth_version < 3 {
                    format!("  (4.x login, v{})", d.auth_version)
                } else {
                    String::new()
                };
                println!(
                    "{:<16}  {:<24}  last seen {seen}{old}",
                    d.id.get(..16).unwrap_or(&d.id),
                    d.label
                );
            }
        }
        _ => {
            let begin = one("revoke ID")?;
            let all = server.devices().await.map_err(said)?;
            let mut like = all.iter().filter(|d| d.id.starts_with(&begin));
            let (Some(d), None) = (like.next(), like.next()) else {
                return Err(format!(
                    "{begin:?} is not the beginning of exactly one id; see breeze-core devices"
                ));
            };
            server.revoke(&d.id).await.map_err(said)?;
            println!("{} is out.", d.label);
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|a| &a[..]) {
        Some("serve" | "approve" | "devices" | "revoke" | "api-key") => {}
        Some("version" | "--version") => {
            println!("breeze-core {}", breeze_server::api::VERSION);
            return ExitCode::SUCCESS;
        }
        _ => {
            print!("{HELP}");
            return ExitCode::from(2);
        }
    }
    let done = settings().and_then(|s| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let go = async move {
            match args[0] == "serve" {
                true => run(s).await.map_err(|e| e.to_string()),
                false => admin(&s, &args).await,
            }
        };
        tokio::task::LocalSet::new().block_on(&runtime, go)
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("breeze-core: {e}");
            ExitCode::FAILURE
        }
    }
}
