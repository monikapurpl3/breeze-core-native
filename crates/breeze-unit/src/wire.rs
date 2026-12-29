//! The bytes: a command, in a frame, in a "V2" packet, in an encrypted V3
//! session, built and taken apart in place. No allocation: every request is
//! the same 150 bytes, and a reply is decrypted where it was received.
//!
//! ```text
//! 83 70 len 20 type | id | AES-256-CBC( 5A 5A ... AES-128-ECB(AA frame) MD5 ) | SHA-256
//! ```
//!
//! MD5, ECB and a zero IV are the vendor's, and not ours to change. They
//! protect nothing here: this is what a unit speaks on the home network.

use aes::cipher::{Array, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit, consts::U16};
use aes::{Aes128, Aes256};
use sha2::{Digest as _, Sha256};

use crate::state::Setting;

const SIGN_KEY: &[u8] = b"xhdiwjnchekd4d512chdjx5d8e4c394D2D7S";
/// MD5 of [`SIGN_KEY`] (a test says so).
const ECB_KEY: [u8; 16] = [
    0x6a, 0x92, 0xef, 0x40, 0x6b, 0xad, 0x2f, 0x03, 0x59, 0xba, 0xad, 0x99, 0x41, 0x71, 0xea, 0x6d,
];

/// Every request: 6 of header, 112 encrypted, 32 of digest.
pub const REQUEST_LEN: usize = 150;
const FRAME_LEN: usize = 48;
const V2_LEN: usize = 40 + FRAME_LEN + 16;
pub const HANDSHAKE_REQUEST: u8 = 0;
/// The largest packet taken from a unit; the largest real one is a few hundred.
pub const MAX_PACKET: usize = 2048;

type Block = Array<u8, U16>;

fn blocks(b: &mut [u8]) -> impl Iterator<Item = &mut Block> {
    b.as_chunks_mut::<16>().0.iter_mut().map(Into::into)
}

fn crc8(data: &[u8]) -> u8 {
    /// The vendor's CRC-8 is Maxim's (reflected 0x31), as a table.
    const TABLE: [u8; 256] = {
        let mut t = [0u8; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u8;
            let mut n = 0;
            while n < 8 {
                c = if c & 1 != 0 { c >> 1 ^ 0x8C } else { c >> 1 };
                n += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    data.iter().fold(0, |c, b| TABLE[usize::from(c ^ b)])
}

/// What can be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Read,
    Set {
        to: Setting,
        beep: bool,
    },
    /// The two halves of what the unit supports.
    Capabilities,
    MoreCapabilities,
}

/// The command's payload into `out`; its length.
fn command(ask: &Ask, out: &mut [u8]) -> usize {
    let bit = |on: bool, m: u8| if on { m } else { 0 };
    match ask {
        Ask::Read => {
            out[..8].copy_from_slice(&[0x41, 0x81, 0x00, 0xFF, 0x03, 0xFF, 0x00, 0x02]);
            out[20] = 0x03;
            21
        }
        Ask::Capabilities => {
            out[..3].copy_from_slice(&[0xB5, 0x01, 0x00]);
            3
        }
        Ask::MoreCapabilities => {
            out[..4].copy_from_slice(&[0xB5, 0x01, 0x01, 0x01]);
            4
        }
        Ask::Set { to: s, beep } => {
            let whole = s.target_half / 2;
            // 17-30 °C fits the low nibble; anything else (16 °C) goes in byte 18.
            let (near, far) = if (17..=30).contains(&whole) {
                (whole - 16, 0)
            } else {
                (0, whole.wrapping_sub(12) & 0x1F)
            };
            out[0] = 0x40;
            out[1] = 0x02 | bit(*beep, 0x40) | bit(s.power, 0x01);
            out[2] = near | bit(s.target_half & 1 == 1, 0x10) | s.mode << 5;
            out[3] = s.fan;
            out[4] = 0x7F;
            out[5] = 0x7F;
            out[7] = 0x30 | s.swing;
            out[8] = bit(s.follow_me, 0x80) | bit(s.turbo, 0x20);
            out[9] = bit(s.eco, 0x80) | bit(s.purifier, 0x20) | bit(s.aux_heat, 0x08);
            out[10] = bit(s.sleep, 0x01) | bit(s.turbo, 0x02) | bit(s.fahrenheit, 0x04);
            out[18] = far;
            out[19] = s.humidity & 0x7F;
            out[21] = bit(s.freeze_protection, 0x80);
            out[22] = bit(s.independent_aux_heat, 0x08);
            24
        }
    }
}

/// The vendor's timestamp: two decimal digits a byte, hundredths first.
pub fn timestamp(unix_ms: u64) -> [u8; 8] {
    let (days, s) = ((unix_ms / 86_400_000) as i64, unix_ms / 1000 % 86_400);
    // The civil date of a day count (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    [
        (unix_ms % 1000 / 10) as u8,
        (s % 60) as u8,
        (s / 60 % 60) as u8,
        (s / 3600) as u8,
        (doy - (153 * mp + 2) / 5 + 1) as u8,
        month as u8,
        (year % 100) as u8,
        (year / 100) as u8,
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Not this protocol, or damaged on the way: the connection is no use.
    Garbled,
    /// The unit refused: the token or the key is wrong.
    Refused,
}

/// How long the packet starting at `buf` is, once its header is there.
pub fn packet_len(buf: &[u8]) -> Result<Option<usize>, Fault> {
    if (buf.len() >= 2 && buf[..2] != [0x83, 0x70]) || (buf.len() >= 5 && buf[4] != 0x20) {
        return Err(Fault::Garbled);
    }
    let Some(b) = buf.get(2..6) else {
        return Ok(None);
    };
    match usize::from(u16::from_be_bytes([b[0], b[1]])) + 8 {
        n if n > MAX_PACKET => Err(Fault::Garbled),
        n => Ok(Some(n)),
    }
}

/// The request that opens a session. Returns its length in `out`.
pub fn handshake(out: &mut [u8], id: u16, token: &[u8]) -> usize {
    let n = 8 + token.len();
    out[..2].copy_from_slice(&[0x83, 0x70]);
    out[2..4].copy_from_slice(&(token.len() as u16).to_be_bytes());
    out[4..6].copy_from_slice(&[0x20, HANDSHAKE_REQUEST]);
    out[6..8].copy_from_slice(&id.to_be_bytes());
    out[8..n].copy_from_slice(token);
    n
}

/// The fixed cipher of the inner packet, its key schedule done once.
pub struct Vendor(Aes128);

impl Default for Vendor {
    fn default() -> Self {
        Vendor(Aes128::new(&ECB_KEY.into()))
    }
}

impl Vendor {
    /// Decrypt a padded message where it lies.
    pub fn open<'a>(&self, data: &'a mut [u8]) -> Option<&'a [u8]> {
        if data.is_empty() || !data.len().is_multiple_of(16) {
            return None;
        }
        for b in blocks(data) {
            self.0.decrypt_block(b);
        }
        let pad = usize::from(*data.last()?);
        (1..=16).contains(&pad).then(|| &data[..data.len() - pad])
    }
}

/// An open session's cipher.
pub struct Session(Aes256);

impl Session {
    /// From the unit's answer to [`handshake`] and the unit's own key. A
    /// digest that does not match is how a wrong key shows.
    pub fn open(key: &[u8; 32], packet: &[u8]) -> Result<Session, Fault> {
        if packet.len() < 8 || packet[5] & 0xF == 0xF {
            return Err(Fault::Refused);
        }
        let body: &[u8; 64] = packet[8..].try_into().map_err(|_| Fault::Garbled)?;
        if packet[5] & 0xF != 1 {
            return Err(Fault::Garbled);
        }
        let mut secret: [u8; 32] = body[..32].try_into().expect("32 bytes");
        cbc_open(&Aes256::new(key.into()), &mut secret);
        if Sha256::digest(secret)[..] != body[32..] {
            return Err(Fault::Refused);
        }
        for (s, k) in secret.iter_mut().zip(key) {
            *s ^= k;
        }
        Ok(Session(Aes256::new(&secret.into())))
    }

    /// Build a request. `n` numbers it at both levels.
    pub fn seal(
        &self,
        vendor: &Vendor,
        unit: u64,
        n: u16,
        time: [u8; 8],
        ask: &Ask,
    ) -> [u8; REQUEST_LEN] {
        let mut p = [0u8; REQUEST_LEN];
        let (head, rest) = p.split_at_mut(6);
        let (body, digest) = rest.split_at_mut(112);
        // The vendor's packet starts after the 2-byte id.
        let v2 = &mut body[2..2 + V2_LEN];

        // The frame, PKCS#7 padded to 48 bytes.
        let f = &mut v2[40..40 + FRAME_LEN];
        let mut len = command(ask, &mut f[10..]);
        f[10 + len] = n as u8;
        f[11 + len] = crc8(&f[10..11 + len]);
        len += 12;
        f[0] = 0xAA;
        f[1] = len as u8;
        f[2] = 0xAC;
        f[9] = if matches!(ask, Ask::Set { .. }) {
            0x02
        } else {
            0x03
        };
        f[len] = f[1..len].iter().fold(0u8, |a, b| a.wrapping_sub(*b));
        len += 1;
        let end = len / 16 * 16 + 16;
        f[len..end].fill((end - len) as u8);
        for b in blocks(&mut f[..end]) {
            vendor.0.encrypt_block(b);
        }

        let v2_len = 40 + end + 16;
        v2[..4].copy_from_slice(&[0x5A, 0x5A, 0x01, 0x11]);
        v2[4..6].copy_from_slice(&(v2_len as u16).to_le_bytes());
        v2[6] = 0x20;
        v2[12..20].copy_from_slice(&time);
        v2[20..28].copy_from_slice(&unit.to_le_bytes());
        let mut md5 = md5::Md5::new();
        md5.update(&v2[..v2_len - 16]);
        md5.update(SIGN_KEY);
        v2[v2_len - 16..v2_len].copy_from_slice(&md5.finalize());

        body[..2].copy_from_slice(&n.to_be_bytes());
        // Padded to the same length whatever was asked; the padding is
        // discarded by the unit but covered by the digest.
        let pad = 112 - 2 - v2_len;
        debug_assert!(pad < 16 || !matches!(ask, Ask::Read | Ask::Set { .. }));
        let used = 2 + v2_len + pad % 16;
        head.copy_from_slice(&[0x83, 0x70, 0, 0, 0x20, ((pad % 16) as u8) << 4 | 6]);
        head[2..4].copy_from_slice(&((used - 2 + 32) as u16).to_be_bytes());
        let mut sha = Sha256::new();
        sha.update(&*head);
        sha.update(&body[..used]);
        let sum = sha.finalize();
        cbc_seal(&self.0, &mut body[..used]);
        if used == 112 {
            digest.copy_from_slice(&sum);
        } else {
            p[6 + used..6 + used + 32].copy_from_slice(&sum);
        }
        p
    }

    /// Check and decrypt one whole packet where it lies; the command's payload.
    pub fn unseal<'a>(&self, vendor: &Vendor, packet: &'a mut [u8]) -> Result<&'a [u8], Fault> {
        use Fault::Garbled;
        match packet.get(5).ok_or(Garbled)? & 0xF {
            0x3 => {}
            0xF => return Err(Fault::Refused),
            _ => return Err(Garbled),
        }
        let pad = usize::from(packet[5] >> 4);
        let (head, rest) = packet.split_at_mut(6);
        let split = rest
            .len()
            .checked_sub(32)
            .filter(|n| n % 16 == 0 && *n >= 80)
            .ok_or(Garbled)?;
        let (body, digest) = rest.split_at_mut(split);
        cbc_open(&self.0, body);
        let mut sha = Sha256::new();
        sha.update(&*head);
        sha.update(&*body);
        if sha.finalize()[..] != *digest {
            return Err(Garbled);
        }
        let v2 = body.get_mut(2..split - pad).ok_or(Garbled)?;
        if v2.len() < 72 || v2[..2] != [0x5A, 0x5A] {
            return Err(Garbled);
        }
        let len = usize::from(u16::from_le_bytes([v2[4], v2[5]]));
        let v2 = v2
            .get_mut(..len)
            .filter(|v| v.len() >= 72 && (v.len() - 56) % 16 == 0)
            .ok_or(Garbled)?;
        let (signed, tail) = v2.split_at_mut(len - 16);
        let mut md5 = md5::Md5::new();
        md5.update(&*signed);
        md5.update(SIGN_KEY);
        if md5.finalize()[..] != *tail {
            return Err(Garbled);
        }
        let f = &mut signed[40..];
        for b in blocks(f) {
            vendor.0.decrypt_block(b);
        }
        // Some units send more than the frame says; never less.
        let len = usize::from(f[1]);
        if f[0] != 0xAA || f[2] != 0xAC || len < 11 || len >= f.len() {
            return Err(Garbled);
        }
        if f[1..=len].iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0 {
            return Err(Garbled);
        }
        Ok(&f[10..len])
    }
}

/// The bytes of a sealed request that are real: shorter commands leave the
/// end of the array unused.
pub fn sent(p: &[u8; REQUEST_LEN]) -> &[u8] {
    &p[..usize::from(u16::from_be_bytes([p[2], p[3]])) + 8]
}

fn cbc_seal(c: &Aes256, data: &mut [u8]) {
    let mut prev = [0u8; 16];
    for b in blocks(data) {
        for (x, p) in b.iter_mut().zip(prev) {
            *x ^= p;
        }
        c.encrypt_block(b);
        prev = (*b).into();
    }
}

fn cbc_open(c: &Aes256, data: &mut [u8]) {
    let mut prev = [0u8; 16];
    for b in blocks(data) {
        let cipher: [u8; 16] = (*b).into();
        c.decrypt_block(b);
        for (x, p) in b.iter_mut().zip(prev) {
            *x ^= p;
        }
        prev = cipher;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixed_key_is_the_signing_keys_md5() {
        assert_eq!(md5::Md5::digest(SIGN_KEY)[..], ECB_KEY);
    }
}
