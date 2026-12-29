//! Runs a [`Link`] on a socket: one small task per unit, no thread, no lock.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{sleep_until, timeout};

use crate::abilities::Abilities;
use crate::link::{Do, Event, Link, Ms, Ticket, Timing, Trouble};
use crate::state::{Change, Setting, State};

/// A unit on the same network answers a connection in milliseconds, or it is
/// not there.
const CONNECT: Duration = Duration::from_secs(3);

/// How to reach a unit.
pub struct Config {
    pub id: u64,
    pub at: SocketAddr,
    pub token: Vec<u8>,
    pub key: [u8; 32],
}

/// What is known about a unit now. Always there to be read, without asking it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The last state it reported, however long ago.
    pub state: Option<State>,
    /// Why it cannot be reached, while it cannot.
    pub trouble: Option<Trouble>,
}

/// What came of a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    /// What the unit was told, this change and any others that went with it.
    pub asked: Setting,
    /// What it says it is doing now.
    pub state: State,
}

type Reply = oneshot::Sender<Result<Done, Trouble>>;

enum Msg {
    Change(Change, Reply),
    Watch(bool),
}

/// A running unit. Dropping the last handle ends its task and connection.
#[derive(Clone)]
pub struct Unit {
    tx: mpsc::UnboundedSender<Msg>,
    now: watch::Receiver<Snapshot>,
    able: watch::Receiver<Option<Arc<Abilities>>>,
}

/// While this exists, the unit is read often: somebody is looking.
pub struct Watching(mpsc::UnboundedSender<Msg>);

impl Drop for Watching {
    fn drop(&mut self) {
        let _ = self.0.send(Msg::Watch(false));
    }
}

impl Unit {
    pub fn start(config: Config, timing: Timing) -> Unit {
        let (tx, rx) = mpsc::unbounded_channel();
        let (publish, now) = watch::channel(Snapshot::default());
        let (tell, able) = watch::channel(None);
        tokio::spawn(run(config, timing, rx, publish, tell));
        Unit { tx, now, able }
    }

    pub fn now(&self) -> Snapshot {
        *self.now.borrow()
    }

    /// To wait for the next change to [`Unit::now`].
    pub fn follow(&self) -> watch::Receiver<Snapshot> {
        self.now.clone()
    }

    /// What it can do: known a few seconds after it is first reached.
    pub async fn abilities(&self) -> Result<Arc<Abilities>, Trouble> {
        let mut able = self.able.clone();
        let mut now = self.now.clone();
        loop {
            if let Some(a) = able.borrow_and_update().clone() {
                return Ok(a);
            }
            if let Some(why) = now.borrow_and_update().trouble {
                return Err(why);
            }
            tokio::select! {
                r = able.changed() => r.map_err(|_| Trouble::Unreachable)?,
                r = now.changed() => r.map_err(|_| Trouble::Unreachable)?,
            }
        }
    }

    /// The same, without waiting: `None` while it is not known.
    pub fn known_abilities(&self) -> Option<Arc<Abilities>> {
        self.able.borrow().clone()
    }

    /// Change something, and wait for the unit to have answered.
    pub async fn change(&self, change: Change) -> Result<Done, Trouble> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(Msg::Change(change, tx))
            .map_err(|_| Trouble::Unreachable)?;
        rx.await.unwrap_or(Err(Trouble::Unreachable))
    }

    pub fn watching(&self) -> Watching {
        let _ = self.tx.send(Msg::Watch(true));
        Watching(self.tx.clone())
    }
}

async fn run(
    c: Config,
    timing: Timing,
    mut rx: mpsc::UnboundedReceiver<Msg>,
    publish: watch::Sender<Snapshot>,
    tell: watch::Sender<Option<Arc<Abilities>>>,
) {
    let start = Instant::now();
    let now = || start.elapsed().as_millis() as Ms;
    let mut link = Link::new(c.id, c.token, c.key, timing);
    link.wonder();
    let mut stream: Option<TcpStream> = None;
    let mut waiting: Vec<(Ticket, Reply)> = Vec::new();
    let mut watchers = 0usize;
    let mut buf = [0u8; 1024];
    loop {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let until = match link.poll(now(), unix) {
            Do::Wait(t) => Some(t),
            Do::Connect => {
                match timeout(CONNECT, TcpStream::connect(c.at)).await {
                    Ok(Ok(s)) => {
                        let _ = s.set_nodelay(true);
                        stream = Some(s);
                        link.connected();
                    }
                    _ => link.closed(now()),
                }
                None
            }
            Do::Send(bytes) => {
                let sent = match &mut stream {
                    Some(s) => matches!(timeout(CONNECT, s.write_all(bytes)).await, Ok(Ok(()))),
                    None => false,
                };
                if !sent {
                    stream = None;
                    link.closed(now());
                }
                None
            }
            Do::Close => {
                stream = None;
                link.closed(now());
                None
            }
        };
        while let Some(event) = link.event() {
            let mut end = |upto, how: Result<Done, Trouble>| {
                waiting.retain_mut(|(t, reply)| {
                    if *t > upto {
                        return true;
                    }
                    let _ = std::mem::replace(reply, oneshot::channel().0).send(how);
                    false
                });
            };
            match event {
                Event::State(s) => {
                    publish.send_if_modified(|p| {
                        let new = Snapshot {
                            state: Some(s),
                            trouble: None,
                        };
                        std::mem::replace(p, new) != new
                    });
                }
                Event::Done(t, asked) => {
                    if let Some((state, _)) = link.state() {
                        end(t, Ok(Done { asked, state }));
                    }
                }
                Event::Failed(t, why) => end(t, Err(why)),
                Event::Lost(why) => publish.send_modify(|p| p.trouble = Some(why)),
                Event::Abilities(a) => drop(tell.send_replace(Some(Arc::new(a)))),
                Event::Found => {}
            }
        }
        let Some(until) = until else { continue };
        // "Never" would overflow the clock; an hour is as good.
        let until = start + Duration::from_millis(until.min(now() + 3_600_000));
        let read = async {
            match &mut stream {
                Some(s) => s.read(&mut buf).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            got = read => match got {
                Ok(n) if n > 0 => link.received(&buf[..n], now()),
                _ => {
                    stream = None;
                    link.closed(now());
                }
            },
            () = sleep_until(until.into()) => {}
            msg = rx.recv() => match msg {
                Some(Msg::Change(change, reply)) => waiting.push((link.change(change, now()), reply)),
                Some(Msg::Watch(on)) => {
                    watchers = if on { watchers + 1 } else { watchers.saturating_sub(1) };
                    link.watch(watchers > 0, now());
                }
                None => return,
            },
        }
    }
}
