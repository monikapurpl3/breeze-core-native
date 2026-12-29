//! `backup` and `restore`: everything a server keeps, in one file, encrypted
//! with a passphrase. Both work on the files and not through the server, so
//! that one that does not start any more can still be helped.
//!
//! The file is 4.4.0's, which goes on being opened:
//!
//! ```text
//!   0   8  "BREEZEBK"
//!   8   1  format, 1
//!   9   1  1: Argon2id
//!  10  12  its memory in KiB, passes and lanes, little-endian
//!  22  16  salt
//!  38  12  nonce
//!  50      AES-256-GCM, with those 50 bytes as its associated data
//! ```
//!
//! What is inside says whose files they are: `breeze_core_backup` 1 is a 4.x
//! server's, 2 is ours.

use std::io;
use std::path::{Path, PathBuf};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use breeze_api::Program;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zeroize::Zeroizing;

use super::{Args, Said, secret, sure};
use crate::clock;
use crate::keep::{Devices, Kept, Server, Unit, write_private};
use crate::start::{Settings, take_over};
use crate::timers::Timer;

const MAGIC: &[u8; 8] = b"BREEZEBK";
const HEAD: usize = 50;
/// OWASP's least: slow enough for whoever guesses, and little enough for a
/// small machine to open what a large one made.
const COST: [u32; 3] = [19 * 1024, 2, 1];
/// What a file may ask for. It is data, and may ask for anything.
const MOST: [u32; 3] = [1024 * 1024, 64, 16];
/// It is all that stands between whoever has the file and every key in it.
const LEAST: usize = 10;

fn key(passphrase: &str, salt: &[u8], [memory, passes, lanes]: [u32; 3]) -> Option<LessSafeKey> {
    let p = argon2::Params::new(memory, passes, lanes, Some(32)).ok()?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, p);
    let mut k = Zeroizing::new([0u8; 32]);
    a.hash_password_into(passphrase.as_bytes(), salt, &mut k[..])
        .ok()?;
    Some(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &k[..]).ok()?,
    ))
}

fn seal(
    inside: &[u8],
    passphrase: &str,
    cost: [u32; 3],
    salt: [u8; 16],
    nonce: [u8; 12],
) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend([1, 1]);
    out.extend(cost.iter().flat_map(|c| c.to_le_bytes()));
    out.extend(salt);
    out.extend(nonce);
    let k = key(passphrase, &salt, cost).expect("our own cost");
    let mut body = inside.to_vec();
    k.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(&out),
        &mut body,
    )
    .expect("small enough");
    out.extend(body);
    out
}

fn open(file: &[u8], passphrase: &str) -> Said<Zeroizing<Vec<u8>>> {
    if !file.starts_with(MAGIC) {
        return Err("this is no Breeze Core backup".into());
    }
    if file.len() < HEAD + 16 {
        return Err("this backup is cut short".into());
    }
    let (head, body) = file.split_at(HEAD);
    if head[8..10] != [1, 1] {
        return Err("a newer Breeze Core made this backup; restore it with that".into());
    }
    let n = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().expect("four"));
    let cost = [n(10), n(14), n(18)];
    if cost.iter().zip(MOST).any(|(c, m)| *c > m) {
        return Err("this backup asks for more memory or time than is sane".into());
    }
    let k = key(passphrase, &head[22..38], cost).ok_or("this backup makes no sense")?;
    let nonce = Nonce::try_assume_unique_for_key(&head[38..50]).expect("twelve");
    let mut b = Zeroizing::new(body.to_vec());
    // It cannot be said which of the two it is, and that is meant so.
    let len = k
        .open_in_place(nonce, Aad::from(head), &mut b)
        .map_err(|_| "the passphrase is wrong, or the file is not as it was")?
        .len();
    b.truncate(len);
    Ok(b)
}

#[derive(Serialize, Deserialize)]
struct Inside {
    breeze_core_backup: u32,
    created_at: String,
    created_by: String,
    hostname: Option<String>,
    /// Each file as text, as it was, by its name without `.json`.
    files: Map<String, Value>,
}

/// What a file must be to be worth anything, and what is in it.
type Look = fn(&str) -> serde_json::Result<String>;

fn many<T: DeserializeOwned>(t: &str, what: &str) -> serde_json::Result<String> {
    let n = serde_json::from_str::<Vec<T>>(t)?.len();
    Ok(format!("{n} {what}{}", if n == 1 { "" } else { "s" }))
}

const FILES: [(&str, Look); 5] = [
    ("server", |t| {
        serde_json::from_str::<Server>(t)
            .map(|_| "who the server is, and the household's key".into())
    }),
    ("units", |t| many::<Unit>(t, "unit")),
    ("devices", |t| {
        let d: Devices = serde_json::from_str(t)?;
        Ok(format!(
            "{} devices that may come in",
            d.devices.len() + d.old.len()
        ))
    }),
    ("programs", |t| many::<Program>(t, "program")),
    ("timers", |t| many::<Timer>(t, "timer")),
];

pub fn backup(s: &Settings, a: &Args) -> Said<()> {
    // Says what to do if it may not be read, or is not there.
    super::own::here(s)?;
    let mut files = Map::new();
    let mut held = Vec::new();
    for (name, look) in FILES {
        let path = s.home.join(format!("{name}.json"));
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        held.push(look(&text).map_err(|e| format!("{}: {e}", path.display()))?);
        files.insert(name.into(), text.into());
    }
    let from_input = a.has("passphrase-stdin");
    let pass = secret(
        "A passphrase for the backup (it is not shown): ",
        from_input,
    )?;
    if pass.chars().count() < LEAST {
        return Err(format!(
            "at least {LEAST} characters: it is all that protects the keys in there. A few unrelated words make a good one"
        ));
    }
    if !from_input && *secret("Once more: ", false)? != *pass {
        return Err("those were not the same".into());
    }
    let host = hostname::get().ok().and_then(|h| h.into_string().ok());
    let now = clock::text(clock::unix());
    let inside = Inside {
        breeze_core_backup: 2,
        created_at: now.clone(),
        created_by: concat!("breeze-core ", env!("CARGO_PKG_VERSION")).into(),
        hostname: host.clone(),
        files,
    };
    let text = Zeroizing::new(serde_json::to_vec(&inside).expect("our own types"));
    let (mut salt, mut nonce) = ([0; 16], [0; 12]);
    getrandom::fill(&mut salt).map_err(super::own::text)?;
    getrandom::fill(&mut nonce).map_err(super::own::text)?;
    let file = seal(&text, &pass, COST, salt, nonce);

    let to = match a.words.get(1).map(|w| &w[..]).or(a.value("out")) {
        Some(p) => put(p.into(), &file)?,
        None => {
            let tidy = |s: &str| s.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
            let host = tidy(host.as_deref().unwrap_or("server"));
            let when = now.replace([':', '-'], "").replace('T', "-");
            let name = format!("breeze-core-{host}-{when}.breeze-backup");
            // Here, or, where nobody may write, at home.
            put(name.clone().into(), &file).or_else(|e| {
                let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
                put(PathBuf::from(home.ok_or(e)?).join(name), &file)
            })?
        }
    };
    println!("{}: {}.", to.display(), held.join(", "));
    println!("Without the passphrase nobody can open it, you neither. To put it back:");
    println!("  breeze-core restore {}", to.display());
    Ok(())
}

fn put(path: PathBuf, file: &[u8]) -> Said<PathBuf> {
    match write_private(&path, file) {
        Ok(()) => Ok(path),
        Err(e) => Err(format!("cannot write {}: {e}", path.display())),
    }
}

pub fn restore(s: &Settings, a: &Args) -> Said<()> {
    let name = a.word("restore FILE")?;
    let file = std::fs::read(name).map_err(|e| format!("{name}: {e}"))?;
    if !file.starts_with(MAGIC) {
        return Err(format!("{name} is no Breeze Core backup"));
    }
    let pass = secret(
        "Its passphrase (it is not shown): ",
        a.has("passphrase-stdin"),
    )?;
    let text = open(&file, &pass)?;
    let inside: Inside =
        serde_json::from_slice(&text).map_err(|e| format!("it is open, but: {e}"))?;
    println!(
        "Made {} on {} by {}.",
        inside.created_at.replace('T', " "),
        inside.hostname.as_deref().unwrap_or("a server"),
        inside.created_by
    );
    if running(s) && !a.has("force") {
        return Err("the server is running, and would write its own files over these. Stop it first (systemctl stop breeze-core)".into());
    }
    let ask = || {
        a.has("yes")
            || sure(&format!(
                "Put this in {}, in place of what is there?",
                s.home.display()
            ))
    };
    match inside.breeze_core_backup {
        2 => {
            // All of it is looked at before any of it is written.
            let mut new = Vec::new();
            for (name, look) in FILES {
                if let Some(t) = inside.files.get(name).and_then(Value::as_str) {
                    println!("  {}", look(t).map_err(|e| format!("{name}: {e}"))?);
                    new.push((name, t));
                }
            }
            if !ask() {
                return Err("nothing was changed".into());
            }
            aside(&s.home)?;
            for (name, t) in new {
                let to = s.home.join(format!("{name}.json"));
                write_private(&to, t.as_bytes()).map_err(|e| format!("{}: {e}", to.display()))?;
            }
        }
        1 => {
            println!("It is a 4.x server's: it is taken over as if this were its first start.");
            if !ask() {
                return Err("nothing was changed".into());
            }
            aside(&s.home)?;
            four(&s.home, &inside.files).map_err(super::own::text)?;
        }
        _ => return Err("a newer Breeze Core made this; restore it with that".into()),
    }
    println!("Done. Start the server again: systemctl start breeze-core");
    Ok(())
}

/// What is there now goes aside, and not away.
fn aside(home: &Path) -> Said<()> {
    let say = |e: io::Error| format!("{}: {e}", home.display());
    std::fs::create_dir_all(home).map_err(say)?;
    for (name, _) in FILES {
        let is = home.join(format!("{name}.json"));
        match std::fs::rename(&is, home.join(format!("{name}.before-restore"))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(say(e)),
            _ => {}
        }
    }
    Ok(())
}

/// 4.x's files, by way of a folder of their own.
fn four(home: &Path, files: &Map<String, Value>) -> io::Result<()> {
    let from = home.join("from-4.x");
    std::fs::create_dir_all(&from)?;
    for (name, t) in files {
        if let Some(t) = t
            .as_str()
            .filter(|_| ["config", "devices", "programs", "timers"].contains(&&name[..]))
        {
            write_private(&from.join(format!("{name}.json")), t.as_bytes())?;
        }
    }
    let taken = take_over(home, &from);
    std::fs::remove_dir_all(&from)?;
    taken
}

fn running(s: &Settings) -> bool {
    let known = Kept::<Server>::open(&s.home, "server.json");
    let at = known.ok().and_then(|k| k.at.parse().ok()).unwrap_or(s.at);
    let mut at: std::net::SocketAddr = at;
    if at.ip().is_unspecified() {
        at.set_ip([127, 0, 0, 1].into());
    }
    std::net::TcpStream::connect_timeout(&at, std::time::Duration::from_secs(1)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: [u32; 3] = [64, 1, 1];

    /// What argon2-cffi and OpenSSL made of the same: if this fails, every
    /// backup there is has become unreadable, and it is not the test that is
    /// wrong.
    #[test]
    fn the_format_does_not_drift() {
        let f = seal(b"{}", "correct horse battery", FAST, [7; 16], [9; 12]);
        assert_eq!(
            breeze_login::hex(&f),
            "425245455a45424b01014000000001000000010000000707070707070707070707070707070709090909090909090909090\
             9819d6e0ad30c871a96fb9452b85bd2a4b43c"
        );
        assert_eq!(open(&f, "correct horse battery").unwrap()[..], *b"{}");
    }

    #[test]
    fn nothing_but_the_right_one_opens() {
        let f = seal(b"secret", "a good passphrase", FAST, [1; 16], [2; 12]);
        assert!(open(&f, "another passphrase").is_err());
        // Also not with a header that asks for less, or a byte changed.
        for i in 0..f.len() {
            let mut g = f.clone();
            g[i] ^= 1;
            // Not the one that would only make it take a minute.
            if !(11..=13).contains(&i) {
                assert!(open(&g, "a good passphrase").is_err(), "byte {i}");
            }
        }
        assert!(open(&f[..60], "a good passphrase").is_err());
        let mut greedy = f.clone();
        greedy[13] = 0xFF;
        assert!(
            open(&greedy, "a good passphrase")
                .unwrap_err()
                .contains("sane")
        );
    }
}
