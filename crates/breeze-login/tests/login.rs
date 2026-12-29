use breeze_login::keys::{Identity, Public, SIGNATURE_LEN};
use breeze_login::pair;
use breeze_login::session::{FINISH_LEN, Gate, HELLO_LEN, Login, REPLY_LEN, Refusal, Speaker};

const GET: (&str, &str) = ("GET", "/api/units/state");

/// A device logged in to a server.
struct Both {
    device: Identity,
    server: Identity,
    gate: Gate,
}

impl Both {
    fn new() -> Both {
        Both {
            device: Identity::new(),
            server: Identity::new(),
            gate: Gate::default(),
        }
    }
    fn login(&mut self, now: u64) -> Speaker {
        let (login, hello) = Login::new(&self.device);
        let reply = self.gate.hello(&self.server, &hello, now).unwrap();
        let (speaker, finish) = login
            .reply(&self.device, self.server.public(), &reply)
            .unwrap();
        assert_eq!(
            (hello.len(), reply.len(), finish.len()),
            (HELLO_LEN, REPLY_LEN, FINISH_LEN)
        );
        assert_eq!(
            self.gate.finishing(&finish),
            Some(self.device.public().id())
        );
        self.gate
            .finish(self.device.public(), &finish, now)
            .unwrap();
        speaker
    }
    fn ask(&mut self, header: &str, now: u64) -> Result<[u8; 32], Refusal> {
        self.gate.check(header, GET.0, GET.1, b"", now)
    }
}

#[test]
fn a_device_logs_in_and_speaks() {
    let mut b = Both::new();
    let mut s = b.login(0);
    let h = s.header("POST", "/api/units/7/control", b"{\"power_state\":true}");
    let id = b.device.public().id();
    assert_eq!(
        b.gate.check(
            &h,
            "POST",
            "/api/units/7/control",
            b"{\"power_state\":true}",
            5
        ),
        Ok(id)
    );
    // Anything about it changed, and it is not the same request.
    for (m, p, body) in [
        (
            "PUT",
            "/api/units/7/control",
            &b"{\"power_state\":true}"[..],
        ),
        ("POST", "/api/units/8/control", b"{\"power_state\":true}"),
        ("POST", "/api/units/7/control", b"{\"power_state\":null}"),
        // The same bytes, split elsewhere.
        ("POST", "/api/units/7/control{", b"\"power_state\":true}"),
    ] {
        let h = s.header("POST", "/api/units/7/control", b"{\"power_state\":true}");
        assert_eq!(b.gate.check(&h, m, p, body, 5), Err(Refusal::Forged));
    }
}

#[test]
fn requests_may_overtake_each_other_but_not_come_twice() {
    let mut b = Both::new();
    let mut s = b.login(0);
    let mut all: Vec<String> = (0..300).map(|_| s.header(GET.0, GET.1, b"")).collect();
    // Within a window of 128, in any order (here: backwards by tens).
    all.chunks_mut(10).for_each(|c| c.reverse());
    for h in &all {
        assert!(b.ask(h, 1).is_ok());
    }
    for h in &all {
        assert_eq!(b.ask(h, 1), Err(Refusal::Replayed));
    }
    // Held back and let through much later: too old to tell, so refused.
    let old = s.header(GET.0, GET.1, b"");
    (0..128).for_each(|_| assert!(b.ask(&s.header(GET.0, GET.1, b""), 1).is_ok()));
    assert_eq!(b.ask(&old, 1), Err(Refusal::Replayed));
    // A forgery with a huge number does not use the numbers up.
    let real = s.header(GET.0, GET.1, b"");
    let forged = real.replacen(real.split('.').nth(1).unwrap(), "18446744073709551615", 1);
    assert_eq!(b.ask(&forged, 1), Err(Refusal::Forged));
    assert!(b.ask(&real, 1).is_ok());
}

/// The case that decides whether signing once is enough: somebody ends the
/// TLS connection and passes everything on, as a reverse proxy does.
#[test]
fn somebody_in_between_sees_everything_and_can_do_nothing() {
    let mut b = Both::new();
    let (login, hello) = Login::new(&b.device);
    let reply = b.gate.hello(&b.server, &hello, 0).unwrap();
    let (mut s, finish) = login.reply(&b.device, b.server.public(), &reply).unwrap();
    b.gate.finish(b.device.public(), &finish, 0).unwrap();
    let seen = s.header(GET.0, GET.1, b"");
    b.ask(&seen, 0).unwrap();
    // All of it was in the attacker's hands. Nothing of the secret is in it:
    // every 32 bytes that went by, tried as the secret.
    let log = [&hello[..], &reply, &finish].concat();
    let name = seen
        .trim_start_matches("Breeze3 ")
        .split('.')
        .next()
        .unwrap();
    for key in log.windows(32) {
        use hmac::{KeyInit, Mac, SimpleHmac};
        let mut m = SimpleHmac::<sha3::Sha3_512>::new_from_slice(key).unwrap();
        for f in [
            b"request".as_slice(),
            &9u64.to_le_bytes(),
            GET.0.as_bytes(),
            GET.1.as_bytes(),
            b"",
        ] {
            m.update(&(f.len() as u64).to_le_bytes());
            m.update(f);
        }
        let tag: String = m.finalize().into_bytes()[..32]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            b.ask(&format!("Breeze3 {name}.9.{tag}"), 0),
            Err(Refusal::Forged)
        );
    }

    // So they must take part instead, with keys of their own: towards the
    // server as the device ...
    let mallory = Identity::new();
    let (login, mut hello) = Login::new(&mallory);
    hello[..32].copy_from_slice(&b.device.public().id());
    let reply = b.gate.hello(&b.server, &hello, 0).unwrap();
    assert!(
        login.reply(&mallory, b.server.public(), &reply).is_none(),
        "the server signed another conversation"
    );
    let mut finish = reply[..16].to_vec();
    finish.extend_from_slice(&mallory.sign("device", &[0; 64])[..]);
    assert_eq!(
        b.gate.finish(b.device.public(), &finish, 0),
        Err(Refusal::Forged)
    );
    // ... or towards the device as the server.
    let (login, hello) = Login::new(&b.device);
    let reply = Gate::default().hello(&mallory, &hello, 0).unwrap();
    assert!(login.reply(&b.device, b.server.public(), &reply).is_none());
}

#[test]
fn any_change_to_any_message_ends_the_login() {
    let mut b = Both::new();
    let (_, hello) = Login::new(&b.device);
    let good = b.gate.hello(&b.server, &hello, 0).unwrap();
    // The reply was signed for this very HELLO; every byte of it matters.
    for i in (0..REPLY_LEN).step_by(37).chain([0, REPLY_LEN - 1]) {
        let (login, hello) = Login::new(&b.device);
        let mut reply = Gate::default().hello(&b.server, &hello, 0).unwrap();
        reply[i] ^= 1;
        assert!(
            login.reply(&b.device, b.server.public(), &reply).is_none(),
            "byte {i}"
        );
    }
    let (login, _) = Login::new(&b.device);
    assert!(
        login.reply(&b.device, b.server.public(), &good).is_none(),
        "a reply to another HELLO"
    );
    for i in (16..FINISH_LEN).step_by(41).chain([16, FINISH_LEN - 1]) {
        let (login, hello) = Login::new(&b.device);
        let reply = b.gate.hello(&b.server, &hello, 0).unwrap();
        let (_, mut finish) = login.reply(&b.device, b.server.public(), &reply).unwrap();
        finish[i] ^= 1;
        assert_eq!(
            b.gate.finish(b.device.public(), &finish, 0),
            Err(Refusal::Forged),
            "byte {i}"
        );
        // And there is no second try.
        finish[i] ^= 1;
        assert_eq!(
            b.gate.finish(b.device.public(), &finish, 0),
            Err(Refusal::NoSession)
        );
    }
    for n in [0, 1, 31, 32, HELLO_LEN - 1, HELLO_LEN + 1] {
        assert_eq!(
            b.gate.hello(&b.server, &vec![0; n], 0),
            Err(Refusal::Malformed)
        );
    }
    // An X25519 point that makes every secret the same.
    let (_, mut hello) = Login::new(&b.device);
    hello[64..96].fill(0);
    assert_eq!(b.gate.hello(&b.server, &hello, 0), Err(Refusal::Malformed));
}

#[test]
fn one_good_half_of_a_signature_is_not_enough() {
    let (a, b) = (Identity::new(), Identity::new());
    let what = [7u8; 64];
    let good = a.sign("device", &what);
    assert!(a.public().verify("device", &what, &good[..]));
    assert!(
        !a.public().verify("server", &what, &good[..]),
        "another role"
    );
    assert!(
        !a.public().verify("device", &[8; 64], &good[..]),
        "another message"
    );
    let other = b.sign("device", &what);
    for cut in [64] {
        let mixed = [&good[..cut], &other[cut..]].concat();
        assert!(
            !a.public().verify("device", &what, &mixed),
            "only Ed25519 is right"
        );
        let mixed = [&other[..cut], &good[cut..]].concat();
        assert!(
            !a.public().verify("device", &what, &mixed),
            "only ML-DSA is right"
        );
    }
    assert!(
        !a.public()
            .verify("device", &what, &good[..SIGNATURE_LEN - 1])
    );
    // Nor can the halves of two identities make a third that holds.
    let mixed = [&a.public().as_bytes()[..32], &b.public().as_bytes()[32..]].concat();
    let mixed = Public::from_bytes(&mixed).unwrap();
    assert!(!mixed.verify("device", &what, &[&good[..64], &other[64..]].concat()));
}

#[test]
fn an_identity_survives_being_kept() {
    let a = Identity::new();
    let b = Identity::from_seed(a.seed());
    assert_eq!(a.public(), b.public());
    assert!(a.public().verify("x", &[1; 64], &b.sign("x", &[1; 64])[..]));
}

#[test]
fn sessions_end() {
    let hour = 3_600_000;
    let mut b = Both::new();
    let mut s = b.login(0);
    for h in 1..24 {
        assert!(
            b.ask(&s.header(GET.0, GET.1, b""), h * hour).is_ok(),
            "used every hour, it lives"
        );
    }
    assert_eq!(
        b.ask(&s.header(GET.0, GET.1, b""), 24 * hour),
        Err(Refusal::NoSession),
        "but not for ever"
    );
    let mut s = b.login(0);
    assert_eq!(
        b.ask(&s.header(GET.0, GET.1, b""), 2 * hour),
        Err(Refusal::NoSession),
        "nor unused"
    );
    // Revoked is revoked, at once.
    let mut s = b.login(0);
    b.gate.expel(&b.device.public().id());
    assert_eq!(
        b.ask(&s.header(GET.0, GET.1, b""), 1),
        Err(Refusal::NoSession)
    );
    // A device that keeps logging in does not fill the server up.
    let mut first = b.login(10);
    let mut all: Vec<_> = (0..20).map(|i| b.login(11 + i)).collect();
    assert_eq!(b.gate.len(), 8);
    assert_eq!(
        b.ask(&first.header(GET.0, GET.1, b""), 40),
        Err(Refusal::NoSession)
    );
    assert!(b.ask(&all[19].header(GET.0, GET.1, b""), 40).is_ok());
    // Nor does one that never finishes.
    let hellos: Vec<_> = (0..40).map(|_| Login::new(&b.device).1).collect();
    let n = hellos
        .iter()
        .filter(|h| b.gate.hello(&b.server, h, 50).is_ok())
        .count();
    assert_eq!(n, 32);
    assert!(
        b.gate.hello(&b.server, &hellos[0], 15_050).is_ok(),
        "and later there is room again"
    );
}

#[test]
fn pairing_shows_both_the_same_code() {
    let (device, server) = (Identity::new(), Identity::new());
    let (d, offer) = pair::Device::offer(&device);
    let (s, answer) = pair::Server::answer(&server, &offer).unwrap();
    let (number, shown, keys) = d.answered(&answer).unwrap();
    let (code, theirs) = s.revealed(&server, &number).unwrap();
    assert_eq!(shown, code);
    assert_eq!(
        (keys.id(), theirs.id()),
        (server.public().id(), device.public().id())
    );
    assert_eq!(code.len(), 9);
    assert!(pair::same_code(
        &code.to_lowercase().replace('-', " "),
        &code
    ));
    assert!(!pair::same_code("", &code));
}

#[test]
fn somebody_between_a_pairing_makes_the_codes_differ() {
    let (device, server, mallory) = (Identity::new(), Identity::new(), Identity::new());
    // Mallory is the server to the device and a device to the server.
    let (d, offer) = pair::Device::offer(&device);
    let (_, answer) = pair::Server::answer(&mallory, &offer).unwrap();
    let (number, shown, _) = d.answered(&answer).unwrap();
    let (m, offer) = pair::Device::offer(&mallory);
    let (s, answer) = pair::Server::answer(&server, &offer).unwrap();
    let (n2, _, _) = m.answered(&answer).unwrap();
    assert!(!pair::same_code(
        &shown,
        &s.revealed(&server, &n2).unwrap().0
    ));
    // Nor can the number be chosen after all.
    let (s, _) = pair::Server::answer(&server, &offer).unwrap();
    assert!(s.revealed(&server, &number).is_none());
    // Damaged offers and answers are turned away, not believed.
    assert!(pair::Server::answer(&server, &offer[1..]).is_none());
    let (d, _) = pair::Device::offer(&device);
    assert!(d.answered(&[answer, vec![0]].concat()).is_none());
}
