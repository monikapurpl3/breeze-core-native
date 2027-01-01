//! The app against the real server, with a pretend unit behind it: what
//! somebody does, and what they see.

#[path = "../../breeze-core/tests/pretend/mod.rs"]
mod pretend;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use breeze_api::{Control, Mode, Swing};
use breeze_app::{Action, App, Choice, Level, Likes, Screen, Secrets, Shell, Stage, Theme};
use breeze_client::Admin;
use breeze_core::door::Legacy;
use breeze_core::start::{Settings, prepare};
use breeze_core::testing::Folder;
use serde_json::json;

const KEY: &str = "the-household-key";
const BEDROOM: &str = "123456789012345";

// ---- a server, in a thread of its own ----------------------------------------------

struct Server {
    port: u16,
    told: Arc<Mutex<Vec<u8>>>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    /// 4.x's folder with a unit and two old logins, and v5 taking over.
    fn new(dir: &Path) -> Server {
        use sha2::Digest as _;
        let four = dir.join("v4");
        std::fs::create_dir(&four).unwrap();
        let key = ed25519_dalek::SigningKey::from_bytes(&[5; 32]).verifying_key();
        let key =
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, key.as_bytes());
        let token = breeze_login::hex(&sha2::Sha256::digest("secret"));
        let write = |name: &str, v: serde_json::Value| {
            std::fs::write(four.join(name), v.to_string()).unwrap()
        };
        write(
            "config.json",
            json!({"api_key": KEY, "units": [
            {"name": "Bedroom", "ip": "127.0.0.1", "port": 1, "id": 123456789012345u64, "token": breeze_login::hex(&[9; 64]), "key": breeze_login::hex(&pretend::KEY)},
            {"name": "Attic", "ip": "127.0.0.2", "port": 6444, "id": 7, "token": null, "key": null}]}),
        );
        write(
            "devices.json",
            json!({"devices": [
            {"token_id": "a", "label": "Old", "token_hash": token, "created_at": 1.0},
            {"token_id": "b", "label": "Newer", "auth_version": 2, "public_key": key, "created_at": 2.0}]}),
        );
        Server::at(dir, 0)
    }

    fn at(dir: &Path, port: u16) -> Server {
        let told = Arc::new(Mutex::new(pretend::first()));
        let (up, ready) = channel();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let (dir, t) = (dir.to_path_buf(), told.clone());
        let thread = std::thread::spawn(move || {
            let r = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            tokio::task::LocalSet::new().block_on(&r, async move {
                let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let unit = l.local_addr().unwrap().port();
                tokio::spawn(pretend::unit(l, t));
                // Wherever the pretend unit is this time.
                for name in ["v4/config.json", "v5/units.json"] {
                    if let Ok(s) = std::fs::read_to_string(dir.join(name)) {
                        let mut v: serde_json::Value = serde_json::from_str(&s).unwrap();
                        let first = if name.starts_with("v4") {
                            &mut v["units"][0]
                        } else {
                            &mut v[0]
                        };
                        first["port"] = json!(unit);
                        std::fs::write(dir.join(name), v.to_string()).unwrap();
                    }
                }
                let s = Settings {
                    at: ([127, 0, 0, 1], port).into(),
                    home: dir.join("v5"),
                    from: dir.join("v4"),
                    legacy: Legacy::Upgrade,
                    names: String::new(),
                    proxies: Default::default(),
                    cert: None,
                    state_log: None,
                    log_every: 300,
                };
                let (l, tls, app) = prepare(&s).await.unwrap();
                up.send(l.local_addr().unwrap().port()).unwrap();
                tokio::select! {
                    r = breeze_core::serve::run(l, tls, app) => r.unwrap(),
                    _ = stopped => {}
                }
            });
        });
        Server {
            port: ready.recv().unwrap(),
            told,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    fn url(&self) -> String {
        format!("https://127.0.0.1:{}", self.port)
    }

    fn admin<T>(&self, f: impl AsyncFnOnce(Admin) -> T) -> T {
        let r = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        r.block_on(f(Admin::new(
            &format!("http://127.0.0.1:{}", self.port),
            KEY,
            None,
        )
        .unwrap()))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.thread.take().unwrap().join().unwrap();
    }
}

// ---- a phone ----------------------------------------------------------------------------

struct Phone {
    shows: Mutex<Sender<Screen>>,
    kept: Mutex<Option<Vec<u8>>>,
}

impl Shell for Phone {
    fn show(&self, s: &Screen) {
        let _ = self.shows.lock().unwrap().send(s.clone());
    }
    fn keep(&self, b: &[u8]) {
        *self.kept.lock().unwrap() = Some(b.to_vec());
    }
}

struct Held {
    app: App,
    phone: Arc<Phone>,
    screens: Receiver<Screen>,
    now: Screen,
}

impl Held {
    fn start(dir: PathBuf) -> Held {
        let _ = std::fs::create_dir(&dir);
        let (shows, screens) = channel();
        let phone = Arc::new(Phone {
            shows: Mutex::new(shows),
            kept: Mutex::default(),
        });
        let (app, now) = App::start(dir, &["en-GB".into()], phone.clone());
        Held {
            app,
            phone,
            screens,
            now,
        }
    }

    /// Wait until it shows something.
    fn until(&mut self, what: &str, f: impl Fn(&Screen) -> bool) -> &Screen {
        let end = Instant::now() + Duration::from_secs(10);
        while !f(&self.now) {
            let left = end.saturating_duration_since(Instant::now());
            match self.screens.recv_timeout(left) {
                Ok(s) => self.now = s,
                Err(_) => panic!("never {what}: {:#?}", self.now),
            }
        }
        &self.now
    }

    fn paired(dir: PathBuf, s: &Server) -> Held {
        let mut h = Held::start(dir);
        h.app.unlocked(Secrets::Nothing);
        h.until("welcome", |s| s.stage == Stage::Welcome);
        h.app.act(Action::Pair {
            url: s.url(),
            key: KEY.into(),
            label: "Gust-1".into(),
        });
        h.until("a code", |s| s.stage == Stage::Pairing);
        let code = h.now.code.clone().unwrap().code;
        assert_eq!(s.admin(async |a| a.approve(&code).await).unwrap(), "Gust-1");
        h.until("home", |s| s.stage == Stage::Home && !s.stale);
        h
    }

    fn kept(&self) -> Vec<u8> {
        self.phone
            .kept
            .lock()
            .unwrap()
            .clone()
            .expect("something to keep")
    }

    fn control(&self, control: Control) {
        self.app.act(Action::Control {
            unit: BEDROOM.into(),
            control,
        });
    }
}

#[test]
fn from_the_first_start_to_a_warm_room() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let mut h = Held::paired(dir.join("phone"), &s);
    let u = h.until("the unit", |s| s.units[0].known).units.clone();
    assert_eq!(
        (
            &u[0].name[..],
            u[0].mode,
            u[0].target,
            u[0].indoor,
            u[0].fan
        ),
        ("Bedroom", Mode::Cool, 24.0, Some(21.0), 60)
    );
    assert_eq!(
        (&u[1].name[..], u[1].online, u[1].known),
        ("Attic", false, false)
    );

    // Shown at once, and done soon after. Eco is refused, and that is said.
    h.control(Control {
        target_temperature: Some(21.5),
        operational_mode: Some(Mode::Heat),
        eco: Some(true),
        ..Control::default()
    });
    h.until("the wish", |s| {
        s.units[0].target == 21.5 && s.units[0].busy && s.units[0].eco
    });
    h.until("done", |s| !s.units[0].busy);
    assert_eq!(
        (h.now.units[0].mode, h.now.units[0].eco),
        (Mode::Heat, false)
    );
    let n = h.now.note.clone().unwrap();
    assert!(
        n.bad && n.text.contains("eco") && n.text.contains("not Breeze Core"),
        "{}",
        n.text
    );
    assert_eq!(s.told.lock().unwrap()[2], 4 << 5 | 0x10 | 5);
    // It is said until the next thing is done, and does not stand in its way.
    h.control(Control {
        swing_mode: Some(Swing::of(true, false)),
        ..Control::default()
    });
    h.until("no more words", |s| s.note.is_none());
    h.until("the flap", |s| s.units[0].vertical && !s.units[0].busy);
    // Somebody else, with the remote.
    s.told.lock().unwrap()[1] = 0;
    h.until("switched off", |s| !s.units[0].power);
}

#[test]
fn the_next_start_shows_it_before_anything_is_unlocked() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let mut h = Held::paired(dir.join("phone"), &s);
    h.until("the unit", |s| s.units[0].known);
    h.app.act(Action::Seen { unit: "7".into() });
    h.app.act(Action::Likes {
        likes: Likes {
            theme: Theme::Dark,
            beep: true,
            ..Likes::default()
        },
    });
    h.until("dark", |s| s.likes.theme == Theme::Dark);
    let kept = h.kept();
    drop(h);
    let began = Instant::now();
    let mut h = Held::start(dir.join("phone"));
    let took = began.elapsed();
    assert_eq!(
        (
            h.now.stage,
            h.now.stale,
            &h.now.units[0].name[..],
            h.now.units[0].target
        ),
        (Stage::Home, true, "Bedroom", 24.0)
    );
    assert_eq!(
        (h.now.seen.as_deref(), h.now.likes.theme),
        (Some("7"), Theme::Dark)
    );
    assert!(took < Duration::from_millis(150), "{took:?}");
    // A tap before there is a connection is not lost.
    h.control(Control::power(false));
    h.until("off", |s| !s.units[0].power);
    h.app.unlocked(Secrets::Kept(kept));
    h.until("done", |s| !s.stale && !s.units[0].busy);
    assert_eq!(s.told.lock().unwrap()[1] & 1, 0);
}

#[test]
fn away_and_back_in_the_middle_of_a_change() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let mut h = Held::paired(dir.join("phone"), &s);
    h.until("the unit", |s| s.units[0].known);
    h.control(Control {
        target_temperature: Some(19.0),
        ..Control::default()
    });
    h.app.act(Action::Look { on: false });
    h.until("done all the same", |s| {
        s.stale && !s.units[0].busy && s.units[0].target == 19.0
    });
    h.app.act(Action::Look { on: true });
    h.until("back", |s| !s.stale);
}

#[test]
fn a_server_that_goes_and_comes_back() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let port = s.port;
    let mut h = Held::paired(dir.join("phone"), &s);
    drop(s);
    h.until("lost", |s| s.lost.is_some());
    assert!(
        h.now.stale && h.now.units.len() == 2,
        "what there was is still there"
    );
    let _s = Server::at(&dir, port);
    h.app.act(Action::Again);
    h.until("back", |s| !s.stale && s.lost.is_none());
}

#[test]
fn timers_names_and_being_thrown_out() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let mut h = Held::paired(dir.join("phone"), &s);
    h.app.act(Action::Timer {
        unit: BEDROOM.into(),
        choice: Choice::Off(45),
    });
    let t = h.until("a timer", |s| {
        s.units[0].off_timer.is_some() && s.note.is_some()
    });
    assert_eq!(t.units[0].off_timer.as_ref().unwrap().short, "45m");
    assert!(
        t.note
            .as_ref()
            .unwrap()
            .text
            .starts_with("Switching off at ")
    );
    let id = t.units[0].off_timer.clone().unwrap().id;
    h.app.act(Action::Timer {
        unit: BEDROOM.into(),
        choice: Choice::On {
            days: 1,
            at: "07:30".into(),
        },
    });
    let t = h.until("the other", |s| s.units[0].on_timer.is_some());
    assert_eq!(
        (
            &t.units[0].on_timer.as_ref().unwrap().short[..],
            &t.units[0].on_timer.as_ref().unwrap().at[..]
        ),
        ("07:30", "tomorrow at 07:30")
    );
    h.app.act(Action::CancelTimer { id });
    h.until("cancelled", |s| {
        s.units[0].off_timer.is_none() && s.units[0].on_timer.is_some()
    });
    h.app.act(Action::Rename {
        unit: BEDROOM.into(),
        name: "Blue room".into(),
    });
    h.until("the new name", |s| s.units[0].name == "Blue room");
    h.app.act(Action::Remove { unit: "7".into() });
    h.until("one less", |s| s.units.len() == 1);
    // In another language from the next word on.
    h.app.act(Action::Language {
        wanted: vec!["hr-HR".into()],
    });
    h.app.act(Action::Timer {
        unit: BEDROOM.into(),
        choice: Choice::Off(0),
    });
    h.until("no", |s| s.note.as_ref().is_some_and(|n| n.bad));

    s.admin(async |a| {
        let all = a.devices().await.unwrap();
        let me = all.iter().find(|d| d.label == "Gust-1").unwrap();
        a.revoke(&me.id).await.unwrap();
    });
    h.until("out", |s| {
        s.stage == Stage::Welcome && s.welcome.error.is_some()
    });
    assert_eq!(
        (
            h.now.welcome.url.clone(),
            &h.now.welcome.label[..],
            h.now.servers.len()
        ),
        (s.url(), "Gust-1", 0)
    );
    assert!(h.now.units.is_empty());
}

#[test]
fn a_login_from_2x_becomes_a_new_one() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    for (phone, extra) in [
        ("v1", ("token", "secret")),
        (
            "v2",
            ("seed", "BQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQU"),
        ),
    ] {
        let mut m: HashMap<String, String> = HashMap::from([
            ("profile_index".into(), r#"["x"]"#.into()),
            ("active_profile".into(), "x".into()),
            // As it was typed when it was a 4.x one.
            ("p_x_url".into(), format!("http://127.0.0.1:{}", s.port)),
            ("p_x_api_key".into(), KEY.into()),
            ("p_x_name".into(), "Home".into()),
            ("p_x_label".into(), "Newer".into()),
        ]);
        m.insert(format!("p_x_{}", extra.0), extra.1.into());
        m.insert("p_x_key_id".into(), "b".into());
        let mut h = Held::start(dir.join(phone));
        assert_eq!(h.now.stage, Stage::Starting);
        h.app.unlocked(Secrets::From2x(m));
        h.until("home", |s| s.stage == Stage::Home && !s.stale);
        assert_eq!((h.now.servers[0].login, &h.now.server[..]), (3, "Home"));
        // And the next start needs nothing of the old.
        let kept = h.kept();
        drop(h);
        let mut h = Held::start(dir.join(phone));
        h.app.unlocked(Secrets::Kept(kept));
        h.until("home again", |s| !s.stale);
    }
}

/// Enough of a 4.x server to be at home with: it knows its paths, and nothing
/// of v3. Dropping the sender ends it, and every connection to it.
fn four(l: std::net::TcpListener) -> (Sender<()>, std::thread::JoinHandle<()>) {
    use std::io::{Read as _, Write as _};
    let (stop, stopped) = channel::<()>();
    l.set_nonblocking(true).unwrap();
    let t = std::thread::spawn(move || {
        let mut open = Vec::new();
        while stopped.try_recv() != Err(std::sync::mpsc::TryRecvError::Disconnected) {
            let Ok((mut c, _)) = l.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            c.set_nonblocking(false).unwrap();
            let mut b = [0; 4096];
            let n = c.read(&mut b).unwrap_or(0);
            if b[0] == 0x16 {
                // An encrypted greeting: it waits for the rest of the line.
                open.push(c);
                continue;
            }
            let asked = String::from_utf8_lossy(&b[..n]).to_string();
            // What is only to find out who it is goes without the key.
            assert!(!asked.contains("/api/v3/") || !asked.contains(KEY));
            let unit = json!({"id": BEDROOM, "name": "Bedroom", "ip": "127.0.0.1"});
            let (status, body) = match asked.split(' ').nth(1).unwrap_or_default() {
                "/api/units" | "/api/programs" => (200, json!([])),
                "/api/auth/enroll/start" => (
                    200,
                    json!({"session_id": "s", "user_code": "ABCD-EFGH", "expires_in": 60}),
                ),
                "/api/units/state" => (200, json!({"states": [], "errors": [unit]})),
                p if p.starts_with("/api/timers") => (200, json!([])),
                "/api/units/stream" => {
                    let _ = c.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n: hello\n\n",
                    );
                    open.push(c);
                    continue;
                }
                _ => (404, json!({"detail": "Not Found"})),
            };
            let body = body.to_string();
            let _ = write!(
                c,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (stop, t)
}

#[test]
fn a_server_that_becomes_v5_while_the_app_is_open() {
    let dir = Folder::new();
    // Its folder, as it will find it.
    drop(Server::new(&dir));
    std::fs::remove_dir_all(dir.join("v5")).unwrap();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (stop, thread) = four(l);
    let mut h = Held::start(dir.join("phone"));
    let t = Instant::now();
    h.app.unlocked(Secrets::From2x(HashMap::from([
        ("profile_index".into(), r#"["x"]"#.into()),
        ("p_x_url".into(), format!("http://127.0.0.1:{port}")),
        ("p_x_api_key".into(), KEY.into()),
        ("p_x_token".into(), "secret".into()),
    ])));
    h.until("the old one", |s| !s.stale && s.units.len() == 1);
    let took = t.elapsed();
    assert!(took < Duration::from_millis(1_500), "{took:?}");
    assert_eq!(h.now.servers[0].login, 1);
    drop(stop);
    thread.join().unwrap();
    let _s = Server::at(&dir, port);
    h.until("the new one", |s| {
        // Nobody is told to do anything about it.
        assert!(s.lost.is_none(), "{:?}", s.lost);
        s.servers[0].login == 3 && !s.stale && s.units.len() == 2
    });
}

#[test]
fn what_goes_wrong_while_pairing_is_said() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let mut h = Held::start(dir.join("phone"));
    h.app.unlocked(Secrets::Nothing);
    h.until("welcome", |s| {
        s.stage == Stage::Welcome && s.welcome.label.contains('-')
    });
    h.app.act(Action::Pair {
        url: format!("127.0.0.1:{}", s.port),
        key: "guess".into(),
        label: String::new(),
    });
    h.until("the wrong key", |s| {
        s.welcome.error.as_deref() == Some("That access key was rejected.")
    });
    h.app.act(Action::Pair {
        url: "127.0.0.1:9".into(),
        key: KEY.into(),
        label: String::new(),
    });
    h.until("nobody", |s| {
        s.welcome
            .error
            .as_deref()
            .is_some_and(|e| e.starts_with("Could not connect"))
    });
    // Without its beginning or with 4.x's, and then thought better of.
    for before in ["", "http://"] {
        h.app.act(Action::Pair {
            url: format!("{before}127.0.0.1:{}", s.port),
            key: KEY.into(),
            label: String::new(),
        });
        h.until("a code", |s| {
            s.code.as_ref().is_some_and(|c| c.code.len() == 9 && !c.old)
        });
        h.app.act(Action::Leave);
        h.until("welcome again", |s| {
            s.stage == Stage::Welcome && s.code.is_none()
        });
    }
}

#[test]
fn a_program_from_the_form_to_the_room() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let mut h = Held::paired(dir.join("phone"), &s);
    h.until("the unit", |s| s.units[0].known);
    // As the form sends it.
    let warm: Action = serde_json::from_value(json!({"do": "save_program", "program": {
        "name": "Warm", "kind": "favourite", "unit_ids": [BEDROOM],
        "favourite": {"power_state": true, "operational_mode": "HEAT", "target_temperature": 23.5}}}))
    .unwrap();
    h.app.act(warm);
    h.until("saved", |s| s.saved == 1);
    let p = h.until("listed", |s| s.programs.len() == 1).programs[0].clone();
    assert_eq!(
        (&p.what[..], &p.units[..], p.program.enabled),
        ("heat, 23.5°", "Bedroom", true)
    );
    h.app.act(Action::ApplyProgram {
        id: p.program.id.clone(),
    });
    h.until("warm", |s| {
        s.units[0].target == 23.5 && s.units[0].mode == Mode::Heat
    });
    h.until("said", |s| {
        s.note.as_ref().is_some_and(|n| n.text.contains("Warm"))
    });

    // One that is no good is said to be, and not taken.
    let mut bad = p.program.clone();
    bad.favourite.as_mut().unwrap().target_temperature = Some(99.0);
    h.app.act(Action::SaveProgram { program: bad });
    let n = h.now.note.as_ref().unwrap().n;
    h.until("refused", |s| {
        s.note.as_ref().is_some_and(|m| m.n > n && m.bad)
    });
    assert_eq!(h.now.saved, 1);

    // In a language of its own, whatever the phone speaks.
    h.app.act(Action::Likes {
        likes: Likes {
            language: Some("hr".into()),
            fahrenheit: true,
            ..Likes::default()
        },
    });
    h.until("Croatian", |s| s.programs[0].what == "grijanje, 74,3°");

    h.app.act(Action::RunProgram {
        id: p.program.id.clone(),
        on: false,
    });
    h.until("off", |s| !s.programs[0].program.enabled);
    h.app.act(Action::DeleteProgram { id: p.program.id });
    h.until("gone", |s| s.programs.is_empty());
}

#[test]
fn pairing_once_more_keeps_the_old_login_until_there_is_a_new_one() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let mut h = Held::paired(dir.join("phone"), &s);
    let before = h.kept();
    h.app.act(Action::RePair);
    h.until("a code", |s| s.stage == Stage::Pairing);
    h.app.act(Action::Leave);
    h.until("home again", |s| s.stage == Stage::Home && !s.stale);
    assert_eq!(h.kept(), before);
    h.app.act(Action::RePair);
    h.until("a code", |s| s.stage == Stage::Pairing);
    let code = h.now.code.clone().unwrap().code;
    s.admin(async |a| a.approve(&code).await).unwrap();
    h.until("home", |s| s.stage == Stage::Home && !s.stale);
    assert_ne!(h.kept(), before);
    assert_eq!(h.now.servers.len(), 1);
}

#[test]
fn what_is_only_asked_for_when_somebody_looks() {
    let dir = Folder::new();
    let s = Server::new(&dir);
    let mut h = Held::paired(dir.join("phone"), &s);
    h.until("the unit", |s| s.units[0].known);

    h.app.act(Action::Report);
    h.until("a report", |s| {
        s.asked
            .report
            .as_ref()
            .is_some_and(|r| !r.busy && r.all.len() > 8)
    });
    let r = h.now.asked.report.clone().unwrap();
    assert!(r.all[0].lines.iter().any(|l| l.what == "Version"));
    assert!(!r.raw.contains(KEY));

    h.app.act(Action::Check);
    h.until("all is well", |s| {
        s.asked.checks.as_ref().is_some_and(|c| !c.busy)
    });
    let all = h.now.asked.checks.clone().unwrap().all;
    // The second unit is not there, and nothing else is wrong.
    let bad: Vec<_> = all
        .iter()
        .filter(|c| matches!(c.level, Level::Failed | Level::Warning))
        .collect();
    assert_eq!(
        bad.iter().map(|c| &c.what[..]).collect::<Vec<_>>(),
        ["Online", "Problems found"],
        "{all:#?}"
    );

    // Another phone wants in, and this one lets it.
    let mut other = Held::start(dir.join("other"));
    other.app.unlocked(Secrets::Nothing);
    other.app.act(Action::Pair {
        url: s.url(),
        key: KEY.into(),
        label: "Gust-2".into(),
    });
    other.until("a code", |s| s.stage == Stage::Pairing);
    h.app.act(Action::LetIn {
        code: "NOPE-NOPE".into(),
    });
    h.until("no such code", |s| s.note.as_ref().is_some_and(|n| n.bad));
    let code = other.now.code.clone().unwrap().code.to_lowercase();
    h.app.act(Action::LetIn { code });
    h.until("it is in", |s| {
        s.note.as_ref().is_some_and(|n| n.text.contains("Gust-2"))
    });
    other.until("home", |s| s.stage == Stage::Home && !s.stale);
    h.app.act(Action::Devices);
    let named = |s: &Screen, n: &str| {
        let d = s.asked.devices.as_ref()?;
        d.all.iter().find(|d| d.label == n).cloned()
    };
    h.until("listed", |s| {
        named(s, "Gust-1").is_some_and(|d| d.me && d.login == 3)
            && named(s, "Gust-2").is_some_and(|d| !d.me)
    });
    // And out again.
    let id = named(&h.now, "Gust-2").unwrap().id;
    h.app.act(Action::PutOut { id });
    h.until("not listed", |s| named(s, "Gust-2").is_none());
    other.until("out", |s| {
        s.stage == Stage::Welcome && s.welcome.error.is_some()
    });

    // At an address where nobody is, and at the one where it always was.
    let row = h.now.servers[0].clone();
    h.app.act(Action::ServerAt {
        id: row.id,
        urls: vec!["127.0.0.1:1".into(), row.url.clone(), row.url.clone()],
    });
    h.app.act(Action::Likes {
        likes: Likes {
            latency: true,
            ..Likes::default()
        },
    });
    h.until("there all the same", |s| {
        !s.stale && s.servers[0].urls == ["https://127.0.0.1:1".to_string(), row.url.clone()]
    });

    h.app.act(Action::Done);
    h.until("forgotten", |s| s.asked == Default::default());
}

#[test]
fn a_4x_server_at_home_by_its_address_alone() {
    for before in ["", "http://"] {
        let dir = Folder::new();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (stop, thread) = four(l);
        let mut h = Held::start(dir.join("phone"));
        h.app.unlocked(Secrets::Nothing);
        let t = Instant::now();
        h.app.act(Action::Pair {
            url: format!("{before}127.0.0.1:{port}"),
            key: KEY.into(),
            label: String::new(),
        });
        h.until("a code", |s| s.stage == Stage::Pairing);
        let code = h.now.code.clone().unwrap();
        assert_eq!((&code.code[..], code.old), ("ABCD-EFGH", true));
        let took = t.elapsed();
        assert!(took < Duration::from_millis(1_500), "{took:?}");
        drop(stop);
        thread.join().unwrap();
    }
}
