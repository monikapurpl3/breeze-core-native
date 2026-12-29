//! The new codec against 4.x's, which real units have answered for months:
//! the same bytes out, the same meaning in.

use breeze_proto::ac::{command, response, types};
use breeze_proto::{frame, lan, packet};
use breeze_unit::state::{Setting, State};
use breeze_unit::wire::{self, Ask, Fault, Session, Vendor};

/// xorshift: the same cases every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn fill(&mut self, b: &mut [u8]) {
        b.iter_mut().for_each(|x| *x = self.next() as u8);
    }
}

/// A session both sides agree on, opened the way a unit opens one.
fn session(r: &mut Rng) -> (Session, [u8; 32]) {
    let (mut key, mut secret) = ([0u8; 32], [0u8; 32]);
    r.fill(&mut key);
    r.fill(&mut secret);
    let mut p = vec![0x83, 0x70, 0, 64, 0x20, 1, 0, 0];
    p.extend(breeze_proto::security::encrypt_aes_cbc(&key, &secret).unwrap());
    p.extend_from_slice(&<sha2::Sha256 as sha2::Digest>::digest(secret));
    let old = lan::derive_session_key(&key, &p[8..]).unwrap();
    key[0] ^= 1;
    assert!(
        matches!(Session::open(&key, &p), Err(Fault::Refused)),
        "a wrong key is refused"
    );
    key[0] ^= 1;
    (Session::open(&key, &p).unwrap(), old)
}

#[test]
fn requests_are_the_same_bytes() {
    let r = &mut Rng(0x5EED);
    let vendor = Vendor::default();
    for i in 0..4000u32 {
        let (new, old) = session(r);
        let (unit, n, ms) = (r.next(), r.next() as u16, r.next() % 4_000_000_000_000);
        let ts = wire::timestamp(ms);
        assert_eq!(
            ts,
            packet::timestamp_from_unix(ms / 1000, (ms % 1000 / 10) as u8)
        );
        let (ask, theirs) = match i % 4 {
            0 => (
                Ask::Read,
                command::get_state(n as u8, types::TemperatureType::Indoor),
            ),
            1 => (Ask::Capabilities, command::get_capabilities(n as u8)),
            2 => (
                Ask::MoreCapabilities,
                command::get_more_capabilities(n as u8),
            ),
            _ => {
                let b = r.next();
                let bit = |k: u32| b >> k & 1 == 1;
                let modes = [
                    types::Mode::Auto,
                    types::Mode::Cool,
                    types::Mode::Dry,
                    types::Mode::Heat,
                    types::Mode::FanOnly,
                ];
                let swings = [
                    types::SwingMode::Off,
                    types::SwingMode::Horizontal,
                    types::SwingMode::Vertical,
                    types::SwingMode::Both,
                ];
                let (mode, swing) = (
                    modes[(b >> 20) as usize % 5],
                    swings[(b >> 24) as usize % 4],
                );
                let to = Setting {
                    power: bit(0),
                    mode: mode as u8,
                    target_half: 32 + (b >> 32) as u8 % 29,
                    fan: (b >> 40) as u8 & 0x7F,
                    swing: swing as u8,
                    eco: bit(1),
                    turbo: bit(2),
                    sleep: bit(3),
                    fahrenheit: bit(4),
                    purifier: bit(5),
                    aux_heat: bit(6),
                    independent_aux_heat: bit(7),
                    follow_me: bit(8),
                    freeze_protection: bit(9),
                    humidity: (b >> 48) as u8 & 0x7F,
                };
                let old = command::Setpoint {
                    power_on: to.power,
                    mode,
                    target_temperature: f32::from(to.target_half) / 2.0,
                    fan_speed: types::FanSpeed(to.fan),
                    swing_mode: swing,
                    eco: to.eco,
                    turbo: to.turbo,
                    sleep: to.sleep,
                    fahrenheit: to.fahrenheit,
                    purifier: to.purifier,
                    aux_heat: to.aux_heat,
                    independent_aux_heat: to.independent_aux_heat,
                    follow_me: to.follow_me,
                    freeze_protection: to.freeze_protection,
                    target_humidity: to.humidity,
                    beep: bit(10),
                };
                (
                    Ask::Set { to, beep: bit(10) },
                    command::set_state(n as u8, &old),
                )
            }
        };
        let theirs =
            lan::encode_request(&old, n, &packet::encode_at(unit, &theirs, ts), 0).unwrap();
        let ours = new.seal(&vendor, unit, n, ts, &ask);
        assert_eq!(wire::sent(&ours), theirs, "{ask:?}");
        assert_eq!(wire::packet_len(&ours), Ok(Some(theirs.len())));
    }
}

fn reply(r: &mut Rng, old: &[u8; 32], payload: &[u8]) -> Vec<u8> {
    let f = frame::build(
        frame::DeviceType::AirConditioner,
        frame::FrameType::Query,
        payload,
    );
    lan::encode_encrypted(
        old,
        r.next() as u16,
        &packet::encode_at(7, &f, [0; 8]),
        0,
        lan::PacketType::EncryptedResponse,
    )
    .unwrap()
}

#[test]
fn reports_mean_the_same() {
    let r = &mut Rng(0xC0FFEE);
    let vendor = Vendor::default();
    let (new, old) = session(r);
    for i in 0..20_000usize {
        let mut p = vec![0u8; 17 + i % 20];
        r.fill(&mut p);
        p[0] = 0xC0;
        let mut packet = reply(r, &old, &p);
        let got = new.unseal(&vendor, &mut packet).unwrap();
        assert_eq!(got, p);
        let (n, o) = (
            State::parse(got).unwrap(),
            response::State::parse(&p).unwrap(),
        );
        let (s, t) = (n.setting, |x: Option<f32>| {
            x.map(|v| (v * 10.0).round() as i16)
        });
        assert_eq!(
            (
                s.power,
                s.mode,
                f32::from(s.target_half) / 2.0,
                s.fan,
                s.swing
            ),
            (
                o.power_on,
                o.mode_raw,
                o.target_temperature,
                o.fan_speed.0,
                o.swing_raw
            )
        );
        assert_eq!(
            (s.eco, s.turbo, s.sleep, s.fahrenheit, s.purifier),
            (o.eco, o.turbo, o.sleep, o.fahrenheit, o.purifier)
        );
        assert_eq!(
            (s.aux_heat, s.independent_aux_heat, s.follow_me),
            (o.aux_heat, o.independent_aux_heat, o.follow_me)
        );
        assert_eq!(
            (s.humidity, s.freeze_protection),
            (
                o.target_humidity.unwrap_or(40),
                o.freeze_protection.unwrap_or(false)
            )
        );
        assert_eq!(
            (n.indoor, n.outdoor),
            (t(o.indoor_temperature), t(o.outdoor_temperature)),
            "{p:02x?}"
        );
        assert_eq!(
            (n.filter_alert, n.display_on, n.error),
            (o.filter_alert, o.display_on, o.error_code)
        );
    }
}

#[test]
fn damage_is_noticed_and_nothing_panics() {
    let r = &mut Rng(0xBAD);
    let vendor = Vendor::default();
    let (new, old) = session(r);
    let good = reply(r, &old, &[0xC0; 24]);
    for i in 0..good.len() * 8 {
        let mut p = good.clone();
        p[i / 8] ^= 1 << (i % 8);
        // The first five bytes are the framing's to judge.
        assert!(
            wire::packet_len(&p) != Ok(Some(good.len())) || new.unseal(&vendor, &mut p).is_err(),
            "bit {i}"
        );
    }
    for n in 0..good.len() {
        assert!(new.unseal(&vendor, &mut good[..n].to_vec()).is_err());
        let mut noise = vec![0u8; n];
        r.fill(&mut noise);
        let _ = (
            new.unseal(&vendor, &mut noise.clone()),
            wire::packet_len(&noise),
            State::parse(&noise),
            Session::open(&[1; 32], &noise),
        );
    }
}

#[test]
fn abilities_are_the_same() {
    use breeze_proto::ac::capabilities::Capabilities;
    use breeze_unit::abilities::{self, Abilities};
    let ids = [
        0x0214u16, 0x0215, 0x0210, 0x0212, 0x021A, 0x0213, 0x0224, 0x021F, 0x0225, 0x0225, 0x0040,
        0x0216, 0x7777, 0x1234,
    ];
    let r = &mut Rng(0xAB1E);
    let mut one = || {
        let n = r.next() % 9;
        let mut p = vec![0xB5, n as u8];
        for _ in 0..n {
            let id = ids[r.next() as usize % ids.len()];
            let len = if id == 0x0225 {
                5 + r.next() % 3
            } else {
                r.next() % 3
            } as usize;
            p.extend_from_slice(&id.to_le_bytes());
            p.push(len as u8);
            (0..len).for_each(|_| {
                p.push(if id == 0x0225 {
                    30 + (r.next() % 34) as u8
                } else {
                    (r.next() % 17) as u8
                })
            });
        }
        (0..r.next() % 4).for_each(|_| p.push(r.next() as u8 % 2));
        if r.next().is_multiple_of(8) {
            p.truncate(r.next() as usize % (p.len() + 1));
        }
        p
    };
    for _ in 0..50_000 {
        let (a, b) = (one(), one());
        let mut old = Capabilities::parse(&a);
        assert_eq!(abilities::more(&a), old.additional, "{a:?}");
        old.merge(&Capabilities::parse(&b));
        let new = Abilities::read(&a, &b);
        assert_eq!(
            (new.cool, new.heat, new.dry, new.auto),
            (old.cool_mode, old.heat_mode, old.dry_mode, old.auto_mode),
            "{a:?} {b:?}"
        );
        assert_eq!(
            (new.swing_horizontal, new.swing_vertical),
            (old.swing_horizontal, old.swing_vertical)
        );
        let fan = [
            old.supports_fan_silent(),
            old.supports_fan_low(),
            old.supports_fan_medium(),
            old.supports_fan_high(),
            old.supports_fan_auto(),
        ];
        assert_eq!((new.fan, new.fan_any), (fan, old.fan_custom), "{a:?} {b:?}");
        assert_eq!(
            (new.eco, new.turbo, new.freeze_protection),
            (old.eco, old.turbo(), old.freeze_protection),
            "{a:?} {b:?}"
        );
        assert_eq!(
            (new.display, new.humidity),
            (old.display_control, old.humidity_manual_set),
            "{a:?} {b:?}"
        );
        let range = (
            f64::from(new.range_half.0) / 2.0,
            f64::from(new.range_half.1) / 2.0,
        );
        assert_eq!(
            range,
            (old.min_temperature(), old.max_temperature()),
            "{a:?} {b:?}"
        );
        assert_eq!(
            new.unknown,
            old.unknown_ids.iter().copied().collect::<Vec<_>>()
        );
    }
}

#[test]
fn an_answer_to_the_greeting_means_the_same() {
    use breeze_unit::find;
    let p = include_bytes!("../../breeze-proto/tests/fixtures/discovery-reply-v3.bin");
    let from = std::net::Ipv4Addr::new(10, 0, 0, 9);
    let (new, old) = (
        find::read(from, p).unwrap(),
        breeze_proto::discover::parse(from, p).unwrap(),
    );
    assert_eq!((new.ip, new.port, new.id), (old.ip, old.port, old.id));
    assert_eq!(
        (new.ssid, new.kind, new.locked),
        (old.ssid, old.device_type, true)
    );
    for i in 0..p.len() {
        let mut bad = p.to_vec();
        bad[i] ^= 0x55;
        let _ = (find::read(from, &bad), find::read(from, &p[..i]));
    }
    let hosts = find::hosts("192.168.1.77/24").unwrap();
    assert_eq!((hosts.len(), hosts[0].octets()), (254, [192, 168, 1, 1]));
    for no in [
        "8.8.8.0/24",
        "10.0.0.0/8",
        "10.0.0.1",
        "x/24",
        "10.0.0.0/33",
    ] {
        assert!(find::hosts(no).is_none(), "{no}");
    }
}
