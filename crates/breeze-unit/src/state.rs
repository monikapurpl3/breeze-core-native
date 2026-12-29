//! What a unit reports, and what can be asked of it.
//!
//! Small `Copy` integers throughout: temperatures are tenths of a degree (the
//! setpoint, half degrees), so equality is exact and nothing here allocates.

/// The part of the state a control command restates. A unit has no notion of
/// "only the fan": every command carries all of this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting {
    pub power: bool,
    /// The three mode bits as they are on the wire, so that a mode no released
    /// firmware documents is echoed back rather than replaced by a guess.
    pub mode: u8,
    /// Half degrees: 43 is 21.5 °C.
    pub target_half: u8,
    pub fan: u8,
    /// The four flap bits as they are on the wire.
    pub swing: u8,
    pub eco: bool,
    pub turbo: bool,
    pub sleep: bool,
    pub fahrenheit: bool,
    pub purifier: bool,
    pub aux_heat: bool,
    pub independent_aux_heat: bool,
    pub follow_me: bool,
    pub freeze_protection: bool,
    pub humidity: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub setting: Setting,
    /// Tenths of a degree; `None` where the unit has no such sensor.
    pub indoor: Option<i16>,
    pub outdoor: Option<i16>,
    pub filter_alert: bool,
    pub display_on: bool,
    pub error: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Auto = 1,
    Cool = 2,
    Dry = 3,
    Heat = 4,
    FanOnly = 5,
}

/// HORIZONTAL is 0x3 and VERTICAL is 0xC, not the other way round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Swing {
    Off = 0x0,
    Horizontal = 0x3,
    Vertical = 0xC,
    Both = 0xF,
}

/// A wish: only what is `Some` changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Change {
    pub power: Option<bool>,
    pub mode: Option<Mode>,
    pub target_half: Option<u8>,
    pub fan: Option<u8>,
    pub swing: Option<Swing>,
    pub eco: Option<bool>,
    pub turbo: Option<bool>,
    pub sleep: Option<bool>,
    pub freeze_protection: Option<bool>,
    /// Whether the unit chirps. Silent unless asked for.
    pub beep: bool,
}

impl Change {
    /// Lay a later wish over this one: what it names wins, the rest stays.
    pub fn merge(&mut self, later: Change) {
        macro_rules! over { ($($f:ident)*) => { $( if later.$f.is_some() { self.$f = later.$f; } )* } }
        over!(power mode target_half fan swing eco turbo sleep freeze_protection);
        self.beep |= later.beep;
    }

    pub fn apply(&self, mut s: Setting) -> Setting {
        macro_rules! set { ($($f:ident)*) => { $( if let Some(v) = self.$f { s.$f = v; } )* } }
        set!(power target_half fan eco turbo sleep freeze_protection);
        if let Some(m) = self.mode {
            s.mode = m as u8;
        }
        if let Some(w) = self.swing {
            s.swing = w as u8;
        }
        s
    }
}

/// A temperature byte and its extra digit, in tenths. `0xFF` is "no sensor".
/// In Celsius a non-zero digit replaces the fraction; in Fahrenheit it only
/// ever means a half.
fn tenths(raw: u8, digit: u8, fahrenheit: bool) -> Option<i16> {
    if raw == 0xFF {
        return None;
    }
    let t = (i16::from(raw) - 50) * 5;
    let whole = t / 10 * 10;
    let sign = if t < 0 { -1 } else { 1 };
    Some(match digit {
        d if !fahrenheit && d != 0 => whole + sign * i16::from(d),
        5.. => whole + sign * 5,
        _ => t,
    })
}

impl State {
    /// The payload of a `0xC0` report, or `None` if it is something else.
    pub fn parse(p: &[u8]) -> Option<State> {
        if p.len() < 17 || p[0] != 0xC0 {
            return None;
        }
        let bit = |i: usize, m: u8| p[i] & m != 0;
        // Byte 13 repeats the setpoint with another bias on some firmware, and
        // then it is the one that survives the unit's own remote.
        let whole = match p[13] & 0x1F {
            0 => (p[2] & 0xF) + 16,
            alt => alt + 12,
        };
        let fahrenheit = bit(10, 0x04);
        Some(State {
            setting: Setting {
                power: bit(1, 0x01),
                mode: p[2] >> 5,
                target_half: whole * 2 + u8::from(bit(2, 0x10)),
                fan: p[3] & 0x7F,
                swing: p[7] & 0xF,
                eco: bit(9, 0x10),
                turbo: bit(8, 0x20) || bit(10, 0x02),
                sleep: bit(10, 0x01),
                fahrenheit,
                purifier: bit(9, 0x20),
                aux_heat: bit(9, 0x08),
                independent_aux_heat: bit(8, 0x40),
                follow_me: bit(8, 0x80),
                freeze_protection: p.get(21).is_some_and(|b| b & 0x80 != 0),
                humidity: p.get(19).map_or(40, |b| b & 0x7F),
            },
            indoor: tenths(p[11], p[15] & 0xF, fahrenheit),
            outdoor: tenths(p[12], p[15] >> 4, fahrenheit),
            filter_alert: bit(13, 0x20),
            display_on: p[14] != 0x70,
            error: p[16],
        })
    }
}
