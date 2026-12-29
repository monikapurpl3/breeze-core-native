//! `units`, and `control`: a unit's name, and then what is wanted of it, in
//! the order one thinks in. What somebody does not care about is `none`, or
//! not there at the end. As in 4.x, so that what people have written down
//! goes on working.

use breeze_api::{Control, FANS, Mode, Swing, TARGETS, Unit, Wish};
use breeze_words::program::scene;
use breeze_words::unit::refusal;
use breeze_words::{Language, when};

use super::own::{ours, text};
use super::{Args, Said};
use crate::start::Settings;

const USAGE: &str = "\
breeze-core control 'NAME' [TYPE] [TEMPERATURE] [FLAPS] [FAN] [EXTRA] [TIMER]

  TYPE         cool, heat, dry, auto, fan, on, off
  TEMPERATURE  16 to 30, half degrees too
  FLAPS        both, horizontal, vertical, off
  FAN          silent, low, medium, high, max, auto
  EXTRA        eco, turbo, no-eco, no-turbo; eco+turbo for two of them
  TIMER        switch off after 15m, 90m, 2h: anywhere on the line

Leave out what should stay as it is, or write none in its place. The beginning
of a name is enough.

  breeze-core control kitchen cool 25.5 both auto turbo 15m
  breeze-core control 'living room' heat 21
  breeze-core control bedroom off
  breeze-core control bedroom 30m";

/// What it does, or is set to, in a line.
pub fn describe(u: &Unit) -> String {
    let Some(s) = &u.state else {
        let why = u.error.as_deref().unwrap_or("nothing heard from it yet");
        return format!("not there: {why}");
    };
    let set = scene(
        Language::En,
        false,
        &Control {
            operational_mode: Some(s.operational_mode),
            target_temperature: Some(s.target_temperature),
            fan_speed: Some(s.fan_speed.into()),
            swing_mode: Some(s.swing_mode),
            eco: Some(s.eco),
            turbo: Some(s.turbo),
            ..Control::default()
        },
    );
    let room = |t: Option<f64>, at: &str| {
        let t = t.filter(|t| (-50.0..=80.0).contains(t))?;
        Some(format!("{} {at}", Language::En.degrees(t, false)))
    };
    // Also what is off says what it will do when it is on.
    let begin = match (u.online, s.power_state) {
        (false, _) => "not there now; was set to ",
        (_, true) => "on, ",
        (_, false) => "off, set to ",
    };
    let inside = room(s.indoor_temperature, "inside");
    let outside = room(s.outdoor_temperature, "outside");
    let rooms: Vec<_> = inside.into_iter().chain(outside).collect();
    let rooms = match rooms.is_empty() {
        true => String::new(),
        false => format!("; {}", rooms.join(", ")),
    };
    format!("{begin}{set}{rooms}")
}

pub async fn units(s: &Settings) -> Said<()> {
    let all = ours(s).await?.units().await.map_err(text)?;
    if all.is_empty() {
        println!("No units yet. To find them: breeze-core pair");
    }
    let wide = all
        .iter()
        .map(|u| u.name.chars().count())
        .max()
        .unwrap_or(0);
    for u in &all {
        println!("{:wide$}  {}", u.name, describe(u));
    }
    Ok(())
}

pub async fn control(s: &Settings, a: &Args) -> Said<()> {
    let Some(name) = a.words.get(1).filter(|_| !a.has("help")) else {
        println!("{USAGE}");
        return Ok(());
    };
    let (wish, minutes) = read(&a.words[2..])?;
    if wish == Control::default() && minutes.is_none() {
        return Err(format!("nothing to do for {name}\n\n{USAGE}"));
    }
    let c = ours(s).await?;
    let all = c.units().await.map_err(text)?;
    let u = which(&all, name)?;
    if wish != Control::default() {
        let u = c.control(&u.id, &wish).await.map_err(text)?;
        println!("{}: {}", u.name, describe(&u));
        if let Some(s) = u.state.as_ref().filter(|s| !s.not_applied.is_empty()) {
            println!("{}: {}", u.name, refusal(Language::En, s, &s.not_applied));
        }
    }
    if minutes.is_some() {
        let w = Wish {
            unit_ids: vec![u.id.clone()],
            minutes,
            ..Wish::default()
        };
        let t = c.set_timer(&w).await.map_err(text)?;
        println!("{}: off at {}", u.name, when::clock(&t.fires_at));
    }
    Ok(())
}

/// By its id, its name, or the beginning of it: exactly one, or none. The
/// wrong room is no guess to make.
fn which<'a>(all: &'a [Unit], wanted: &str) -> Said<&'a Unit> {
    let w = wanted.trim().to_lowercase();
    let is = |f: &dyn Fn(&str) -> bool| -> Vec<&Unit> {
        all.iter().filter(|u| f(&u.name.to_lowercase())).collect()
    };
    if let Some(u) = all.iter().find(|u| u.id == wanted.trim()) {
        return Ok(u);
    }
    let mut like = is(&|n| n == w);
    if like.is_empty() {
        like = is(&|n| n.starts_with(&w));
    }
    let names = |some: &[&Unit]| {
        let n: Vec<_> = some.iter().map(|u| &u.name[..]).collect();
        n.join(", ")
    };
    match &like[..] {
        [one] => Ok(one),
        [] => Err(format!(
            "no unit is called {wanted:?}. There are: {}",
            names(&all.iter().collect::<Vec<_>>())
        )),
        some => Err(format!("{wanted:?} may be any of these: {}", names(some))),
    }
}

/// Everything after the name.
fn read(words: &[String]) -> Said<(Control, Option<u32>)> {
    let mut c = Control::default();
    let mut minutes = None;
    let mut place = 0;
    for w in words {
        let w = &w.to_lowercase()[..];
        if let Some(m) = duration(w) {
            if minutes.replace(m).is_some() {
                return Err("two timers on one line".into());
            }
            continue;
        }
        place += 1;
        if matches!(w, "none" | "-" | "" | "same" | "keep") {
            continue;
        }
        match place {
            1 => kind(&mut c, w)?,
            2 => c.target_temperature = Some(degrees(w)?),
            3 => c.swing_mode = Some(flaps(w)?),
            4 => c.fan_speed = Some(fan(w)?),
            5 => extra(&mut c, w)?,
            _ => return Err(format!("{w:?} is one too many")),
        }
    }
    Ok((c, minutes))
}

fn kind(c: &mut Control, w: &str) -> Said<()> {
    let mode = match w {
        "on" | "off" => {
            c.power_state = Some(w == "on");
            return Ok(());
        }
        "cool" | "cooling" => Mode::Cool,
        "heat" | "heating" => Mode::Heat,
        "dry" | "dehumidify" => Mode::Dry,
        "auto" => Mode::Auto,
        "fan" | "fan_only" | "fanonly" | "ventilate" => Mode::FanOnly,
        _ => {
            return Err(format!(
                "{w:?} is not cool, heat, dry, auto, fan, on or off"
            ));
        }
    };
    // Whoever says how it should run wants it to run.
    (c.power_state, c.operational_mode) = (Some(true), Some(mode));
    Ok(())
}

fn degrees(w: &str) -> Said<f64> {
    let t: f64 = w
        .trim_end_matches(['c', '°'])
        .replace(',', ".")
        .parse()
        .map_err(|_| format!("{w:?} is not a temperature"))?;
    match TARGETS.contains(&t) && (t * 2.0).fract() == 0.0 {
        true => Ok(t),
        false => Err(format!("{t} is not from 16 to 30 in halves")),
    }
}

fn flaps(w: &str) -> Said<Swing> {
    Ok(match w {
        "both" | "all" => Swing::Both,
        "horizontal" | "h" | "lr" | "leftright" => Swing::Horizontal,
        "vertical" | "v" | "ud" | "updown" => Swing::Vertical,
        "off" | "still" | "fixed" => Swing::Off,
        _ => return Err(format!("{w:?} is not both, horizontal, vertical or off")),
    })
}

fn fan(w: &str) -> Said<i64> {
    Ok(match w {
        "silent" | "quiet" => 20,
        "low" | "l" => 40,
        "medium" | "med" | "m" => 60,
        "high" | "h" => 80,
        "max" | "full" => 100,
        "auto" | "a" => 102,
        _ => {
            let n = w.trim_end_matches('%').parse().ok();
            let n = n.filter(|n: &u8| FANS.contains(n));
            n.ok_or(format!(
                "{w:?} is not silent, low, medium, high, max or auto"
            ))?
            .into()
        }
    })
}

fn extra(c: &mut Control, w: &str) -> Said<()> {
    for one in w.split(['+', ',']).map(str::trim).filter(|o| !o.is_empty()) {
        match one {
            "turbo" | "boost" => c.turbo = Some(true),
            "eco" | "saving" => c.eco = Some(true),
            "noturbo" | "no-turbo" => c.turbo = Some(false),
            "noeco" | "no-eco" => c.eco = Some(false),
            _ => return Err(format!("{one:?} is not eco, turbo, no-eco or no-turbo")),
        }
    }
    Ok(())
}

/// `15m`, `2h`. A number alone is a temperature.
fn duration(w: &str) -> Option<u32> {
    let (n, unit) = w.split_at(w.find(|c: char| !c.is_ascii_digit())?);
    let n: u32 = n.parse().ok()?;
    match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => Some(n),
        "h" | "hr" | "hrs" | "hour" | "hours" => n.checked_mul(60),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use breeze_api::State;

    fn said(s: &str) -> Said<(Control, Option<u32>)> {
        let words: Vec<_> = s.split_whitespace().map(String::from).collect();
        read(&words)
    }

    /// The examples 4.x was specified by.
    #[test]
    fn the_old_sentences() {
        let (c, m) = said("cool 25.5 both auto turbo 15m").unwrap();
        let want = Control {
            power_state: Some(true),
            operational_mode: Some(Mode::Cool),
            target_temperature: Some(25.5),
            swing_mode: Some(Swing::Both),
            fan_speed: Some(102),
            turbo: Some(true),
            ..Control::default()
        };
        assert_eq!((c, m), (want, Some(15)));
        let (c, m) = said("DRY 26 vertical high 25m").unwrap();
        assert_eq!(
            (c.operational_mode, c.fan_speed, m),
            (Some(Mode::Dry), Some(80), Some(25))
        );
        assert_eq!(said("off").unwrap(), (Control::power(false), None));
        assert_eq!(
            said("none none none none none 30m").unwrap(),
            (Control::default(), Some(30))
        );
        let (c, _) = said("- - - - no-eco+turbo").unwrap();
        assert_eq!(
            (c.eco, c.turbo, c.power_state),
            (Some(false), Some(true), None)
        );
        assert_eq!(said("2h").unwrap().1, Some(120));
        assert_eq!(said("heat 21,5").unwrap().0.target_temperature, Some(21.5));
        for bad in [
            "warm",
            "cool 31",
            "cool 24.3",
            "cool 24 up",
            "cool 24 off 33",
            "cool 24 off low fast",
            "15m 30m",
            "cool 24 off low eco x",
        ] {
            assert!(said(bad).is_err(), "{bad}");
        }
    }

    fn unit(name: &str, state: Option<State>) -> Unit {
        Unit {
            id: name.len().to_string(),
            name: name.into(),
            ip: String::new(),
            online: true,
            error: None,
            state,
        }
    }

    #[test]
    fn exactly_one_room() {
        let all = [
            unit("Living room", None),
            unit("Library", None),
            unit("Attic", None),
        ];
        assert_eq!(which(&all, "att").unwrap().name, "Attic");
        assert_eq!(which(&all, "LIVING ROOM").unwrap().name, "Living room");
        assert_eq!(which(&all, "7").unwrap().name, "Library");
        assert!(
            which(&all, "li")
                .unwrap_err()
                .contains("Living room, Library")
        );
        assert!(which(&all, "cellar").unwrap_err().contains("Attic"));
    }

    #[test]
    fn a_unit_in_a_line() {
        let s = State {
            power_state: false,
            operational_mode: Mode::Heat,
            target_temperature: 21.5,
            indoor_temperature: Some(19.0),
            outdoor_temperature: Some(255.0),
            fan_speed: 102,
            swing_mode: Swing::Vertical,
            eco: true,
            turbo: false,
            not_applied: vec![],
        };
        assert_eq!(
            describe(&unit("A", Some(s))),
            "off, set to heat, 21.5°, fan auto, flaps vertical, Eco; 19.0° inside"
        );
        assert_eq!(
            describe(&unit("A", None)),
            "not there: nothing heard from it yet"
        );
    }
}
