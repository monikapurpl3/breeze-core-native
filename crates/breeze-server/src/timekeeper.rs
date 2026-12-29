//! Does what programs and timers say, when they say it.
//!
//! One task, asleep until the next thing can fall due: the turn of a minute,
//! a timer's moment, or somebody changing either.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use breeze_unit::link::Trouble;
use breeze_unit::run::{Done, Unit};
use breeze_unit::state::Change;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};

use crate::api::{App, Reply, Topic, answer};
use crate::clock::{self, Minute, Minutes, Now};
use crate::keep;
use crate::programs::Kind;
use crate::units::Control;

/// How long a unit that is briefly gone is waited for. Nobody is there to try
/// again; and nobody expects it long after.
const INSIST: Duration = Duration::from_secs(120);

/// What it has done since the start, for whoever asks how it is doing.
#[derive(Default)]
pub struct Record {
    rounds: u64,
    last: Option<i64>,
    programs: Tally,
    timers: Tally,
    /// What each curve last told each unit. It is told again only when the
    /// curve has moved on, so that somebody who turns the temperature up by
    /// hand keeps it until then.
    told: HashMap<(String, u64), Change>,
}

#[derive(Default, Clone, Copy)]
struct Tally {
    done: u64,
    failed: u64,
}

impl Record {
    /// A program is another one now, and starts afresh.
    pub fn forget(&mut self, program: &str) {
        self.told.retain(|(p, _), _| p != program);
    }

    pub fn failures(&self) -> u64 {
        self.programs.failed + self.timers.failed
    }

    pub fn rounds(&self) -> u64 {
        self.rounds
    }
}

/// One thing to do to some units.
struct Job {
    /// For the log.
    what: String,
    units: Vec<String>,
    control: Control,
    from: From,
}

#[derive(Clone)]
enum From {
    Schedule,
    Timer,
    Curve(String),
}

impl App {
    pub async fn keep_time(self: Rc<Self>) {
        let mut news = self.news.subscribe();
        let mut minutes = Minutes::default();
        loop {
            news.borrow_and_update();
            let now = Now::read();
            let begun: Vec<Minute> = minutes.since(now).collect();
            self.clone().round(now, &begun);
            let turn = 60 - now.wall.rem_euclid(60);
            let timer = self.timers.borrow().iter().map(|t| t.at - now.unix).min();
            let next = now.unix + timer.unwrap_or(turn).clamp(1, turn);
            // The clock may be set, or this machine sleep, meanwhile. A
            // minute at most, and it is looked at again.
            let wait = (UNIX_EPOCH + Duration::from_secs(next as u64))
                .duration_since(SystemTime::now())
                .unwrap_or_default();
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                _ = news.changed() => {}
            }
        }
    }

    fn round(self: Rc<Self>, now: Now, begun: &[Minute]) {
        let mut jobs = Vec::new();
        for m in begun {
            for p in self
                .programs
                .borrow()
                .iter()
                .filter(|p| p.enabled && p.kind == Kind::Schedule)
            {
                jobs.extend(p.due(*m).map(|e| Job {
                    what: format!("schedule '{}' ({})", p.name, e.time),
                    units: p.unit_ids.clone(),
                    control: e.settings.clone(),
                    from: From::Schedule,
                }));
            }
        }
        for p in self
            .programs
            .borrow()
            .iter()
            .filter(|p| p.enabled && p.kind == Kind::Curve)
        {
            let Some(c) = &p.curve else { continue };
            let Some(t) = c.at(now.wall.div_euclid(60).rem_euclid(1440)) else {
                continue;
            };
            jobs.push(Job {
                what: format!("curve '{}' ({t})", p.name),
                units: p.unit_ids.clone(),
                control: c.control(Some(t)),
                from: From::Curve(p.id.clone()),
            });
        }
        let due: Vec<_> = self
            .timers
            .borrow()
            .iter()
            .filter(|t| t.at <= now.unix)
            .cloned()
            .collect();
        if !due.is_empty() {
            // Gone before it is done: a timer must not go off twice, and one
            // that failed must not go off hours later.
            let mut timers = self.timers.borrow_mut();
            if let Err(e) = timers.change(|all| all.retain(|t| t.at > now.unix)) {
                eprintln!("breeze-core: cannot save that a timer went off: {e}");
                timers.note(|all| all.retain(|t| t.at > now.unix));
            }
            drop(timers);
            self.tell(Topic::Timers);
        }
        for t in due {
            let what = format!("timer for {}", clock::text(t.at));
            if t.missed(now.unix) {
                println!(
                    "breeze-core: {what}: missed while the server was not running, and dropped"
                );
                continue;
            }
            jobs.push(Job {
                what,
                units: t.unit_ids,
                control: t.settings,
                from: From::Timer,
            });
        }
        for j in jobs {
            let change = match j.control.change() {
                Ok(c) => c,
                Err((_, why)) => {
                    eprintln!("breeze-core: {}: {why}", j.what);
                    continue;
                }
            };
            for (unit, live) in self.house.borrow().meant(&j.units) {
                let Some(live) = live else { continue };
                if let From::Curve(p) = &j.from {
                    let key = (p.clone(), unit.id);
                    let mut r = self.record.borrow_mut();
                    // One that is gone is told when it is back. Until then
                    // there is nothing to say about it every minute.
                    if live.now().trouble.is_some() || r.told.get(&key) == Some(&change) {
                        continue;
                    }
                    r.told.insert(key, change);
                }
                let (app, what, from) = (self.clone(), j.what.clone(), j.from.clone());
                tokio::task::spawn_local(app.carry_out(what, from, unit, live, change));
            }
        }
        let mut r = self.record.borrow_mut();
        r.rounds += 1;
        r.last = Some(now.unix);
    }

    async fn carry_out(
        self: Rc<Self>,
        what: String,
        from: From,
        unit: keep::Unit,
        live: Unit,
        change: Change,
    ) {
        let done = match from {
            // It has another chance in a minute.
            From::Curve(_) => live.change(change).await,
            _ => insist(&live, change).await,
        };
        let mut r = self.record.borrow_mut();
        let tally = match from {
            From::Timer => &mut r.timers,
            _ => &mut r.programs,
        };
        match done {
            Ok(_) => {
                tally.done += 1;
                println!("breeze-core: {what}: {}", unit.name);
            }
            Err(why) => {
                tally.failed += 1;
                eprintln!(
                    "breeze-core: {what}: {}: {}",
                    unit.name,
                    crate::units::failed(why)
                );
                if let From::Curve(p) = from {
                    r.told.remove(&(p, unit.id));
                }
            }
        }
    }

    pub fn programs_view(&self) -> Value {
        let r = self.record.borrow();
        json!({
            "running": r.rounds > 0,
            // It wakes for the minute, not every so often.
            "tick_seconds": 60,
            "runs": r.rounds,
            "done": r.programs.done,
            "errors": r.programs.failed,
            "last_run": r.last.map(clock::text),
        })
    }

    pub fn programs_status(&self) -> Reply {
        answer(200, &self.programs_view())
    }

    pub fn timers_status(&self) -> Reply {
        let r = self.record.borrow();
        let timers = self.timers.borrow();
        answer(
            200,
            &json!({
                "running": r.rounds > 0,
                "tick_seconds": 1,
                "runs": r.rounds,
                "fired": r.timers.done,
                "errors": r.timers.failed,
                "last_run": r.last.map(clock::text),
                "pending": timers.len(),
                "next_fires_at": timers.iter().map(|t| t.at).min().map(clock::text),
            }),
        )
    }
}

/// Tell a unit something, and if it is gone, again as soon as it is back.
async fn insist(unit: &Unit, change: Change) -> Result<Done, Trouble> {
    let until = Instant::now() + INSIST;
    loop {
        let why = match unit.change(change).await {
            Err(Trouble::Unreachable) if Instant::now() < until => Trouble::Unreachable,
            done => return done,
        };
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut news = unit.follow();
        let back = timeout_at(until, news.wait_for(|s| s.trouble.is_none())).await;
        if !matches!(back, Ok(Ok(_))) {
            return Err(why);
        }
    }
}
