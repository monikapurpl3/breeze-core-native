//! What survives a restart: five small JSON files, each written whole and
//! swapped in, so that a power cut leaves the old one or the new one.
//!
//! They live in a folder of v5's own. 4.x's files are read once, on the first
//! start ([`crate::import`]), and never written, so going back to 4.x is just
//! installing it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// One file and what is in it. Reading it costs nothing; changing it writes
/// it first, and only then believes it.
pub struct Kept<T> {
    path: PathBuf,
    value: T,
}

impl<T> std::ops::Deref for Kept<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T: Serialize + DeserializeOwned + Clone + Default> Kept<T> {
    /// The file, or the default if there is none. One that cannot be read is
    /// an error, never "none": starting over would lose what is in it.
    pub fn open(dir: &Path, name: &str) -> io::Result<Kept<T>> {
        let path = dir.join(name);
        let value = match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {e}", path.display()),
                )
            })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => T::default(),
            Err(e) => return Err(io::Error::new(e.kind(), format!("{}: {e}", path.display()))),
        };
        Ok(Kept { path, value })
    }

    /// Change it, on disk first: if that fails, nothing has changed.
    pub fn change<R>(&mut self, f: impl FnOnce(&mut T) -> R) -> io::Result<R> {
        let mut new = self.value.clone();
        let r = f(&mut new);
        self.write(&new)?;
        self.value = new;
        Ok(r)
    }

    /// Change it without writing, for what may be lost in a crash (when a
    /// device was last seen). The next [`Kept::change`] writes it too.
    pub fn note(&mut self, f: impl FnOnce(&mut T)) {
        f(&mut self.value);
    }

    pub fn save(&self) -> io::Result<()> {
        self.write(&self.value)
    }

    fn write(&self, value: &T) -> io::Result<()> {
        let mut text = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
        text.push(b'\n');
        let new = self.path.with_extension("new");
        write_private(&new, &text)?;
        fs::rename(&new, &self.path)?;
        // The name, too, has to reach the disk.
        #[cfg(unix)]
        if let Some(dir) = self.path.parent() {
            File::open(dir)?.sync_all()?;
        }
        Ok(())
    }
}

/// A file only its owner can read, from its first moment on.
pub fn write_private(path: &Path, text: &[u8]) -> io::Result<()> {
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f: File = o.open(path)?;
    // Written by root for a service that is not (the command line under
    // sudo): it belongs to whoever the folder belongs to.
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, fchown};
        if let Some(dir) = path.parent().and_then(|d| fs::metadata(d).ok())
            && f.metadata()?.uid() != dir.uid()
        {
            fchown(&f, Some(dir.uid()), Some(dir.gid()))?;
        }
    }
    f.write_all(text)?;
    f.sync_all()
}

/// Who this server is.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Server {
    /// Both seeds of its identity, hex.
    pub identity: String,
    pub api_key: String,
    /// When v5 first started here, in Unix seconds: old logins may upgrade
    /// themselves for 30 days from then.
    pub since: u64,
    /// Its certificate's key, PEM. The app pins it, so it outlives the
    /// certificate.
    #[serde(default)]
    pub tls_key: String,
    #[serde(default)]
    pub tls_cert: String,
    /// What that certificate says, to know when to make a new one.
    #[serde(default)]
    pub tls_names: Vec<String>,
    #[serde(default)]
    pub tls_until: u64,
    /// Where it listens, for the command line on the same machine.
    #[serde(default)]
    pub at: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub id: u64,
    pub name: String,
    pub ip: std::net::IpAddr,
    #[serde(default = "midea")]
    pub port: u16,
    /// Hex. Absent until somebody supplies them, and then the unit is only a
    /// name.
    pub token: Option<String>,
    pub key: Option<String>,
}

pub fn midea() -> u16 {
    6444
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Devices {
    pub devices: Vec<Device>,
    /// 4.x's, for as long as they may still do something.
    #[serde(default)]
    pub old: Vec<OldDevice>,
}

/// A paired device. Its keys are public ones: there is no secret in here.
#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    /// Hex of its [`breeze_login::keys::Id`].
    pub id: String,
    pub label: String,
    /// Both public keys, base64.
    pub public: String,
    pub created: u64,
    pub seen: Option<u64>,
    /// The version of the login it upgraded from, if it did.
    #[serde(default)]
    pub was: Option<u8>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct OldDevice {
    pub id: String,
    pub label: String,
    /// 1: a bearer token, kept as its SHA-256. 2: an Ed25519 key.
    pub version: u8,
    pub token_hash: Option<String>,
    pub public_key: Option<String>,
    pub created: u64,
    pub expires: Option<u64>,
    pub seen: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_that_cannot_be_written_did_not_happen() {
        let dir = crate::testing::Folder::new();
        let mut k: Kept<Vec<u32>> = Kept::open(&dir, "x.json").unwrap();
        k.change(|v| v.push(1)).unwrap();
        assert_eq!(*Kept::<Vec<u32>>::open(&dir, "x.json").unwrap(), [1]);
        // Something else sits where the new file must go.
        fs::create_dir(dir.join("x.new")).unwrap();
        assert!(k.change(|v| v.push(2)).is_err());
        assert_eq!(*k, [1]);
        assert_eq!(*Kept::<Vec<u32>>::open(&dir, "x.json").unwrap(), [1]);
    }

    #[test]
    fn a_damaged_file_is_not_an_empty_one() {
        let dir = crate::testing::Folder::new();
        fs::write(dir.join("x.json"), "[1, 2").unwrap();
        assert!(Kept::<Vec<u32>>::open(&dir, "x.json").is_err());
    }
}
