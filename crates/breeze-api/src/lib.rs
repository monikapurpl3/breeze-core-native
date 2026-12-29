//! What Breeze Core and its clients say to each other: the shapes, and the
//! rules they keep. The server, the web UI, the app and the command line all
//! use these, so that none of them can mean something else by a word.
//!
//! The names on the wire are 4.x's.

mod control;
mod program;
mod timer;
mod unit;

pub use control::{Control, FANS, Mode, Swing, TARGETS};
pub use program::{Curve, Entry, Kind, Point, Program};
pub use timer::{Timer, TimerKind, Wish};
pub use unit::{Abilities, Device, Found, Household, State, Unit};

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

/// An enum that goes over the wire by name.
macro_rules! names {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $v:ident = $s:literal,)* } or $unknown:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vdoc])* $v,)*
            /// Something newer than this program. Shown as that, never as a
            /// guess, and never sent.
            $unknown,
        }

        impl $name {
            pub const ALL: &[$name] = &[$($name::$v),*];

            pub fn name(self) -> &'static str {
                match self {
                    $($name::$v => $s,)*
                    $name::$unknown => "UNKNOWN",
                }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.name())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
                // In capitals or not, as it always was.
                let known = Self::ALL.iter().find(|v| v.name().eq_ignore_ascii_case(&s));
                Ok(known.copied().unwrap_or($name::$unknown))
            }
        }
    };
}
pub(crate) use names;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(minutes("07:05"), Some(425));
        for bad in [
            "7:05", "24:00", "12:60", "12-30", "ab:cd", "", "é2:30", "12:3é",
        ] {
            assert_eq!(minutes(bad), None, "{bad}");
        }
    }
}
