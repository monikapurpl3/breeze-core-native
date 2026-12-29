//! What a screen shows of a unit: what the server says, with what somebody
//! just asked for on top, until it is done.
//!
//! A unit takes three quarters of a second for a change. The screen must not
//! wait for that, nor jump back when something else is heard meanwhile; and
//! ten taps on "+" are one change, not ten.

use breeze_api::{Control, State, Unit};

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// As the server last said.
    pub unit: Unit,
    /// Asked for, and not answered yet: shown as if it were done.
    wanted: Control,
    /// The part of that which has not been sent.
    waiting: Control,
    /// Whether an answer is due.
    busy: bool,
    /// What the unit did not do of the last change.
    pub refused: Vec<String>,
    /// Why the last change did not get through.
    pub failed: Option<String>,
}

impl Card {
    pub fn new(unit: Unit) -> Card {
        Card {
            unit,
            wanted: Control::default(),
            waiting: Control::default(),
            busy: false,
            refused: Vec::new(),
            failed: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// What to show. `None` while nothing is known of it.
    pub fn state(&self) -> Option<State> {
        let mut s = self.unit.state.clone()?;
        let w = &self.wanted;
        macro_rules! over { ($($f:ident)*) => { $( if let Some(v) = w.$f { s.$f = v; } )* } }
        over!(power_state operational_mode target_temperature swing_mode eco turbo);
        if let Some(f) = w.fan_speed {
            s.fan_speed = f as u8;
        }
        Some(s)
    }

    /// Somebody wants something. What to send for it now; if an answer is
    /// due, nothing yet: [`Card::answered`] gives it then.
    #[must_use]
    pub fn ask(&mut self, c: &Control) -> Option<Control> {
        self.wanted.merge(c);
        self.waiting.merge(c);
        self.refused.clear();
        self.failed = None;
        self.next()
    }

    fn next(&mut self) -> Option<Control> {
        if self.busy || self.waiting == Control::default() {
            return None;
        }
        self.busy = true;
        Some(std::mem::take(&mut self.waiting))
    }

    /// The server says what the unit does. One that is gone keeps showing
    /// what it did last.
    pub fn heard(&mut self, u: Unit) {
        let last = self.unit.state.take();
        self.unit = u;
        if let Some(s) = &mut self.unit.state {
            s.not_applied.clear();
        } else {
            self.unit.state = last;
        }
    }

    /// The answer to what was sent, and what to send next.
    #[must_use]
    pub fn answered(&mut self, r: Result<Unit, String>) -> Option<Control> {
        self.busy = false;
        match r {
            Ok(u) => {
                let refused = u.state.as_ref().map(|s| s.not_applied.clone());
                self.refused = refused.unwrap_or_default();
                self.wanted = self.waiting.clone();
                self.heard(u);
                self.next()
            }
            Err(why) => {
                // What is waiting would fail as well, seconds later, when
                // nobody expects anything any more.
                self.wanted = Control::default();
                self.waiting = Control::default();
                self.failed = Some(why);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use breeze_api::{Mode, Swing};

    fn unit(target: f64) -> Unit {
        let state = State {
            power_state: true,
            operational_mode: Mode::Cool,
            target_temperature: target,
            indoor_temperature: Some(27.0),
            outdoor_temperature: None,
            fan_speed: 102,
            swing_mode: Swing::Off,
            eco: false,
            turbo: false,
            not_applied: vec![],
        };
        Unit {
            id: "1".into(),
            name: "A".into(),
            ip: "x".into(),
            online: true,
            error: None,
            state: Some(state),
        }
    }

    fn to(t: f64) -> Control {
        Control {
            target_temperature: Some(t),
            ..Control::default()
        }
    }

    fn target(c: &Card) -> f64 {
        c.state().unwrap().target_temperature
    }

    #[test]
    fn many_taps_are_two_changes_and_never_jump_back() {
        let mut c = Card::new(unit(24.0));
        assert_eq!(c.ask(&to(23.5)), Some(to(23.5)));
        for t in [23.0, 22.5, 22.0] {
            assert_eq!(c.ask(&to(t)), None);
            assert_eq!(target(&c), t);
        }
        // Heard while it is under way: the room, yes; the old target, no.
        let mut warm = unit(24.0);
        warm.state.as_mut().unwrap().indoor_temperature = Some(26.5);
        c.heard(warm);
        assert_eq!(
            (target(&c), c.state().unwrap().indoor_temperature),
            (22.0, Some(26.5))
        );
        assert_eq!(c.answered(Ok(unit(23.5))), Some(to(22.0)), "only the last");
        assert_eq!((target(&c), c.is_busy()), (22.0, true));
        assert_eq!(c.answered(Ok(unit(22.0))), None);
        assert_eq!((target(&c), c.is_busy()), (22.0, false));
        // Then somebody uses the remote.
        c.heard(unit(18.0));
        assert_eq!(target(&c), 18.0);
    }

    #[test]
    fn a_refusal_and_a_failure_show_the_truth() {
        let mut c = Card::new(unit(24.0));
        let eco = Control {
            eco: Some(true),
            ..Control::default()
        };
        assert!(c.ask(&eco).is_some());
        assert!(c.state().unwrap().eco);
        let mut no = unit(24.0);
        no.state.as_mut().unwrap().not_applied = vec!["eco".into()];
        assert_eq!(c.answered(Ok(no)), None);
        assert_eq!(
            (c.state().unwrap().eco, &c.refused[..]),
            (false, &["eco".to_string()][..])
        );
        assert!(c.ask(&to(20.0)).is_some());
        assert!(c.refused.is_empty());
        assert_eq!(c.ask(&to(19.0)), None);
        assert_eq!(c.answered(Err("gone".into())), None);
        assert_eq!((target(&c), c.failed.as_deref()), (24.0, Some("gone")));
    }

    #[test]
    fn one_that_is_gone_shows_what_it_did() {
        let mut c = Card::new(unit(24.0));
        c.heard(Unit {
            online: false,
            state: None,
            ..unit(0.0)
        });
        assert_eq!((c.unit.online, target(&c)), (false, 24.0));
    }
}
