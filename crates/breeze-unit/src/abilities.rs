//! What a unit says it can do, so that nobody is offered a button that does
//! nothing: firmware ignores what it does not have without a word.
//!
//! The answer is a list of `[id, id, length, value...]`. What a value means
//! depends on the id, and is usually "which set of features", not yes or no;
//! the tables are msmart's, the only source there is for them.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Abilities {
    pub cool: bool,
    pub heat: bool,
    pub dry: bool,
    pub auto: bool,
    pub swing_horizontal: bool,
    pub swing_vertical: bool,
    /// Silent, low, medium, high and auto.
    pub fan: [bool; 5],
    /// Any percentage, not only the named steps.
    pub fan_any: bool,
    pub eco: bool,
    pub turbo: bool,
    pub freeze_protection: bool,
    pub display: bool,
    pub humidity: bool,
    /// The lowest and highest setpoint of any mode, in half degrees.
    pub range_half: (u8, u8),
    /// Ids nobody has put a name to, to be seen rather than swallowed.
    pub unknown: Vec<u16>,
}

/// Ids that are understood but change nothing here.
const KNOWN: [u16; 24] = [
    0x0009, 0x000A, 0x0018, 0x0030, 0x0032, 0x0033, 0x0039, 0x0040, 0x0042, 0x0043, 0x004B, 0x0059,
    0x0067, 0x0093, 0x0094, 0x00CD, 0x0216, 0x0217, 0x0219, 0x021E, 0x0222, 0x022C, 0x0225, 0x0210,
];

/// The records of one answer, and what follows them. Stops at the first that
/// does not fit: half a list is of more use than an error.
fn records(p: &[u8]) -> (Vec<(u16, &[u8])>, &[u8]) {
    let mut out = Vec::new();
    let Some((&[_, count], mut rest)) = p.split_first_chunk::<2>() else {
        return (out, &[]);
    };
    for _ in 0..count {
        let Some((&[a, b, n], r)) = rest.split_first_chunk::<3>() else {
            break;
        };
        let Some((value, r)) = r.split_at_checked(n.into()) else {
            break;
        };
        if !value.is_empty() {
            out.push((u16::from_le_bytes([a, b]), value));
        }
        rest = r;
    }
    (out, rest)
}

/// Whether the first answer says there is a second.
pub fn more(first: &[u8]) -> bool {
    let (_, rest) = records(first);
    rest.len() > 1 && rest[rest.len() - 2] != 0
}

impl Abilities {
    /// From both answers; the second may be empty.
    pub fn read(first: &[u8], second: &[u8]) -> Abilities {
        let mut a = Abilities::default();
        let mut said_fan = false;
        let mut limits: [Option<u8>; 6] = [None; 6];
        for p in [first, second] {
            // Within one answer a later record replaces an earlier one; the
            // second answer only adds to the first.
            let list = records(p).0;
            for (i, (id, v)) in list.iter().enumerate() {
                let last = !list[i + 1..].iter().any(|(j, _)| j == id);
                let is = |set: &[u8]| last && set.contains(&v[0]);
                match id {
                    0x0214 => {
                        a.heat |= is(&[1, 2, 4, 6, 7, 9, 10, 11, 12, 13]);
                        a.cool |= is(&[0, 1, 3, 4, 5, 6, 7, 8, 9, 11, 13, 14, 15]);
                        a.dry |= is(&[0, 1, 5, 6, 9, 11, 13, 14, 15]);
                        a.auto |= is(&[0, 1, 2, 7, 8, 9, 13, 14]);
                    }
                    0x0215 => {
                        a.swing_horizontal |= is(&[1, 3]);
                        a.swing_vertical |= is(&[0, 1]);
                    }
                    0x0210 => {
                        said_fan = true;
                        let named: [&[u8]; 5] = [
                            &[6, 9],
                            &[3, 4, 5, 6, 7, 9],
                            &[5, 6, 7],
                            &[3, 4, 5, 6, 7, 9],
                            &[4, 5, 6, 9],
                        ];
                        for (f, set) in a.fan.iter_mut().zip(named) {
                            *f |= is(set);
                        }
                        a.fan_any |= is(&[1]);
                    }
                    0x0212 => a.eco |= is(&[1, 2]),
                    0x021A => a.turbo |= is(&[0, 1, 3]),
                    0x0213 => a.freeze_protection |= is(&[1]),
                    0x0224 => a.display |= is(&[1, 2, 100]),
                    0x021F => a.humidity |= is(&[2, 3]),
                    _ if KNOWN.contains(id) => {}
                    _ => a.unknown.push(*id),
                }
            }
            if let Some((_, v)) = list
                .iter()
                .rev()
                .find(|(id, v)| *id == 0x0225 && v.len() >= 6)
                && limits[0].is_none()
            {
                limits = std::array::from_fn(|i| Some(v[i]));
            }
        }
        if a.fan_any {
            a.fan = [true; 5];
        } else if !said_fan {
            // It said nothing about its fan, which is not "it has none".
            a.fan = [false, true, true, true, true];
        }
        let of = |from: usize, or: u8| (0..3).map(move |i| limits[2 * i + from].unwrap_or(or));
        a.range_half = (
            of(0, 32).min().expect("three"),
            of(1, 60).max().expect("three"),
        );
        a.unknown.sort_unstable();
        a.unknown.dedup();
        a
    }
}
