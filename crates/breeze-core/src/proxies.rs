//! Whose word is believed about who is asking: a proxy on this machine, and
//! those `BREEZE_PROXY` names, for a proxy in another container or on another
//! machine. They may also speak to us without encryption.

use std::net::IpAddr;

#[derive(Clone, Default, Debug)]
pub struct Proxies(Vec<(IpAddr, u8)>);

impl Proxies {
    /// Addresses and networks, separated by commas.
    pub fn parse(s: &str) -> Result<Proxies, String> {
        let one = |w: &str| {
            let (ip, bits) = w.split_once('/').unwrap_or((w, ""));
            let ip: IpAddr = ip.parse().ok()?;
            let all = if ip.is_ipv4() { 32 } else { 128 };
            let bits = match bits {
                "" => all,
                b => b.parse().ok()?,
            };
            // 0 would be everybody, and then anybody can say they are at home.
            (1..=all).contains(&bits).then_some((ip, bits))
        };
        let words = s.split(',').map(str::trim).filter(|w| !w.is_empty());
        let all: Result<_, _> = words
            .map(|w| one(w).ok_or(format!("{w:?} is not an address or a network")))
            .collect();
        all.map(Proxies)
    }

    pub fn knows(&self, ip: IpAddr) -> bool {
        ip.is_loopback() || self.0.iter().any(|(net, bits)| within(ip, *net, *bits))
    }
}

fn within(ip: IpAddr, net: IpAddr, bits: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            (u32::from(a) ^ u32::from(b)).leading_zeros() >= u32::from(bits)
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            (u128::from(a) ^ u128::from(b)).leading_zeros() >= u32::from(bits)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_those_that_were_named() {
        let p = Proxies::parse("192.168.1.5, 172.18.0.0/16,fd00::/8").unwrap();
        for (ip, is) in [
            ("127.0.0.1", true),
            ("::1", true),
            ("192.168.1.5", true),
            ("192.168.1.6", false),
            ("172.18.255.9", true),
            ("172.19.0.1", false),
            ("fd12::1", true),
            ("fe80::1", false),
        ] {
            assert_eq!(p.knows(ip.parse().unwrap()), is, "{ip}");
        }
        assert!(!Proxies::parse("").unwrap().knows([192, 168, 1, 5].into()));
        for bad in ["proxy", "0.0.0.0/0", "10.0.0.0/33", "10.0.0.0/x", "::/0"] {
            assert!(Proxies::parse(bad).is_err(), "{bad}");
        }
    }
}
