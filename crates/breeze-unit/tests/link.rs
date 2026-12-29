//! The connection's rules, in virtual time, against a unit that behaves as
//! the real ones were measured to: deaf for 510 ms after the handshake (and
//! again after anything sent in that time), one answer per 718 ms, gone after
//! 30 s of silence.

use breeze_proto::{frame, lan, packet, security};
use breeze_unit::abilities::Abilities;
use breeze_unit::link::{Do, Event, Link, Ms, Timing, Trouble};
use breeze_unit::state::{Change, Mode, State};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

const KEY: [u8; 32] = [7; 32];
const TOKEN: [u8; 64] = [9; 64];
const CYCLE: Ms = 718;

/// The unit. Its half of the protocol is 4.x's code, not the code under test.
struct Unit {
    /// The bytes of its state report that matter here.
    power: bool,
    target: u8,
    mode: u8,
    fan: u8,
    swing: u8,
    session: Option<[u8; 32]>,
    deaf_until: Ms,
    busy_until: Ms,
    last: Ms,
    /// (when, bytes) on their way back.
    out: VecDeque<(Ms, Vec<u8>)>,
    /// Requests to ignore, counted from now.
    ignore: u32,
    /// How much later than usual to answer the next one.
    slow: Ms,
    there: bool,
    refuses: bool,
    answers: bool,
    clamps: bool,
    /// It has a second half of abilities to tell; it never tells any.
    more: bool,
    mute: bool,
    asked: Vec<(Ms, u8)>,
}

impl Unit {
    fn new() -> Unit {
        Unit {
            power: false,
            target: 24,
            mode: 2,
            fan: 60,
            swing: 0,
            session: None,
            deaf_until: 0,
            busy_until: 0,
            last: 0,
            out: VecDeque::new(),
            ignore: 0,
            slow: 0,
            there: true,
            refuses: false,
            answers: true,
            clamps: false,
            more: false,
            mute: false,
            asked: vec![],
        }
    }
    fn report(&self) -> Vec<u8> {
        let mut p = vec![0u8; 24];
        p[0] = 0xC0;
        p[1] = self.power.into();
        p[2] = (self.target - 16) | self.mode << 5;
        p[3] = self.fan;
        p[7] = self.swing;
        p[11] = 92;
        p[12] = 0xFF;
        p[19] = 40;
        p
    }
    fn take(&mut self, now: Ms, b: &[u8]) {
        if b[5] & 0xF == 0 {
            if !self.answers {
                return;
            }
            if self.refuses || b[8..] != TOKEN {
                return self
                    .out
                    .push_back((now + 50, vec![0x83, 0x70, 0, 0, 0x20, 0xF, 0, 0]));
            }
            let secret = [3u8; 32];
            let mut p = vec![0x83, 0x70, 0, 64, 0x20, 1, 0, 0];
            p.extend(security::encrypt_aes_cbc(&KEY, &secret).unwrap());
            p.extend_from_slice(&Sha256::digest(secret));
            self.session = Some(lan::derive_session_key(&KEY, &p[8..]).unwrap());
            self.out.push_back((now + 50, p));
            self.deaf_until = now + 50 + 510;
            return;
        }
        let (_, v2) = lan::decode_encrypted(b, &self.session.expect("a session first"))
            .expect("a request a unit can read");
        let f = packet::decode(&v2).unwrap();
        let c = frame::parse(&f, frame::DeviceType::AirConditioner)
            .unwrap()
            .to_vec();
        self.last = now;
        if now < self.deaf_until {
            self.deaf_until = now + 510;
            return;
        }
        self.asked.push((now, c[0]));
        if self.ignore > 0 {
            self.ignore -= 1;
            return;
        }
        if !self.answers {
            return;
        }
        if c[0] == 0x40 {
            self.power = c[1] & 1 == 1;
            self.target = if c[2] & 0xF == 0 {
                c[18] + 12
            } else {
                (c[2] & 0xF) + 16
            };
            if self.clamps {
                self.target = self.target.min(26);
            }
            self.mode = c[2] >> 5;
            self.fan = c[3];
            self.swing = c[7] & 0xF;
        }
        if c[0] == 0xB5 && self.mute {
            return;
        }
        let payload = match (c[0], c[2]) {
            (0xB5, 0) => vec![0xB5, 1, 0x12, 0x02, 1, 1, self.more.into(), 0],
            (0xB5, _) => vec![0xB5, 1, 0x1A, 0x02, 1, 1, 0, 0],
            _ => self.report(),
        };
        let f = frame::build(
            frame::DeviceType::AirConditioner,
            frame::FrameType::Query,
            &payload,
        );
        let p = lan::encode_encrypted(
            &self.session.unwrap(),
            1,
            &packet::encode_at(5, &f, [0; 8]),
            0,
            lan::PacketType::EncryptedResponse,
        )
        .unwrap();
        self.busy_until = self.busy_until.max(now) + CYCLE + std::mem::take(&mut self.slow);
        self.out.push_back((self.busy_until, p));
    }
}

struct World {
    now: Ms,
    link: Link,
    unit: Unit,
    up: bool,
    log: Vec<(Ms, Event)>,
    connects: u32,
}

impl World {
    fn new() -> World {
        World {
            now: 1_000,
            link: Link::new(5, TOKEN.to_vec(), KEY, Timing::default()),
            unit: Unit::new(),
            up: false,
            log: vec![],
            connects: 0,
        }
    }
    /// Run until `until`, doing what the link says.
    fn run(&mut self, until: Ms) {
        loop {
            let wake = match self.link.poll(self.now, 0) {
                Do::Connect => {
                    self.connects += 1;
                    if self.unit.there {
                        self.up = true;
                        self.unit.session = None;
                        self.unit.out.clear();
                        self.unit.last = self.now;
                        self.now += 5;
                        self.link.connected()
                    } else {
                        self.now += 5;
                        self.link.closed(self.now)
                    }
                    continue;
                }
                Do::Send(b) => {
                    let b = b.to_vec();
                    if self.up {
                        self.unit.take(self.now, &b)
                    }
                    continue;
                }
                Do::Close => {
                    self.up = false;
                    self.unit.out.clear();
                    self.link.closed(self.now);
                    continue;
                }
                Do::Wait(t) => t,
            };
            while let Some(e) = self.link.event() {
                self.log.push((self.now, e));
            }
            let hang_up = if self.up {
                self.unit.last + 30_000
            } else {
                Ms::MAX
            };
            let arrive = self.unit.out.front().map_or(Ms::MAX, |(t, _)| *t);
            let next = wake.min(arrive).min(hang_up);
            if next > until {
                self.now = until;
                return;
            }
            assert!(next >= self.now, "time runs backwards: a busy loop");
            self.now = next;
            if next == arrive {
                let (_, b) = self.unit.out.pop_front().unwrap();
                let (a, z) = b.split_at(b.len() / 3);
                self.link.received(a, next);
                self.link.received(z, next);
            } else if next == hang_up {
                self.up = false;
                self.link.closed(next);
            }
        }
    }
    fn go(&mut self, ms: Ms) {
        self.run(self.now + ms)
    }
    /// How long after `from` the change with this ticket was done.
    fn done(&self, ticket: u64, from: Ms) -> Option<Ms> {
        self.log
            .iter()
            .find(|(_, e)| matches!(e, Event::Done(t, _) if *t >= ticket))
            .map(|(t, _)| t - from)
    }
    fn state(&self) -> State {
        self.link.state().unwrap().0
    }
}
fn target(c: u8) -> Change {
    Change {
        target_half: Some(c * 2),
        ..Change::default()
    }
}

#[test]
fn a_cold_start_waits_only_for_the_unit() {
    let mut w = World::new();
    w.go(1_400);
    // connect 5, handshake 50, settle 560, one answer 718.
    assert_eq!(w.log[0].0 - 1_000, 5 + 50 + 560 + CYCLE);
    assert_eq!(w.unit.asked.len(), 1);
}

#[test]
fn a_change_is_one_exchange_and_carries_everything() {
    let mut w = World::new();
    w.go(12_345);
    let t0 = w.now;
    let t = w.link.change(target(21), w.now);
    w.go(2_000);
    // At worst a routine read is on its way first; here none was.
    assert_eq!(w.done(t, t0), Some(CYCLE));
    assert_eq!(
        (w.unit.target, w.unit.mode, w.unit.fan, w.unit.power),
        (21, 2, 60, false)
    );
    assert_eq!(w.state().setting.target_half, 42);
}

#[test]
fn a_slider_sends_the_last_word_not_every_word() {
    let mut w = World::new();
    w.go(5_000);
    let (t0, before) = (w.now, w.unit.asked.len());
    let mut last = 0;
    for c in 18..=28 {
        last = w.link.change(target(c), w.now);
        w.go(60);
    }
    w.link.change(
        Change {
            mode: Some(Mode::Heat),
            ..Change::default()
        },
        w.now,
    );
    w.go(5_000);
    assert_eq!((w.unit.target, w.unit.mode), (28, 4));
    assert_eq!(
        w.unit.asked[before..]
            .iter()
            .filter(|(_, k)| *k == 0x40)
            .count(),
        2
    );
    assert_eq!(w.done(last, t0), Some(2 * CYCLE));
}

#[test]
fn the_connection_never_goes_cold() {
    let mut w = World::new();
    w.go(3_600_000);
    assert_eq!(w.connects, 1, "an hour, one connection");
    let reads = w.unit.asked.len() as u64;
    assert!((360..=400).contains(&reads), "{reads} reads in an hour");
    // And renewed, quietly, before the session gets too old.
    w.go(12 * 3_600_000);
    assert_eq!(w.connects, 2);
    assert!(
        w.log.iter().all(|(_, e)| matches!(e, Event::State(_))),
        "nobody was bothered with it"
    );
}

#[test]
fn the_remote_is_noticed_and_not_undone() {
    let mut w = World::new();
    w.go(30_000);
    w.unit.mode = 4; // somebody used the remote
    // Known within one idle interval and two answers (one may be under way).
    w.go(9_000 + 2 * CYCLE);
    assert_eq!(w.state().setting.mode, 4);
    w.link.change(target(20), w.now);
    w.go(2_000);
    assert_eq!((w.unit.mode, w.unit.target), (4, 20));
}

#[test]
fn an_ignored_request_costs_a_resend_not_the_connection() {
    let mut w = World::new();
    w.go(5_000);
    w.unit.ignore = 1;
    let t0 = w.now;
    let t = w.link.change(target(19), w.now);
    w.go(4_000);
    assert_eq!(w.done(t, t0), Some(900 + CYCLE));
    assert_eq!((w.connects, w.link.counts.resends), (1, 1));
}

#[test]
fn a_late_answer_is_not_taken_for_the_answer_to_a_change() {
    let mut w = World::new();
    w.go(5_000);
    // The read is slow, so it is asked twice, and answered twice.
    w.unit.slow = CYCLE;
    w.link.refresh(w.now);
    w.go(CYCLE * 2 + 20);
    let (t0, t) = (w.now, w.link.change(target(30), w.now));
    w.go(6_000);
    assert_eq!(
        (w.link.counts.late, w.link.counts.resends),
        (1, 1),
        "and the change itself was not sent twice"
    );
    let when = w.done(t, t0).unwrap();
    assert!(when > CYCLE, "not before the unit can have done it: {when}");
    let told = w
        .log
        .iter()
        .rev()
        .find(|(_, e)| matches!(e, Event::Done(..)))
        .unwrap()
        .0;
    let State { setting, .. } = w
        .log
        .iter()
        .filter(|(at, _)| *at <= told)
        .filter_map(|(_, e)| match e {
            Event::State(s) => Some(*s),
            _ => None,
        })
        .next_back()
        .unwrap();
    assert_eq!(
        setting.target_half, 60,
        "the state that goes with it is the new one"
    );
    // Nothing anybody was shown went backwards.
    assert!(
        !w.log.iter().any(
            |(at, e)| *at > told && matches!(e, Event::State(s) if s.setting.target_half != 60)
        )
    );
}

#[test]
fn a_unit_that_does_not_do_all_that_was_asked_is_believed() {
    let mut w = World::new();
    w.unit.clamps = true;
    w.go(5_000);
    let t = w.link.change(target(30), w.now);
    w.go(1_000);
    assert!(w.done(t, 0).is_some());
    assert_eq!(w.state().setting.target_half, 52);
}

#[test]
fn a_dead_connection_costs_one_more_not_an_error() {
    let mut w = World::new();
    w.go(5_000);
    // Gone without a word: the unit's Wi-Fi module restarted.
    w.unit.session = Some([0; 32]);
    w.up = false;
    let (t0, t) = (w.now, w.link.change(target(22), w.now));
    w.go(8_000);
    assert_eq!(w.unit.target, 22);
    // Three unanswered sends, then a whole new connection, reading first or not.
    assert!(w.done(t, t0).unwrap() <= 3 * 900 + 5 + 50 + 560 + 2 * CYCLE);
    assert!(
        !w.log
            .iter()
            .any(|(_, e)| matches!(e, Event::Failed(..) | Event::Lost(_)))
    );
}

#[test]
fn a_unit_that_is_off_says_so_once_and_soon() {
    let mut w = World::new();
    w.go(5_000);
    w.unit.there = false;
    w.up = false;
    w.link.closed(w.now);
    w.log.clear();
    let (t0, t) = (w.now, w.link.change(target(22), w.now));
    w.go(600_000);
    assert_eq!(
        w.log[..2],
        [
            (t0 + 10, Event::Failed(t, Trouble::Unreachable)),
            (t0 + 10, Event::Lost(Trouble::Unreachable))
        ]
    );
    assert_eq!(w.log.len(), 2, "and not again");
    assert!(w.connects < 25, "{} attempts in ten minutes", w.connects);
    // Back: noticed at once when somebody asks, and said once.
    w.unit.there = true;
    let (t0, t) = (w.now, w.link.change(target(23), w.now));
    w.go(4_000);
    assert_eq!(w.done(t, t0), Some(5 + 50 + 560 + 2 * CYCLE));
    assert_eq!(w.log.iter().filter(|(_, e)| *e == Event::Found).count(), 1);
}

#[test]
fn a_wrong_key_is_told_apart_and_not_hammered() {
    let mut w = World::new();
    w.unit.refuses = true;
    w.go(600_000);
    assert_eq!(w.log[0].1, Event::Lost(Trouble::Refused));
    assert!(w.connects <= 11, "{}", w.connects);
}

#[test]
fn what_a_unit_can_do_is_asked_when_there_is_time() {
    for (more, mute) in [(false, false), (true, false), (false, true)] {
        let mut w = World::new();
        w.unit.more = more;
        w.unit.mute = mute;
        w.link.wonder();
        w.go(20_000);
        let got: Vec<&Abilities> = w
            .log
            .iter()
            .filter_map(|(_, e)| {
                if let Event::Abilities(a) = e {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].eco, got[0].turbo), (!mute, more));
        assert!(
            matches!(w.log[0].1, Event::State(_)),
            "the state comes first"
        );
        assert_eq!(
            w.connects, 1,
            "one unanswered question is not a dead connection"
        );
    }
}

/// Whatever happens in whatever order, a change ends in exactly one of done
/// or failed, and the last word wins once the unit is well.
#[test]
fn chaos() {
    let mut x = 0x1234_5678_9ABC_DEFFu64;
    let mut r = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for _ in 0..300 {
        let mut w = World::new();
        let mut last = 24;
        let mut asked = 0;
        for _ in 0..40 {
            match r(9) {
                0..=3 => {
                    last = 17 + r(14) as u8;
                    asked = w.link.change(target(last), w.now);
                }
                4 => w.unit.ignore = r(4) as u32,
                5 => w.unit.slow = r(3) * CYCLE,
                6 => {
                    w.up = false;
                    w.unit.out.clear();
                    if r(2) == 0 {
                        w.link.closed(w.now)
                    }
                }
                7 => w.unit.there = r(3) != 0,
                _ => w.link.watch(r(2) == 0, w.now),
            }
            let ms = r(4_000);
            w.go(ms);
        }
        w.unit.there = true;
        w.unit.ignore = 0;
        w.go(120_000);
        last = if w
            .log
            .iter()
            .any(|(_, e)| matches!(e, Event::Failed(t, _) if *t >= asked))
        {
            w.unit.target
        } else {
            last
        };
        assert_eq!(
            (w.unit.target, w.state().setting.target_half),
            (last, last * 2)
        );
        let ends = |t: u64| {
            w.log
                .iter()
                .filter(|(_, e)| matches!(e, Event::Done(u, _) | Event::Failed(u, _) if *u >= t))
                .count()
        };
        assert!(
            asked == 0 || ends(asked) == 1,
            "ticket {asked} ended {} times",
            ends(asked)
        );
    }
}
