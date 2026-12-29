//! Saying when. Every moment is the server's: it says what its own clock will
//! show, and how many seconds that is away.

use crate::Language;
use breeze_api::Timer;

/// Days since 1970 of a date in the Gregorian calendar.
fn day_number(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Year, month, day and seconds into it, of `2026-12-29T07:30:00`.
fn read(s: &str) -> Option<(i64, i64, i64, i64)> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let seconds = n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?;
    Some((n(0, 4)?, n(5, 7)?, n(8, 10)?, seconds))
}

/// `07:30`.
pub fn clock(at: &str) -> &str {
    at.get(11..16).unwrap_or(at)
}

/// "tomorrow at 07:30", "Fri 1 Jan at 07:30".
pub fn moment(l: Language, t: &Timer) -> String {
    let time = clock(&t.fires_at);
    let Some((y, m, d, s)) = read(&t.fires_at) else {
        return l.timer_when_unknown(time);
    };
    let day = day_number(y, m, d);
    // The server's today, by its own count.
    let today = (day * 86_400 + s - t.seconds_remaining).div_euclid(86_400);
    match day - today {
        0 => l.timer_when_today(time),
        1 => l.timer_when_tomorrow(time),
        _ => l.timer_when_date(
            l.timer_date(d, month(l, m), weekday(l, (day + 3).rem_euclid(7))),
            time,
        ),
    }
}

/// The same, short enough to stand on a card: `07:30`, `Fri 07:30`, and the
/// date when it is further away than a week.
pub fn soon(l: Language, t: &Timer) -> String {
    let time = clock(&t.fires_at);
    let Some((y, m, d, s)) = read(&t.fires_at) else {
        return time.into();
    };
    let day = day_number(y, m, d);
    match day - (day * 86_400 + s - t.seconds_remaining).div_euclid(86_400) {
        0 | 1 => time.into(),
        2..=6 => format!("{} {time}", weekday(l, (day + 3).rem_euclid(7))),
        _ => l.timer_day_month(d, month(l, m)),
    }
}

/// 0 is Monday.
pub fn weekday(l: Language, d: i64) -> &'static str {
    match d {
        0 => l.timer_weekday_mon(),
        1 => l.timer_weekday_tue(),
        2 => l.timer_weekday_wed(),
        3 => l.timer_weekday_thu(),
        4 => l.timer_weekday_fri(),
        5 => l.timer_weekday_sat(),
        _ => l.timer_weekday_sun(),
    }
}

fn month(l: Language, m: i64) -> &'static str {
    match m {
        1 => l.timer_month_jan(),
        2 => l.timer_month_feb(),
        3 => l.timer_month_mar(),
        4 => l.timer_month_apr(),
        5 => l.timer_month_may(),
        6 => l.timer_month_jun(),
        7 => l.timer_month_jul(),
        8 => l.timer_month_aug(),
        9 => l.timer_month_sep(),
        10 => l.timer_month_oct(),
        11 => l.timer_month_nov(),
        _ => l.timer_month_dec(),
    }
}

/// `45m`, `1h 20m`: short enough to stand on a card.
pub fn short(l: Language, seconds: i64) -> String {
    let s = seconds.max(0);
    if s < 60 {
        return l.timer_short_seconds(s);
    }
    let m = (s + 59) / 60;
    match (m / 60, m % 60) {
        (0, m) => l.timer_short_minutes(m),
        (h, 0) => l.timer_short_hours(h),
        (h, m) => l.timer_short_hours_minutes(h, m),
    }
}

/// The days of a schedule: every day, weekdays, or their names.
pub fn days(l: Language, days: &[u8]) -> String {
    match days {
        [] | [0, 1, 2, 3, 4, 5, 6] => l.program_days_every_day().into(),
        [0, 1, 2, 3, 4] => l.program_days_weekdays().into(),
        [5, 6] => l.program_days_weekends().into(),
        some => {
            let names: Vec<_> = some.iter().map(|d| weekday(l, i64::from(*d))).collect();
            names.join(l.program_days_separator())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use breeze_api::{Control, TimerKind};

    #[test]
    fn moments() {
        let t = |at: &str, left| Timer {
            id: String::new(),
            unit_ids: vec![],
            minutes: 0,
            created_at: String::new(),
            fires_at: at.into(),
            seconds_remaining: left,
            settings: Control::default(),
            label: String::new(),
            kind: TimerKind::Start,
        };
        let m = |at, left| moment(Language::En, &t(at, left));
        // From 23:00 on 29 December.
        assert_eq!(m("2026-12-29T23:15:00", 900), "today at 23:15");
        assert_eq!(m("2026-12-30T07:30:00", 30_600), "tomorrow at 07:30");
        assert_eq!(
            m("2027-01-01T07:30:00", 30_600 + 2 * 86_400),
            "Fri 1 Jan at 07:30"
        );
        assert_eq!(m("soon", 1), "at soon");
        let s = |at, left| soon(Language::En, &t(at, left));
        assert_eq!(s("2026-12-30T07:30:00", 30_600), "07:30");
        assert_eq!(s("2027-01-01T07:30:00", 30_600 + 2 * 86_400), "Fri 07:30");
        assert_eq!(s("2027-01-20T07:30:00", 30_600 + 21 * 86_400), "20 Jan");
    }

    #[test]
    fn short_and_days() {
        let s = |n| short(Language::En, n);
        assert_eq!(
            [s(-5), s(45), s(60), s(61), s(3600), s(4801)],
            ["0s", "45s", "1m", "2m", "1h", "1h 21m"]
        );
        assert_eq!(days(Language::En, &[]), "Every day");
        assert_eq!(days(Language::En, &[0, 2]), "Mon, Wed");
    }
}
