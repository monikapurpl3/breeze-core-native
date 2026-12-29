//! The wall clock of this machine, and what falls due as it moves.
//!
//! Programs say "07:00" and mean the clock on the wall. That clock is not a
//! steady one: it skips an hour in spring and repeats one in autumn, a small
//! computer sets it right only some time after starting, and a laptop sleeps
//! through some of it. All of that is dealt with here, once.

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDateTime, TimeZone as _};

/// A moment missed by no more than this still happens: enough for a restart
/// or an upgrade, not so much that a unit comes on in an empty house hours
/// after it was meant to.
pub const GRACE: i64 = 15 * 60;

/// Seconds since 1970, of the world and of the clock on the wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub unix: i64,
    pub wall: i64,
}

impl Now {
    pub fn read() -> Now {
        let unix = unix();
        Now {
            unix,
            wall: unix + offset(unix),
        }
    }
}

pub fn unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// How far the wall clock here is ahead of the world's at some moment.
pub fn offset(unix: i64) -> i64 {
    Local
        .timestamp_opt(unix, 0)
        .single()
        .map_or(0, |t| i64::from(t.offset().local_minus_utc()))
}

/// `2026-12-29T07:30:00`, on the wall clock.
pub fn text(unix: i64) -> String {
    spelled(unix + offset(unix), "%Y-%m-%dT%H:%M:%S")
}

pub fn spelled(wall: i64, how: &str) -> String {
    DateTime::from_timestamp(wall, 0)
        .unwrap_or_default()
        .format(how)
        .to_string()
}

/// The wall time in a text like that.
pub fn read(text: &str) -> Option<i64> {
    let t = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S").ok()?;
    Some(t.and_utc().timestamp())
}

/// When the wall clock shows, or showed, a given time. The first time, if it
/// does so twice; and if it skips it, as much later as it skips.
pub fn moment(wall: i64) -> i64 {
    moment_by(wall, offset)
}

fn moment_by(wall: i64, offset: impl Fn(i64) -> i64) -> i64 {
    let day = 86_400;
    let (before, after) = (offset(wall - day), offset(wall + day));
    let early = wall - before;
    if offset(early) == before || offset(wall - after) != after {
        return early;
    }
    wall - after
}

/// Minutes past midnight in `HH:MM`, all five characters of it.
pub fn minutes(hhmm: &str) -> Option<i64> {
    let b = hhmm.as_bytes();
    let digits = |i: usize| -> Option<i64> {
        (b[i].is_ascii_digit() && b[i + 1].is_ascii_digit())
            .then(|| i64::from((b[i] - b'0') * 10 + (b[i + 1] - b'0')))
    };
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    let (h, m) = (digits(0)?, digits(3)?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// A minute on the wall clock, counted from 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Minute(pub i64);

impl Minute {
    pub fn of_day(self) -> i64 {
        self.0.rem_euclid(1440)
    }

    /// 0 is Monday.
    pub fn weekday(self) -> u8 {
        (self.0.div_euclid(1440) + 3).rem_euclid(7) as u8
    }
}

/// Hands out every minute of the wall clock, once.
#[derive(Default)]
pub struct Minutes {
    seen: Option<Now>,
}

impl Minutes {
    /// The minutes that have begun since the last call. The first call only
    /// gives the one it is made in.
    pub fn since(&mut self, now: Now) -> impl Iterator<Item = Minute> + use<> {
        let this = now.wall.div_euclid(60);
        let mut from = this - 1;
        let mut wall = now.wall;
        if let Some(seen) = self.seen {
            let passed = now.unix - seen.unix;
            if (-GRACE..=GRACE).contains(&passed) {
                // Also over a skipped hour: what was meant to happen in it
                // happens at its end.
                from = seen.wall.div_euclid(60);
                // An hour is being repeated, or the clock was a little fast.
                // Those minutes have had their turn.
                wall = wall.max(seen.wall);
            } else if passed > GRACE {
                from = this - GRACE / 60;
            }
            // Far back: the clock was wrong, and is right now.
        }
        // While an hour repeats, `unix` moves on and `wall` stands still.
        self.seen = Some(Now {
            unix: now.unix,
            wall,
        });
        (from + 1..=this).map(Minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3600;

    /// Central Europe in 2026: an hour ahead, two from 29 March, 01:00 UTC,
    /// to 25 October, 01:00 UTC.
    fn zagreb(unix: i64) -> i64 {
        let (spring, autumn) = (1_774_746_000, 1_792_890_000);
        if (spring..autumn).contains(&unix) {
            2 * H
        } else {
            H
        }
    }

    fn at(unix: i64) -> Now {
        Now {
            unix,
            wall: unix + zagreb(unix),
        }
    }

    fn wall(text: &str) -> i64 {
        read(text).unwrap()
    }

    #[test]
    fn moments() {
        let m = |t: &str| moment_by(wall(t), zagreb);
        assert_eq!(m("2026-01-10T07:00:00"), wall("2026-01-10T06:00:00"));
        assert_eq!(m("2026-07-10T07:00:00"), wall("2026-07-10T05:00:00"));
        // The same day as the change, on both sides of it.
        assert_eq!(m("2026-03-29T01:30:00"), wall("2026-03-29T00:30:00"));
        assert_eq!(m("2026-03-29T07:00:00"), wall("2026-03-29T05:00:00"));
        // Skipped: 02:30 is 03:30 that day.
        assert_eq!(m("2026-03-29T02:30:00"), wall("2026-03-29T01:30:00"));
        // Twice: the first.
        assert_eq!(m("2026-10-25T02:30:00"), wall("2026-10-25T00:30:00"));
        assert_eq!(m("2026-10-25T03:30:00"), wall("2026-10-25T02:30:00"));
    }

    /// Every minute from one moment to another, as somebody looking every
    /// `step` seconds gets them.
    fn walk(from: i64, to: i64, step: i64) -> Vec<String> {
        let mut m = Minutes::default();
        let mut all = Vec::new();
        for t in (from..=to).step_by(step as usize) {
            all.extend(m.since(at(t)).map(|m| spelled(m.0 * 60, "%H:%M")));
        }
        all
    }

    #[test]
    fn every_minute_once() {
        let t = wall("2026-06-01T10:00:00");
        for step in [1, 7, 60, 61, 300, 900] {
            let got = walk(t, t + 3600, step);
            let mut once = got.clone();
            once.dedup();
            assert_eq!(got, once, "{step}");
            assert_eq!(got.len(), 1 + (3600 / step * step / 60) as usize, "{step}");
        }
    }

    #[test]
    fn a_skipped_hour_happens_at_its_end_and_a_repeated_one_once() {
        let t = wall("2026-03-29T00:58:00");
        let got = walk(t, t + 240, 20);
        assert_eq!(&got[..2], ["01:58", "01:59"]);
        assert_eq!(got.len(), 2 + 60 + 3);
        assert!(got.iter().any(|m| m == "02:30"));
        let t = wall("2026-10-25T00:00:00");
        let got = walk(t, t + 3 * H, 20);
        for m in ["02:00", "02:30", "02:59", "03:00", "03:30"] {
            assert_eq!(got.iter().filter(|g| *g == m).count(), 1, "{m}");
        }
    }

    #[test]
    fn a_long_sleep_and_a_clock_set_right() {
        let t = wall("2026-06-01T10:00:00");
        let mut m = Minutes::default();
        assert_eq!(m.since(at(t)).count(), 1);
        // Asleep for three hours: the last quarter of one, not all.
        assert_eq!(m.since(at(t + 3 * H)).count(), 15);
        // It was two hours fast. Nothing twice at once, and no two hours of
        // nothing either.
        assert_eq!(m.since(at(t + H)).count(), 1);
        assert_eq!(m.since(at(t + H + 60)).count(), 1);
        // Three seconds fast, at the turn of a minute.
        assert_eq!(m.since(at(t + H + 120)).count(), 1);
        assert_eq!(m.since(at(t + H + 117)).count(), 0);
        assert_eq!(m.since(at(t + H + 121)).count(), 0);
        assert_eq!(m.since(at(t + H + 180)).count(), 1);
    }

    #[test]
    fn days_and_times() {
        let day = |t: &str| Minute(wall(t).div_euclid(60));
        assert_eq!(day("2026-12-28T07:05:00").weekday(), 0);
        assert_eq!(day("2027-01-03T23:59:00").weekday(), 6);
        assert_eq!(day("2026-12-28T07:05:00").of_day(), 425);
        assert_eq!(minutes("07:05"), Some(425));
        for bad in [
            "7:05", "24:00", "12:60", "12-30", "ab:cd", "", "é2:30", "12:3é",
        ] {
            assert_eq!(minutes(bad), None, "{bad}");
        }
    }
}
