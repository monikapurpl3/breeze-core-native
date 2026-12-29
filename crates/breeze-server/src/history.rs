//! What each unit did in the last day, in memory: for drawing a graph, not a
//! record. (The record is [`crate::log`].)

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Weak;

use breeze_unit::run::Snapshot;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::clock;
use crate::units::mode_name;

const DAY: i64 = 86_400;
/// One changes a few times an hour; this is for the ones that never settle.
const MOST: usize = 2_000;

/// What is worth drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    online: bool,
    power: bool,
    mode: u8,
    target_half: u8,
    indoor: Option<i16>,
    outdoor: Option<i16>,
}

/// Every change, and when: what is between two of them did not change.
#[derive(Default)]
pub struct History(VecDeque<(i64, Seen)>);

impl History {
    fn add(&mut self, now: i64, s: Snapshot) {
        let Some(state) = s.state else { return };
        let seen = Seen {
            online: s.trouble.is_none(),
            power: state.setting.power,
            mode: state.setting.mode,
            target_half: state.setting.target_half,
            indoor: state.indoor,
            outdoor: state.outdoor,
        };
        if self.0.back().is_some_and(|(_, last)| *last == seen) {
            return;
        }
        self.0.push_back((now, seen));
        // The first one kept is from before the day began: it says how it
        // began.
        while self.0.len() > MOST || self.0.get(1).is_some_and(|(t, _)| *t < now - DAY) {
            self.0.pop_front();
        }
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn last(&self) -> Option<i64> {
        self.0.back().map(|(t, _)| *t)
    }

    pub fn view(&self) -> Vec<Value> {
        let degrees = |t: Option<i16>| t.map(|t| f64::from(t) / 10.0);
        self.0
            .iter()
            .map(|(t, s)| {
                json!({
                    "t": t,
                    "online": s.online,
                    "power_state": s.power,
                    "operational_mode": mode_name(s.mode),
                    "target_temperature": f64::from(s.target_half) / 2.0,
                    "indoor_temperature": degrees(s.indoor),
                    "outdoor_temperature": degrees(s.outdoor),
                })
            })
            .collect()
    }
}

/// Write down what a unit does, for as long as there is a unit, and somebody
/// to keep it for.
pub async fn keep(mut news: watch::Receiver<Snapshot>, into: Weak<RefCell<History>>) {
    loop {
        let now = *news.borrow_and_update();
        match into.upgrade() {
            Some(h) => h.borrow_mut().add(clock::unix(), now),
            None => return,
        }
        if news.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use breeze_unit::link::Trouble;
    use breeze_unit::state::State;

    #[test]
    fn a_day_of_changes_and_how_it_began() {
        let p = |indoor| {
            [
                0xC0,
                1,
                2 << 5 | 8,
                60,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                indoor,
                0xFF,
                0,
                0,
                0,
                0,
            ]
        };
        let on = |indoor| Snapshot {
            state: State::parse(&p(indoor)),
            trouble: None,
        };
        let mut h = History::default();
        h.add(0, Snapshot::default());
        assert!(h.is_empty(), "nothing is known yet");
        h.add(10, on(92));
        h.add(20, on(92));
        h.add(30, on(93));
        h.add(
            40,
            Snapshot {
                trouble: Some(Trouble::Unreachable),
                ..on(93)
            },
        );
        assert_eq!((h.len(), h.last()), (3, Some(40)));
        let v = h.view();
        assert_eq!(
            (&v[1]["indoor_temperature"], &v[2]["online"]),
            (&json!(21.5), &json!(false))
        );
        h.add(35 + DAY, on(94));
        assert_eq!(h.view()[0]["t"], 30, "what held when the day began");
        for t in 0..5_000 {
            h.add(DAY + 100 + t, on(90 + (t % 2) as u8));
        }
        assert_eq!(h.len(), MOST);
    }
}
