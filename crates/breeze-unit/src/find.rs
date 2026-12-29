//! Finding units on the home network: a fixed greeting to every address,
//! which any unit answers with its number, its address and its name.
//!
//! Both ways, always: a broadcast, and one packet to every address of the
//! network. A server with a firewall never sees the answers to its broadcast
//! (they match nothing it sent), and everybody answers the other kind.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout_at};

use crate::wire::Vendor;

/// The vendor's greeting, as it is.
const HELLO: [u8; 72] = [
    0x5a, 0x5a, 0x01, 0x11, 0x48, 0x00, 0x92, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7f, 0x75, 0xbd, 0x6b, 0x3e, 0x4f, 0x8b, 0x76,
    0x2e, 0x84, 0x9c, 0x6e, 0x57, 0x8d, 0x65, 0x90, 0x03, 0x6e, 0x9d, 0x43, 0x42, 0xa5, 0x0f, 0x1f,
    0x56, 0x9e, 0xb8, 0xec, 0x91, 0x8e, 0x92, 0xe5,
];
/// Some firmware listens on one of these, some on the other.
const PORTS: [u16; 2] = [6445, 20086];
/// Units answer within milliseconds; a slow Wi-Fi one within a second.
const LISTEN: Duration = Duration::from_millis(1_500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Where the answer came from, which is where the unit is, whatever it
    /// says itself.
    pub ip: Ipv4Addr,
    pub port: u16,
    pub id: u64,
    /// The unit's own Wi-Fi name, like `net_ac_19CA`.
    pub ssid: String,
    /// 0xAC for an air conditioner.
    pub kind: u8,
    /// Whether it needs a token and a key: "V3". Others are "V2".
    pub locked: bool,
}

/// One answer to the greeting.
pub fn read(from: Ipv4Addr, p: &[u8]) -> Option<Found> {
    let locked = match p {
        [0x5a, 0x5a, ..] => false,
        [0x83, 0x70, ..] => true,
        _ => return None,
    };
    // A V3 unit wraps the same answer once more.
    let p = if locked {
        p.get(8..p.len().checked_sub(16)?)?
    } else {
        p
    };
    let id = p
        .get(20..26)?
        .iter()
        .rev()
        .fold(0, |n, b| n << 8 | u64::from(*b));
    let mut body = p.get(40..p.len().checked_sub(16)?)?.to_vec();
    let body = Vendor::default().open(&mut body)?;
    let ssid =
        String::from_utf8_lossy(body.get(41..41 + usize::from(*body.get(40)?))?).into_owned();
    let kind = u8::from_str_radix(ssid.split('_').nth(1)?, 16).ok()?;
    Some(Found {
        ip: from,
        port: u16::from_le_bytes([body[4], body[5]]),
        id,
        ssid,
        kind,
        locked,
    })
}

/// Every address to greet in a network like `192.168.1.0/24`. Only private
/// networks, and none too large to be a home's.
pub fn hosts(network: &str) -> Option<Vec<Ipv4Addr>> {
    let (ip, bits) = network.split_once('/')?;
    let (ip, bits): (Ipv4Addr, u32) = (ip.trim().parse().ok()?, bits.trim().parse().ok()?);
    if !ip.is_private() || !(22..=32).contains(&bits) {
        return None;
    }
    let size = 1u32 << (32 - bits);
    let base = u32::from(ip) & !(size - 1);
    let inner = if size > 2 { 1..size - 1 } else { 0..size };
    Some(inner.map(|i| Ipv4Addr::from(base + i)).collect())
}

/// This machine's address on the home network, by asking the system which it
/// would use; nothing is sent.
pub async fn own_address() -> Option<Ipv4Addr> {
    for to in ["192.168.1.1:9", "10.0.0.1:9", "172.16.0.1:9"] {
        let s = UdpSocket::bind("0.0.0.0:0").await.ok()?;
        if s.connect(to).await.is_ok()
            && let Ok(IpAddr::V4(ip)) = s.local_addr().map(|a| a.ip())
            && ip.is_private()
        {
            return Some(ip);
        }
    }
    None
}

/// Look for units: in the network given, or in this machine's own.
pub async fn find(network: Option<&str>) -> io::Result<Vec<Found>> {
    let hosts = match network {
        Some(n) => hosts(n).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a private network of at most 1024 addresses",
            )
        })?,
        None => match own_address().await {
            Some(ip) => hosts(&format!("{ip}/24")).expect("a private address"),
            None => Vec::new(),
        },
    };
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.set_broadcast(true)?;
    let mut found = BTreeMap::new();
    let greet = async {
        // An address with nobody behind it may fail to send, which is as good
        // an answer as any.
        for port in PORTS {
            if network.is_none() {
                let _ = socket.send_to(&HELLO, (Ipv4Addr::BROADCAST, port)).await;
            }
            for (n, h) in hosts.iter().enumerate() {
                let _ = socket.send_to(&HELLO, (*h, port)).await;
                // Not all in one burst: routers drop those.
                if n % 32 == 31 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
        }
        Instant::now() + LISTEN
    };
    tokio::pin!(greet);
    let mut until = None;
    let mut buf = [0u8; 1024];
    loop {
        tokio::select! {
            end = &mut greet, if until.is_none() => until = Some(end),
            got = timeout_at(until.unwrap_or_else(|| Instant::now() + LISTEN), socket.recv_from(&mut buf)) => match got {
                Ok(Ok((n, from))) => {
                    if let IpAddr::V4(ip) = from.ip()
                        && let Some(f) = read(ip, &buf[..n])
                    {
                        found.insert(f.id, f);
                    }
                }
                // Windows reports an unreachable host here; nothing is wrong.
                Ok(Err(_)) => {}
                Err(_) if until.is_some() => return Ok(found.into_values().collect()),
                Err(_) => {}
            },
        }
    }
}
