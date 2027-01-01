//! The program as people run it: a server in one process, commands in others.

mod pretend;

use std::io::Write as _;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use breeze_core::testing::Folder;
use serde_json::{Value, json};
use tokio::net::TcpListener;

const EXE: &str = env!("CARGO_BIN_EXE_breeze-core");

struct House {
    dir: Folder,
    port: u16,
    told: Arc<Mutex<Vec<u8>>>,
    server: Option<Child>,
}

impl House {
    /// 4.x's folder with one unit in it, and nothing of v5 yet.
    async fn new() -> House {
        let dir = Folder::new();
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let unit = l.local_addr().unwrap().port();
        let told = Arc::new(Mutex::new(pretend::first()));
        tokio::spawn(pretend::unit(l, told.clone()));
        std::fs::create_dir(dir.join("v4")).unwrap();
        let config = json!({"api_key": "the-household-key", "units": [
            {"name": "Bedroom", "ip": "127.0.0.1", "port": unit, "id": 123456789012345u64,
             "token": breeze_login::hex(&[9; 64]), "key": breeze_login::hex(&pretend::KEY)},
            {"name": "Attic", "ip": "127.0.0.2", "port": 1, "id": 7, "token": null, "key": null}]});
        std::fs::write(dir.join("v4/config.json"), config.to_string()).unwrap();
        // One that nobody has: it is free again as soon as it is known.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = port.local_addr().unwrap().port();
        House {
            dir,
            port,
            told,
            server: None,
        }
    }

    fn command(&self, line: &str) -> Command {
        let mut c = Command::new(EXE);
        c.args(line.split(' ').map(|w| w.replace('_', " ")))
            .env("BREEZE_HOME", self.dir.join("v5"))
            .env("BREEZE_FROM", self.dir.join("v4"))
            .env("BREEZE_CLI_PROFILE", self.dir.join("login.json"))
            .env_remove("BREEZE_PORT")
            .env_remove("AC_CONFIG")
            .env_remove("AC_CONFIG_DIR")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }

    async fn start(&mut self) {
        let c = self
            .command("serve")
            .env("BREEZE_PORT", self.port.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        self.server = Some(c.unwrap());
        for _ in 0..200 {
            if std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("it does not start");
    }

    fn stop(&mut self) {
        if let Some(mut c) = self.server.take() {
            c.kill().unwrap();
            c.wait().unwrap();
        }
    }

    /// Whether it went well, and all it said.
    async fn run(&self, line: &str) -> (bool, String) {
        self.with(line, "").await
    }

    async fn with(&self, line: &str, typed: &str) -> (bool, String) {
        let mut c = self.command(line);
        c.stdin(Stdio::piped());
        let typed = typed.to_string();
        // The pretend unit lives on this thread: it must not be held up.
        let done = tokio::task::spawn_blocking(move || {
            let mut c = c.spawn().unwrap();
            let _ = c.stdin.take().unwrap().write_all(typed.as_bytes());
            c.wait_with_output().unwrap()
        });
        let out = done.await.unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(text).unwrap())
    }

    async fn good(&self, line: &str) -> String {
        let (good, text) = self.run(line).await;
        assert!(good, "{line}: {text}");
        text
    }

    /// Until it says that: a unit takes a moment to be reached.
    async fn until(&self, line: &str, what: &str) -> String {
        let mut last = String::new();
        for _ in 0..40 {
            last = self.good(line).await;
            if last.contains(what) {
                return last;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{line} never says {what:?}: {last}");
    }
}

impl Drop for House {
    fn drop(&mut self) {
        self.stop();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_house_from_the_command_line() {
    let mut h = House::new().await;
    let (good, text) = h.run("units").await;
    assert!(!good && text.contains("no server has run"), "{text}");
    h.start().await;

    // It lets itself in, and knows the port without being told.
    let all = h.until("units", "on, cool, 24.0°").await;
    assert!(all.contains("Attic    not there: "), "{all}");
    assert_eq!(h.good("api-key").await.trim(), "the-household-key");
    let text = h.good("control bed heat 21.5 vertical low eco 20m").await;
    assert!(
        text.contains("Bedroom: on, heat, 21.5°, fan low, flaps vertical"),
        "{text}"
    );
    assert!(
        text.contains("didn't accept eco") && text.contains("Bedroom: off at "),
        "{text}"
    );
    assert_eq!(h.told.lock().unwrap()[2], 4 << 5 | 0x10 | 5);
    // As 4.x's documentation writes it, with a flag nobody needs any more.
    let text = h
        .good("devices --config /etc/breeze-core/config.json")
        .await;
    assert!(text.contains("command line on "), "{text}");
    let (good, text) = h.run("approve NOPE-NOPE").await;
    assert!(!good && text.contains("no device is waiting"), "{text}");
    let (good, text) = h.run("control cellar off").await;
    assert!(!good && text.contains("Bedroom, Attic"), "{text}");

    // One unit is not there: that is worth a word, and an exit code.
    let (good, text) = h
        .run(&format!("diag --nerd {}", h.dir.join("all.json").display()))
        .await;
    assert!(!good && text.contains("BAD Online"), "{text}");
    let all: Value =
        serde_json::from_slice(&std::fs::read(h.dir.join("all.json")).unwrap()).unwrap();
    assert!(all["checks"].as_array().unwrap().len() > 20 && all["system"]["os"].is_object());
    assert!(!all.to_string().contains("the-household-key"));

    // Put out, it lets itself in again.
    let id = h.good("devices").await;
    h.good(&format!("revoke {}", id.split(' ').next().unwrap()))
        .await;
    h.good("units").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_household_is_found_where_4x_was_told_it_is() {
    let h = House::new().await;
    for (name, value) in [
        ("AC_CONFIG", h.dir.join("v4").join("config.json")),
        ("AC_CONFIG_DIR", h.dir.join("v4")),
    ] {
        let mut c = h.command("serve");
        let home = h.dir.join(name);
        let mut c = c
            .env_remove("BREEZE_FROM")
            .env(name, value)
            .env("BREEZE_HOME", &home)
            .env("BREEZE_PORT", "0")
            .spawn()
            .unwrap();
        // The last thing it writes before it listens.
        let there = async {
            while !std::fs::read_to_string(home.join("server.json"))
                .is_ok_and(|t| t.contains("the-household-key"))
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let found = tokio::time::timeout(Duration::from_secs(10), there).await;
        c.kill().unwrap();
        c.wait().unwrap();
        found.unwrap_or_else(|_| panic!("not by {name}"));
        assert!(
            std::fs::read_to_string(home.join("units.json"))
                .unwrap()
                .contains("Bedroom")
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn there_and_back_again() {
    let mut h = House::new().await;
    h.start().await;
    h.until("units", "on, cool").await;
    let file = h.dir.join("all.breeze-backup").display().to_string();
    let (good, text) = h
        .with(&format!("backup {file} --passphrase-stdin"), "too short\n")
        .await;
    assert!(!good && text.contains("at least 10"), "{text}");
    let pass = "correct horse battery\n";
    let (good, text) = h
        .with(&format!("backup {file} --passphrase-stdin"), pass)
        .await;
    assert!(good && text.contains("2 units"), "{text}");
    let restore = format!("restore {file} --passphrase-stdin --yes");
    let (good, text) = h.with(&restore, pass).await;
    assert!(!good && text.contains("Stop it first"), "{text}");

    h.stop();
    let home = h.dir.join("v5");
    let was = std::fs::read(home.join("server.json")).unwrap();
    std::fs::remove_dir_all(&home).unwrap();
    let (good, text) = h.with(&restore, "not the one it was\n").await;
    assert!(!good && !home.exists(), "{text}");
    let (good, text) = h.with(&restore, pass).await;
    assert!(good, "{text}");
    assert_eq!(std::fs::read(home.join("server.json")).unwrap(), was);
    // The same server: whoever was in is in.
    h.start().await;
    h.until("units", "on, cool").await;
}
