//! The connection to one unit, as a state machine that does no I/O and has no
//! clock of its own: it is told what arrived and what time it is, and says
//! what to do next. That is what lets every rule about waiting be tested in
//! virtual time, in microseconds.
//!
//! One request is in flight at a time. A unit does queue several, but it
//! answers one per ~718 ms however they arrive, so sending ahead would save a
//! 5 ms network round trip and cost knowing which answer is whose.

use std::collections::VecDeque;

use crate::abilities::{self, Abilities};
use crate::state::{Change, Setting, State};
use crate::wire::{self, Ask, Fault, Session, Vendor};

/// Milliseconds on a clock that only goes forward.
pub type Ms = u64;

/// Measured on real units (DESIGN-v5.md), except where it says otherwise.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Silence after the handshake. A request in the first 500 ms is ignored
    /// *and starts the wait again*; 520 is enough.
    pub settle: Ms,
    /// Then ask again: 98 % of answers take 713-760 ms, about 1 % never come.
    pub reply: Ms,
    /// A handshake usually takes 50 ms, but a second right after another
    /// connection was closed.
    pub handshake: Ms,
    /// Sends of one request before the connection counts as dead.
    pub sends: u8,
    /// Read this often when nobody is watching. It keeps the connection (a
    /// unit hangs up 30 s after the last request) and, being less than
    /// `base`, means a change never has to wait for a read first.
    pub idle: Ms,
    /// Read this often while somebody is.
    pub watched: Ms,
    /// The oldest state a change may be built on. A command restates
    /// everything, so an old one would undo what the unit's own remote did.
    pub base: Ms,
    /// A session's life; renewed when nothing is waiting.
    pub session: Ms,
    /// Between attempts at a unit that is not there: doubling, up to `max`.
    pub retry: Ms,
    pub retry_max: Ms,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            settle: 560,
            reply: 900,
            handshake: 2_000,
            sends: 3,
            idle: 9_000,
            watched: 5_000,
            base: 10_000,
            session: 12 * 3_600_000,
            retry: 1_000,
            retry_max: 60_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// No connection, or none that answers.
    Unreachable,
    /// The unit refuses the token and key.
    Refused,
}

/// What came of something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// What the unit is doing, as it just said itself.
    State(State),
    /// Every change up to this ticket is done, by asking for this. What came
    /// of it is the last [`Event::State`]: a unit does not always do it all.
    Done(Ticket, Setting),
    /// Every change up to this ticket failed, and will not be tried again.
    Failed(Ticket, Trouble),
    /// The unit stopped answering, or answers again.
    Lost(Trouble),
    Found,
    /// What the unit can do.
    Abilities(Abilities),
}

/// Numbers changes in the order they were asked for.
pub type Ticket = u64;

/// What the caller must do now.
#[derive(Debug, PartialEq, Eq)]
pub enum Do<'a> {
    Connect,
    /// Write all of it.
    Send(&'a [u8]),
    Close,
    /// Nothing until this time, unless something arrives or is asked.
    Wait(Ms),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Down {
        until: Ms,
    },
    Connecting,
    Shaking,
    Settling {
        until: Ms,
    },
    Open,
    /// To be closed by the caller, then `Down`.
    Closing {
        until: Ms,
    },
}

#[derive(Debug, Clone, Copy)]
struct Flight {
    ask: Ask,
    sends: u8,
    /// When the answer should be here by.
    due: Ms,
    /// The wish this carries, for a `Set`, to be tried again if the
    /// connection dies under it.
    wish: Wish,
}

#[derive(Debug, Clone, Copy, Default)]
struct Wish {
    change: Change,
    upto: Ticket,
    some: bool,
}

pub struct Link {
    unit: u64,
    token: Vec<u8>,
    key: [u8; 32],
    timing: Timing,
    vendor: Vendor,
    phase: Phase,
    session: Option<(Session, Ms)>,
    /// Requests are numbered; a unit does not seem to care how.
    n: u16,
    flight: Option<Flight>,
    /// Answers that may still come to requests that were sent twice, and when
    /// to stop expecting them.
    late: u8,
    late_until: Ms,
    wish: Wish,
    ticket: Ticket,
    state: Option<(State, Ms)>,
    watched: bool,
    /// Read as soon as possible, whatever the schedule says.
    now: bool,
    /// Connections in a row that ended without an answer.
    tries: u8,
    retry: Ms,
    lost: Option<Trouble>,
    wonder: bool,
    /// The first half of what it can do, while the second is asked for.
    first: Option<Vec<u8>>,
    rx: Vec<u8>,
    tx: [u8; wire::REQUEST_LEN],
    events: VecDeque<Event>,
    pub counts: Counts,
}

/// For a diagnostics screen, since the start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub connects: u64,
    pub requests: u64,
    pub resends: u64,
    pub late: u64,
}

impl Link {
    pub fn new(unit: u64, token: Vec<u8>, key: [u8; 32], timing: Timing) -> Link {
        Link {
            unit,
            token,
            key,
            timing,
            vendor: Vendor::default(),
            phase: Phase::Down { until: 0 },
            session: None,
            n: 0,
            flight: None,
            late: 0,
            late_until: 0,
            wish: Wish::default(),
            ticket: 0,
            state: None,
            watched: false,
            now: false,
            tries: 0,
            retry: timing.retry,
            lost: None,
            wonder: false,
            first: None,
            rx: Vec::with_capacity(512),
            tx: [0; wire::REQUEST_LEN],
            events: VecDeque::new(),
            counts: Counts::default(),
        }
    }

    /// What the unit last said, and when.
    pub fn state(&self) -> Option<(State, Ms)> {
        self.state
    }

    pub fn event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Ask for a change. Wishes made while another is on its way are sent
    /// together, the latest word on each thing winning.
    pub fn change(&mut self, change: Change, now: Ms) -> Ticket {
        self.ticket += 1;
        if self.wish.some {
            self.wish.change.merge(change);
        } else {
            self.wish = Wish {
                change,
                upto: 0,
                some: true,
            };
        }
        self.wish.upto = self.ticket;
        self.hurry(now);
        self.ticket
    }

    /// Somebody is looking, or nobody is any more.
    pub fn watch(&mut self, on: bool, now: Ms) {
        if on
            && !self.watched
            && self
                .state
                .is_none_or(|(_, at)| now - at >= self.timing.watched)
        {
            self.refresh(now);
        }
        self.watched = on;
    }

    /// Read now rather than when it is next due.
    pub fn refresh(&mut self, now: Ms) {
        self.now = true;
        self.hurry(now);
    }

    /// Find out what it can do, when there is nothing more urgent.
    pub fn wonder(&mut self) {
        self.wonder = true;
    }

    /// Somebody is waiting: do not sit out a long pause between attempts.
    fn hurry(&mut self, now: Ms) {
        if let Phase::Down { until } = &mut self.phase {
            *until = (*until).min(now);
        }
    }

    // ---- what happened -----------------------------------------------------

    /// The connection is there.
    pub fn connected(&mut self) {
        if self.phase == Phase::Connecting {
            self.counts.connects += 1;
            self.rx.clear();
            self.phase = Phase::Shaking;
            self.flight = None;
        }
    }

    /// The connection could not be made, or is gone.
    pub fn closed(&mut self, now: Ms) {
        match self.phase {
            Phase::Closing { .. } | Phase::Down { .. } => {}
            // Hung up while nothing was asked: nobody is worse off yet.
            Phase::Open if self.flight.is_none() => self.drop_link(now),
            _ => self.fail(Trouble::Unreachable, now),
        }
        if let Phase::Closing { until } = self.phase {
            self.phase = Phase::Down { until };
        }
    }

    /// Bytes from the unit.
    pub fn received(&mut self, bytes: &[u8], now: Ms) {
        self.rx.extend_from_slice(bytes);
        loop {
            let len = match wire::packet_len(&self.rx) {
                Ok(Some(n)) if self.rx.len() >= n => n,
                Ok(_) => return,
                Err(_) => return self.fail(Trouble::Unreachable, now),
            };
            match self.phase {
                Phase::Shaking => match Session::open(&self.key, &self.rx[..len]) {
                    Ok(s) => {
                        self.session = Some((s, now));
                        self.phase = Phase::Settling {
                            until: now + self.timing.settle,
                        };
                        self.flight = None;
                    }
                    Err(Fault::Refused) => return self.fail(Trouble::Refused, now),
                    Err(Fault::Garbled) => return self.fail(Trouble::Unreachable, now),
                },
                // Nothing was asked yet, so this answers nothing.
                Phase::Settling { .. } => {}
                Phase::Open => {
                    let Some((session, _)) = &self.session else {
                        return;
                    };
                    let mut packet = [0u8; wire::MAX_PACKET];
                    packet[..len].copy_from_slice(&self.rx[..len]);
                    match session.unseal(&self.vendor, &mut packet[..len]) {
                        Ok(payload) => {
                            let payload: &[u8] = payload;
                            let (state, kind) = (State::parse(payload), payload[0]);
                            match state {
                                Some(s) => self.told(s, now),
                                None if kind == 0xB5 => {
                                    let v = payload.to_vec();
                                    self.able(v, now);
                                }
                                // Something unasked for, which some firmware sends.
                                None => {}
                            }
                        }
                        Err(_) => return self.fail(Trouble::Unreachable, now),
                    }
                }
                _ => return self.rx.clear(),
            }
            self.rx.drain(..len);
        }
    }

    /// A state report. Reads and changes are answered alike, so whose answer
    /// it is has to be worked out.
    fn told(&mut self, state: State, now: Ms) {
        if now >= self.late_until {
            self.late = 0;
        }
        let Some(f) = self.flight else {
            // The second answer to something asked twice; no older than what
            // is known, since a unit answers in order.
            self.late = self.late.saturating_sub(1);
            self.counts.late += 1;
            return;
        };
        if let Ask::Set { to, .. } = f.ask
            && state.setting != to
            && self.late > 0
        {
            // It does not say what was asked for, and an older answer is
            // still due: this is that one, from before the change.
            self.late -= 1;
            self.counts.late += 1;
            self.flight = Some(Flight {
                due: now + self.timing.reply * (1 + Ms::from(self.late)),
                ..f
            });
            return;
        }
        if matches!(f.ask, Ask::Capabilities | Ask::MoreCapabilities) {
            return;
        }
        self.answered(f, now);
        self.state = Some((state, now));
        if self.lost.take().is_some() {
            self.events.push_back(Event::Found);
        }
        self.events.push_back(Event::State(state));
        if let Ask::Set { to, .. } = f.ask {
            self.events.push_back(Event::Done(f.wish.upto, to));
        }
        self.now = false;
    }

    /// An answer to what the unit can do. Not every unit has a second one to
    /// give, and asking it anyway would look like a dead connection.
    fn able(&mut self, payload: Vec<u8>, now: Ms) {
        let Some(f) = self.flight else { return };
        match f.ask {
            Ask::Capabilities => {
                let more = abilities::more(&payload);
                self.answered(f, now);
                self.first = Some(payload);
                if !more {
                    self.know(&[]);
                }
            }
            Ask::MoreCapabilities => {
                self.answered(f, now);
                self.know(&payload);
            }
            _ => {}
        }
    }

    fn know(&mut self, second: &[u8]) {
        self.wonder = false;
        let first = self.first.take().unwrap_or_default();
        self.events
            .push_back(Event::Abilities(Abilities::read(&first, second)));
    }

    fn answered(&mut self, f: Flight, now: Ms) {
        self.flight = None;
        self.tries = 0;
        self.retry = self.timing.retry;
        if f.sends > 1 {
            // Any of the earlier sends may still be answered, one per cycle.
            self.late = f.sends - 1;
            self.late_until = now + self.timing.reply * Ms::from(self.late) * 2;
        }
    }

    /// This connection is over. Whoever waits gets one more, new one before
    /// they are told: a unit that hangs up mid-request usually answers the
    /// next connection at once.
    fn fail(&mut self, why: Trouble, now: Ms) {
        if let Some(Flight {
            ask: Ask::Set { .. },
            wish: mut sent,
            ..
        }) = self.flight
        {
            // Back on the list, under anything asked for since. The unit may
            // have done it already; asking twice for the same thing is no harm.
            if self.wish.some {
                sent.change.merge(self.wish.change);
                sent.upto = self.wish.upto;
            }
            self.wish = sent;
        }
        self.tries = self.tries.saturating_add(1);
        if self.tries < 2 && why != Trouble::Refused {
            return self.drop_link(now);
        }
        if self.wish.some {
            self.events.push_back(Event::Failed(self.wish.upto, why));
            self.wish = Wish::default();
        }
        self.now = false;
        if self.lost != Some(why) {
            self.lost = Some(why);
            self.events.push_back(Event::Lost(why));
        }
        // A wrong key does not become right by asking often.
        let pause = if why == Trouble::Refused {
            self.timing.retry_max
        } else {
            self.retry
        };
        self.retry = (self.retry * 2).min(self.timing.retry_max);
        self.drop_link(now + pause);
    }

    fn drop_link(&mut self, until: Ms) {
        self.flight = None;
        self.session = None;
        self.late = 0;
        self.rx.clear();
        self.phase = Phase::Closing { until };
    }

    // ---- what to do --------------------------------------------------------

    /// What to do at `now`. Call it again after doing it, and after anything
    /// that happened or was asked. `unix_ms` only dates packets.
    pub fn poll(&mut self, now: Ms, unix_ms: u64) -> Do<'_> {
        loop {
            match self.phase {
                Phase::Closing { .. } => return Do::Close,
                Phase::Down { until } if now < until => return Do::Wait(until),
                Phase::Down { .. } => {
                    self.phase = Phase::Connecting;
                    return Do::Connect;
                }
                Phase::Connecting => return Do::Wait(Ms::MAX),
                Phase::Shaking => match self.flight {
                    None => {
                        self.flight = Some(Flight {
                            ask: Ask::Read,
                            sends: 1,
                            due: now + self.timing.handshake,
                            wish: Wish::default(),
                        });
                        self.n = self.n.wrapping_add(1);
                        let n = wire::handshake(&mut self.tx, self.n, &self.token);
                        return Do::Send(&self.tx[..n]);
                    }
                    Some(f) if now < f.due => return Do::Wait(f.due),
                    Some(_) => self.fail(Trouble::Unreachable, now),
                },
                Phase::Settling { until } if now < until => return Do::Wait(until),
                Phase::Settling { .. } => self.phase = Phase::Open,
                Phase::Open => match self.flight {
                    Some(f) if now < f.due => return Do::Wait(f.due),
                    // Not answering this one question is no reason to hang up.
                    Some(f)
                        if f.sends >= 2
                            && matches!(f.ask, Ask::Capabilities | Ask::MoreCapabilities) =>
                    {
                        self.answered(f, now);
                        self.know(&[]);
                    }
                    Some(f) if f.sends >= self.timing.sends => self.fail(Trouble::Unreachable, now),
                    Some(mut f) => {
                        f.sends += 1;
                        f.due = now + self.timing.reply;
                        self.counts.resends += 1;
                        return self.send(f, unix_ms);
                    }
                    None => match self.next(now) {
                        Ok(f) => return self.send(f, unix_ms),
                        Err(Some(at)) => return Do::Wait(at),
                        Err(None) => self.drop_link(now),
                    },
                },
            }
        }
    }

    /// What to ask next, or when to look again, or (`None`) that the session
    /// is due for renewal.
    fn next(&mut self, now: Ms) -> Result<Flight, Option<Ms>> {
        // A unit that still owes an answer to something else gives that first.
        let owed = if now < self.late_until {
            Ms::from(self.late)
        } else {
            0
        };
        let due = now + self.timing.reply * (1 + owed);
        let flight = |ask, wish| {
            Ok(Flight {
                ask,
                sends: 1,
                due,
                wish,
            })
        };
        let known = self.state.filter(|(_, at)| now - at <= self.timing.base);
        if self.wish.some {
            // Built on what the unit is known to be doing; read first if that
            // is too old to trust.
            let Some((s, _)) = known else {
                return flight(Ask::Read, Wish::default());
            };
            let w = std::mem::take(&mut self.wish);
            return flight(
                Ask::Set {
                    to: w.change.apply(s.setting),
                    beep: w.change.beep,
                },
                w,
            );
        }
        let due = match self.state {
            Some((_, at)) if !self.now => {
                at + if self.watched {
                    self.timing.watched
                } else {
                    self.timing.idle
                }
            }
            _ => now,
        };
        if due <= now {
            return flight(Ask::Read, Wish::default());
        }
        if self.wonder {
            return flight(
                if self.first.is_none() {
                    Ask::Capabilities
                } else {
                    Ask::MoreCapabilities
                },
                Wish::default(),
            );
        }
        if self
            .session
            .as_ref()
            .is_some_and(|(_, since)| now - since > self.timing.session)
        {
            return Err(None);
        }
        Err(Some(due))
    }

    fn send(&mut self, f: Flight, unix_ms: u64) -> Do<'_> {
        self.flight = Some(f);
        self.counts.requests += 1;
        self.n = self.n.wrapping_add(1);
        let (session, _) = self.session.as_ref().expect("open");
        self.tx = session.seal(
            &self.vendor,
            self.unit,
            self.n,
            wire::timestamp(unix_ms),
            &f.ask,
        );
        Do::Send(wire::sent(&self.tx))
    }
}
