use std::env::var;
use std::path::PathBuf;
use std::process::ExitCode;

use breeze_core::cli::{Args, admin, backup, control, diag, own, proxy, setup};
use breeze_core::door::Legacy;
use breeze_core::log;
use breeze_core::proxies::Proxies;
use breeze_core::start::{Settings, folders, run};

const HELP: &str = "\
breeze-core: control Midea air conditioners at home, without anybody's cloud

To begin, on the machine it runs on (with sudo where files are not yours):
  serve                     run the server; the service does this
  pair                      find the units and give them names
  fetch [NAME...]           the key of a unit that has none, from the Midea account
                            it is paired with
  api-key                   what a new phone or browser asks for first
  approve CODE              let in the device that shows this code

Every day:
  units                     what they all do
  control NAME WORDS...     control kitchen cool 24; `control` alone explains it
  diag [--nerd [FILE]]      is all well? --nerd also writes everything to a file

To look after it:
  devices                   who may come in
  revoke ID                 put one out; the beginning of its id is enough
  backup [FILE]             everything, encrypted with a passphrase
  restore FILE              and back again, also from a 4.x backup
  proxy                     a name and a certificate, by nginx, Apache or Caddy
  login ADDRESS             use these commands from another machine

Settings, from the environment:
  BREEZE_HOST          the address to listen on (127.0.0.1)
  BREEZE_PORT          the port (8420)
  BREEZE_HOME          where v5 keeps its files (/var/lib/breeze-core, on Windows
                       %ProgramData%\\breeze-core\\v5)
  BREEZE_FROM          4.x's folder, read once on the first start (/etc/breeze-core, on
                       Windows %ProgramData%\\breeze-core)
  BREEZE_NAMES         more names for the certificate, separated by commas
  BREEZE_PROXY         a reverse proxy on another machine: its address or network. One
                       on this machine needs nothing
  BREEZE_CERT, BREEZE_CERT_KEY
                       your own certificate and its key, PEM, instead of the server's
  BREEZE_LEGACY        what v1 and v2 logins may do: upgrade (themselves to v3, for 30
                       days; the default), allow (everything: not recommended), refuse
  BREEZE_STATE_LOG     write every unit's state to this CSV file (on: states.csv in
                       BREEZE_HOME)
  BREEZE_STATE_LOG_INTERVAL
                       how often: 90s, 5m (the default), 1h
";

fn settings(a: &Args) -> Result<Settings, String> {
    let get = |k: &str, or: &str| {
        var(k)
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| or.to_string())
    };
    let host = a.value("host").map(String::from);
    let host = host.unwrap_or_else(|| get("BREEZE_HOST", "127.0.0.1"));
    let port = a.value("port").map(String::from);
    let port = port.unwrap_or_else(|| get("BREEZE_PORT", "8420"));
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
    let (home, from) = folders();
    let home = var("BREEZE_HOME").map_or(home, PathBuf::from);
    // 4.x was told where its files are in its own way, and may still be.
    let dir = |f: String| PathBuf::from(f).parent().map(PathBuf::from);
    let from = var("BREEZE_FROM")
        .or(var("AC_CONFIG_DIR"))
        .ok()
        .map(PathBuf::from)
        .or(var("AC_CONFIG").ok().and_then(dir))
        .unwrap_or(from);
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
        from,
        // A word it does not know must not quietly become the default.
        legacy: Legacy::parse(&legacy).ok_or(format!(
            "BREEZE_LEGACY: {legacy:?} is not upgrade, allow or refuse"
        ))?,
        names: get("BREEZE_NAMES", ""),
        proxies: Proxies::parse(&get("BREEZE_PROXY", ""))
            .map_err(|e| format!("BREEZE_PROXY: {e}"))?,
        cert,
    })
}

async fn command(s: Settings, a: &Args) -> Result<ExitCode, String> {
    match &a.words[0][..] {
        "serve" => run(s).await.map_err(|e| e.to_string())?,
        "pair" | "setup" => setup::pair(&s, a).await?,
        "fetch" => setup::fetch(&s, a).await?,
        "units" => control::units(&s).await?,
        "control" => control::control(&s, a).await?,
        "approve" => admin::approve(&s, a).await?,
        "devices" => admin::devices(&s).await?,
        "revoke" => admin::revoke(&s, a).await?,
        "api-key" => admin::api_key(&s)?,
        "login" => own::login(a).await?,
        "backup" => backup::backup(&s, a)?,
        "restore" => backup::restore(&s, a)?,
        "proxy" => {
            let given = |f: &str| a.value(f).map(String::from);
            let code = proxy::run(proxy::Options {
                dry_run: a.has("dry-run"),
                undo: a.has("undo"),
                server: given("server"),
                domain: given("domain"),
            })?;
            return Ok(ExitCode::from(code as u8));
        }
        "diag" => {
            if !diag::diag(&s, a).await? {
                return Ok(ExitCode::FAILURE);
            }
        }
        other => return Err(format!("there is no {other:?}; see breeze-core help")),
    }
    Ok(ExitCode::SUCCESS)
}

fn go() -> Result<ExitCode, String> {
    let args = Args::read(std::env::args().skip(1))?;
    match args.words.first().map(|a| &a[..]) {
        None | Some("help") if args.has("help") || !args.words.is_empty() => {
            print!("{HELP}");
            return Ok(ExitCode::SUCCESS);
        }
        None => {
            print!("{HELP}");
            return Ok(ExitCode::from(2));
        }
        Some("version") => {
            println!("breeze-core {}", breeze_core::api::VERSION);
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    let s = settings(&args)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    tokio::task::LocalSet::new().block_on(&runtime, command(s, &args))
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("breeze-core {}", breeze_core::api::VERSION);
        return ExitCode::SUCCESS;
    }
    // `breeze-core units | head -1` ends quietly, as any tool does. The server
    // must not: for it, that is one client among many gone.
    #[cfg(unix)]
    if std::env::args().nth(1).as_deref() != Some("serve") {
        // SAFETY: before there is a second thread, and nothing is handled.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    }
    // Post-quantum keys are large, and Windows gives the first thread one
    // megabyte. Eight are what Linux gives it.
    let all = std::thread::Builder::new().stack_size(8 << 20).spawn(go);
    let done = all.expect("a thread").join();
    done.unwrap_or_else(|_| Err("this is a mistake in Breeze Core".into()))
        .unwrap_or_else(|e| {
            eprintln!("breeze-core: {e}");
            ExitCode::FAILURE
        })
}
