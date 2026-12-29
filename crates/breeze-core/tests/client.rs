//! The real client against the real server. What a unit does is in
//! `server.rs`; here the household has one without a key, which is enough to
//! ask about.

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use breeze_api::{Control, Curve, Kind, Mode, Program, Wish};
use breeze_client::{Admin, Client, Error, Event, Old, Profile, pair, upgrade};
use breeze_core::api::App;
use breeze_core::door::Legacy;
use breeze_core::start::{Settings, prepare};
use breeze_core::testing::Folder;
use breeze_login::keys::Identity;
use serde_json::json;

const KEY: &str = "the-household-key";

struct Home {
    dir: Folder,
    url: String,
    app: Rc<App>,
}

async fn start(dir: &Path, port: u16) -> (u16, Rc<App>) {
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
    let (listener, tls, app) = prepare(&s).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let running = app.clone();
    tokio::task::spawn_local(async move { breeze_core::serve::run(listener, tls, running).await });
    (port, app)
}

async fn home() -> Home {
    use sha2::Digest as _;
    let dir = Folder::new();
    std::fs::create_dir(dir.join("v4")).unwrap();
    let old = ed25519_dalek::SigningKey::from_bytes(&[5; 32]).verifying_key();
    let old = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, old.as_bytes());
    let token = breeze_login::hex(&sha2::Sha256::digest("secret"));
    let write = |name: &str, v: serde_json::Value| {
        std::fs::write(dir.join("v4").join(name), v.to_string()).unwrap()
    };
    write(
        "config.json",
        json!({"api_key": KEY, "units": [{"name": "Attic", "ip": "127.0.0.2", "port": 6444, "id": 7, "token": null, "key": null}]}),
    );
    write(
        "devices.json",
        json!({"devices": [
        {"token_id": "a", "label": "Old", "token_hash": token, "created_at": 1.0},
        {"token_id": "b", "label": "Newer", "auth_version": 2, "public_key": old, "created_at": 2.0}]}),
    );
    let (port, app) = start(&dir, 0).await;
    Home {
        dir,
        url: format!("https://127.0.0.1:{port}"),
        app,
    }
}

fn local<F: Future<Output = ()>>(f: F) {
    let r = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&r, async {
        tokio::time::timeout(Duration::from_secs(20), f)
            .await
            .expect("in time")
    });
}

async fn paired(h: &Home, me: &Identity) -> Profile {
    let p = pair(&h.url, KEY, "Phone", me).await.unwrap();
    assert!(!p.approved().await.unwrap());
    let code = p.code.clone();
    h.app.door.borrow_mut().approve(&code, 1 << 33).unwrap();
    // Approved long after it began: no longer.
    assert!(!p.approved().await.unwrap_or(false));
    let now = breeze_core::clock::unix() as u64;
    h.app
        .door
        .borrow_mut()
        .approve(&code, now)
        .unwrap()
        .unwrap();
    assert!(p.approved().await.unwrap());
    p.finish().await.unwrap()
}

fn again(me: &Identity) -> Identity {
    Identity::from_seed(me.seed())
}

#[test]
fn pair_ask_and_listen() {
    local(async {
        let h = home().await;
        let me = Identity::new();
        let p = paired(&h, &me).await;
        assert_eq!(p.pins.len(), 1, "its own certificate, vouched for");
        let c = Client::new(&p, again(&me)).unwrap();
        let units = c.units().await.unwrap();
        assert_eq!(
            (
                &units[0].name[..],
                units[0].online,
                units[0].state.is_none()
            ),
            ("Attic", false, true)
        );
        let mut live = c.listen().await.unwrap();
        let Event::Household(first) = live.next().await.unwrap() else {
            panic!("everything, first of all")
        };
        assert_eq!((&first.units, first.programs.len()), (&units, 0));

        let curve = Program {
            name: "Day".into(),
            enabled: true,
            unit_ids: vec!["7".into()],
            kind: Kind::Curve,
            favourite: None,
            schedule: vec![],
            curve: Some(Curve {
                operational_mode: Mode::Cool,
                fan_speed: 102,
                points: vec![],
            }),
            id: String::new(),
        };
        let saved = c.save(&curve).await.unwrap();
        assert!(
            matches!(live.next().await.unwrap(), Event::Household(h) if h.programs == [saved.clone()])
        );
        assert_eq!(
            c.save(&Program {
                name: "Night".into(),
                ..saved.clone()
            })
            .await
            .unwrap()
            .id,
            saved.id
        );
        assert_eq!(c.programs().await.unwrap()[0].name, "Night");
        let e = c.apply(&saved.id).await.unwrap_err();
        assert_eq!(
            e.to_string(),
            "Attic: unit has no V3 token and key configured"
        );
        c.delete_program(&saved.id).await.unwrap();
        let t = c
            .set_timer(&Wish {
                unit_ids: vec!["7".into()],
                minutes: Some(5),
                ..Wish::default()
            })
            .await
            .unwrap();
        assert_eq!(t.settings, Control::power(false));
        c.cancel_timer(&t.id).await.unwrap();
        assert_eq!(c.timers().await.unwrap(), []);
        // Many at once, over one connection and one login.
        let all = (0..50).map(|_| c.programs());
        let mut left: Vec<_> = all.map(Box::pin).collect();
        for l in &mut left {
            l.await.unwrap();
        }
    });
}

#[test]
fn the_admin_lets_in_and_puts_out() {
    local(async {
        let h = home().await;
        let me = Identity::new();
        let p = pair(&h.url, KEY, "Tablet", &me).await.unwrap();
        // On the server itself, without encryption.
        let admin = Admin::new(&h.url.replace("https", "http"), KEY, None).unwrap();
        assert!(admin.approve("WRONGWRO").await.is_err());
        // As people type them.
        assert_eq!(
            admin
                .approve(&format!(" {} ", p.code.to_lowercase()))
                .await
                .unwrap(),
            "Tablet"
        );
        let c = Client::new(&p.finish().await.unwrap(), again(&me)).unwrap();
        c.units().await.unwrap();
        let all = admin.devices().await.unwrap();
        assert_eq!(
            all.iter()
                .map(|d| (&d.label[..], d.auth_version))
                .collect::<Vec<_>>(),
            [("Tablet", 3), ("Old", 1), ("Newer", 2)]
        );
        assert!(all[0].last_used.is_some());
        admin.revoke(&all[0].id).await.unwrap();
        assert!(c.units().await.unwrap_err().is_stranger());
    });
}

#[test]
fn a_restarted_server_is_logged_in_to_again_without_a_word() {
    local(async {
        let h = home().await;
        let me = Identity::new();
        let p = paired(&h, &me).await;
        let c = Client::new(&p, again(&me)).unwrap();
        c.units().await.unwrap();
        // Another server on the same files: it knows the phone and the
        // certificate, and nothing of the session.
        let (port, _) = start(&h.dir, 0).await;
        let moved = Profile {
            urls: vec![format!("https://127.0.0.1:{port}")],
            ..p
        };
        let c2 = Client::new(&moved, again(&me)).unwrap();
        c2.units().await.unwrap();
        h.app
            .door
            .borrow_mut()
            .revoke(&breeze_login::hex(&me.public().id()))
            .unwrap();
        assert!(c.units().await.unwrap_err().is_stranger());
        c2.units().await.unwrap();
    });
}

#[test]
fn whichever_address_answers_is_good() {
    local(async {
        let (h, other) = (home().await, home().await);
        let me = Identity::new();
        let p = paired(&h, &me).await;
        // The first says nothing at all, the second is somebody else's.
        let deaf = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let deaf = format!("https://{}", deaf.local_addr().unwrap());
        let urls = vec![deaf, other.url.clone(), h.url.clone()];
        let c = Client::new(&Profile { urls, ..p.clone() }, again(&me)).unwrap();
        let began = std::time::Instant::now();
        let mut live = c.listen().await.unwrap();
        assert!(matches!(live.next().await.unwrap(), Event::Household(_)));
        assert!(
            began.elapsed() < Duration::from_millis(900),
            "{:?}",
            began.elapsed()
        );
        // And the next time it goes there at once.
        c.refresh();
        let began = std::time::Instant::now();
        c.units().await.unwrap();
        assert!(
            began.elapsed() < Duration::from_millis(140),
            "{:?}",
            began.elapsed()
        );
        let nowhere = vec!["https://127.0.0.1:9".into(), other.url.clone()];
        let c = Client::new(&Profile { urls: nowhere, ..p }, again(&me)).unwrap();
        assert!(matches!(c.units().await, Err(Error::Unreachable(_))));
    });
}

#[test]
fn somebody_else_is_not_believed() {
    local(async {
        let (h, other) = (home().await, home().await);
        let me = Identity::new();
        let p = paired(&h, &me).await;
        // Another server with another certificate: not even spoken to.
        let wrong = Profile {
            urls: vec![other.url.clone()],
            ..p.clone()
        };
        let e = Client::new(&wrong, again(&me))
            .unwrap()
            .units()
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Untrusted(_)), "{e:?}");
        // One with a certificate that is trusted, but another identity.
        let q = paired(&other, &me).await;
        let wrong = Profile {
            server: p.server.clone(),
            ..q
        };
        let e = Client::new(&wrong, again(&me))
            .unwrap()
            .units()
            .await
            .unwrap_err();
        assert!(matches!(e, Error::Untrusted(_)), "{e:?}");
        // The wrong key of the household.
        let e = pair(&h.url, "guess", "Phone", &me).await.err().unwrap();
        assert!(matches!(e, Error::Refused { status: 401, .. }));
        // Nobody there.
        let e = pair("https://127.0.0.1:9", KEY, "Phone", &me)
            .await
            .err()
            .unwrap();
        assert!(matches!(e, Error::Unreachable(_)));
        assert!(pair("127.0.0.1", KEY, "Phone", &me).await.is_err());
    });
}

#[test]
fn old_logins_move_over() {
    local(async {
        let h = home().await;
        for old in [
            Old::Token("secret".into()),
            Old::Key {
                id: "b".into(),
                seed: [5; 32],
            },
        ] {
            let c = Client::old(std::slice::from_ref(&h.url), KEY, old.clone());
            // Its certificate is nobody's an old app would know.
            assert!(matches!(c.unwrap().units().await, Err(Error::Untrusted(_))));
            let me = Identity::new();
            let p = upgrade(&h.url, KEY, &old, &me).await.unwrap();
            Client::new(&p, again(&me)).unwrap().units().await.unwrap();
            let e = upgrade(&h.url, KEY, &old, &Identity::new())
                .await
                .unwrap_err();
            assert!(
                matches!(e, Error::Refused { status: 401, .. }),
                "once: {e:?}"
            );
        }
    });
}
