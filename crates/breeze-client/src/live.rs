//! Listening: server-sent events, as far as Breeze Core uses them.

use breeze_api::{Household, Unit};

use crate::{Error, Result, wire};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Everything, as it is now: first of all, and whenever a part of it
    /// is another one.
    Household(Box<Household>),
    /// What a unit does now.
    Unit(Unit),
    /// Some device was let in, or put out.
    Devices,
}

/// What happens, as it happens. Dropping it stops it.
pub struct Live {
    body: wire::Body,
    text: Vec<u8>,
    /// What there was before the server began to talk.
    first: Option<Household>,
}

impl Live {
    pub(crate) fn new(body: wire::Body, first: Option<Household>) -> Live {
        Live {
            body,
            text: Vec::new(),
            first,
        }
    }

    /// The next thing that happens. After an error, listen again.
    pub async fn next(&mut self) -> Result<Event> {
        if let Some(h) = self.first.take() {
            return Ok(Event::Household(Box::new(h)));
        }
        loop {
            while let Some(frame) = frame(&mut self.text) {
                if let Some(e) = read(&frame) {
                    return Ok(e);
                }
            }
            match self.body.next().await? {
                Some(bytes) => self.text.extend_from_slice(&bytes),
                None => return Err(Error::Unreachable("it stopped talking".into())),
            }
        }
    }
}

/// The first whole frame, cut off the front. They end with an empty line.
fn frame(text: &mut Vec<u8>) -> Option<Vec<u8>> {
    let end = text.windows(2).position(|w| w == b"\n\n")?;
    let mut frame: Vec<u8> = text.drain(..end + 2).collect();
    frame.truncate(end);
    Some(frame)
}

/// Comments and events that are newer than this program are nothing.
fn read(frame: &[u8]) -> Option<Event> {
    let text = std::str::from_utf8(frame).ok()?;
    let line = |name: &str| {
        let mut lines = text.lines();
        lines.find_map(|l| Some(l.strip_prefix(name)?.strip_prefix(':')?.trim_start()))
    };
    let data = line("data")?;
    match line("event") {
        Some("household") => serde_json::from_str(data).ok().map(Event::Household),
        Some("devices") => Some(Event::Devices),
        Some("state") => serde_json::from_str(data).ok().map(Event::Unit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        let mut t = b": keepalive\n\nevent: household\ndata: {\"units\":[]}\n\nevent: state\ndata: {\"id\":\"1\",\"name\":\"A\",\"ip\":\"x\"}\n\nevent: st".to_vec();
        let all: Vec<_> = std::iter::from_fn(|| frame(&mut t))
            .map(|f| read(&f))
            .collect();
        assert_eq!(all[0], None);
        assert_eq!(all[1], Some(Event::Household(Box::default())));
        assert!(matches!(&all[2], Some(Event::Unit(u)) if u.id == "1" && u.state.is_none()));
        assert_eq!((all.len(), &t[..]), (3, &b"event: st"[..]));
    }
}
