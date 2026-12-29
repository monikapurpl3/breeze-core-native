use std::env::var;
use std::path::PathBuf;
use std::process::ExitCode;

use breeze_server::door::Legacy;
use breeze_server::log;
use breeze_server::start::{Settings, run};

const HELP: &str = "\
breeze-core: control Midea air conditioners at home

  breeze-core serve    run the server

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

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("serve") => {}
        Some("version" | "--version") => {
            println!("breeze-core {}", breeze_server::api::VERSION);
            return ExitCode::SUCCESS;
        }
        _ => {
            print!("{HELP}");
            return ExitCode::from(2);
        }
    }
    let run = settings().and_then(|s| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        tokio::task::LocalSet::new()
            .block_on(&runtime, run(s))
            .map_err(|e| e.to_string())
    });
    match run {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("breeze-core: {e}");
            ExitCode::FAILURE
        }
    }
}
