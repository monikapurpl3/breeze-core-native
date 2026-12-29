//! An identity: an Ed25519 key and an ML-DSA-65 key that only ever act
//! together.

use ed25519_dalek::Signer as _;
use getrandom::SysRng;
use ml_dsa::{ExpandedSigningKey, MlDsa65};
use zeroize::Zeroizing;

use crate::{Hash, hash, random};

const ED_PUBLIC: usize = 32;
const ML_PUBLIC: usize = 1952;
const ED_SIGNATURE: usize = 64;
const ML_SIGNATURE: usize = 3309;

/// Both public keys, Ed25519's first.
pub const PUBLIC_LEN: usize = ED_PUBLIC + ML_PUBLIC;
/// Both signatures, Ed25519's first.
pub const SIGNATURE_LEN: usize = ED_SIGNATURE + ML_SIGNATURE;
/// What an identity is kept as: both seeds.
pub const SEED_LEN: usize = 64;

/// ML-DSA's own context, so that a signature made here is good for nothing
/// else that uses the same algorithm.
const CONTEXT: &[u8] = b"Breeze Core v3";

/// Who somebody is, in 32 bytes: the hash of both public keys.
pub type Id = [u8; 32];

pub struct Identity {
    ed: ed25519_dalek::SigningKey,
    ml: Box<ExpandedSigningKey<MlDsa65>>,
    seed: Zeroizing<[u8; SEED_LEN]>,
    public: Public,
}

/// The public half. Anyone may have it.
#[derive(Clone)]
pub struct Public {
    ed: ed25519_dalek::VerifyingKey,
    ml: Box<ml_dsa::VerifyingKey<MlDsa65>>,
    bytes: Box<[u8; PUBLIC_LEN]>,
    id: Id,
}

impl Identity {
    /// A new one, that nobody had before.
    pub fn new() -> Identity {
        Identity::from_seed(&Zeroizing::new(random()))
    }

    pub fn from_seed(seed: &[u8; SEED_LEN]) -> Identity {
        let (a, b) = seed.split_first_chunk::<32>().expect("64 bytes");
        let ed = ed25519_dalek::SigningKey::from_bytes(a);
        let ml = Box::new(ExpandedSigningKey::<MlDsa65>::from_seed(
            b.try_into().expect("32 bytes"),
        ));
        let mut bytes = Box::new([0u8; PUBLIC_LEN]);
        bytes[..ED_PUBLIC].copy_from_slice(ed.verifying_key().as_bytes());
        bytes[ED_PUBLIC..].copy_from_slice(&ml.verifying_key().encode());
        let public = Public::from_bytes(&bytes[..]).expect("a key just made");
        Identity {
            ed,
            ml,
            seed: Zeroizing::new(*seed),
            public,
        }
    }

    /// To keep, somewhere only its owner can read.
    pub fn seed(&self) -> &[u8; SEED_LEN] {
        &self.seed
    }

    pub fn public(&self) -> &Public {
        &self.public
    }

    /// Sign, with both keys. `role` says what is being signed: a signature
    /// for one role is no good in another.
    pub fn sign(&self, role: &str, what: &Hash) -> Box<[u8; SIGNATURE_LEN]> {
        let m = self.public.message(role, what);
        let mut out = Box::new([0u8; SIGNATURE_LEN]);
        out[..ED_SIGNATURE].copy_from_slice(&self.ed.sign(&m).to_bytes());
        // With fresh randomness in it, as FIPS 204 prefers: a signature that
        // repeats exactly is easier to attack from the side.
        let ml = self
            .ml
            .sign_randomized(&m, CONTEXT, &mut SysRng)
            .expect("the system's random source");
        out[ED_SIGNATURE..].copy_from_slice(&ml.encode());
        out
    }
}

/// A server's word that a certificate's key is its own. Whoever knows the
/// server from pairing can then tell its certificate from that of somebody in
/// between, who has every right to a certificate, but not to this.
impl Identity {
    pub fn vouch(&self, certificate_key: &[u8]) -> Box<[u8; SIGNATURE_LEN]> {
        self.sign("certificate", &hash("certificate", &[certificate_key]))
    }
}

impl Default for Identity {
    fn default() -> Self {
        Identity::new()
    }
}

impl Public {
    pub fn from_bytes(b: &[u8]) -> Option<Public> {
        let bytes: Box<[u8; PUBLIC_LEN]> = Box::new(b.try_into().ok()?);
        let (ed, ml) = bytes.split_first_chunk::<ED_PUBLIC>()?;
        let ed = ed25519_dalek::VerifyingKey::from_bytes(ed)
            .ok()
            .filter(|k| !k.is_weak())?;
        let ml = Box::new(ml_dsa::VerifyingKey::<MlDsa65>::decode(ml.try_into().ok()?));
        let id = hash("identity", &[&bytes[..]])[..32]
            .try_into()
            .expect("32 bytes");
        Some(Public { ed, ml, bytes, id })
    }

    pub fn as_bytes(&self) -> &[u8; PUBLIC_LEN] {
        &self.bytes
    }

    pub fn id(&self) -> Id {
        self.id
    }

    /// What both keys sign. It names the pair of keys, so that neither half
    /// of one identity's signature can be moved into another's.
    fn message(&self, role: &str, what: &Hash) -> Hash {
        hash("signature", &[role.as_bytes(), &self.id, what])
    }

    /// Whether **both** signatures are good.
    pub fn verify(&self, role: &str, what: &Hash, signature: &[u8]) -> bool {
        let Ok(signature) = <&[u8; SIGNATURE_LEN]>::try_from(signature) else {
            return false;
        };
        let (ed, ml) = signature
            .split_first_chunk::<ED_SIGNATURE>()
            .expect("longer than that");
        let m = self.message(role, what);
        let ed = self
            .ed
            .verify_strict(&m, &ed25519_dalek::Signature::from_bytes(ed))
            .is_ok();
        let ml = ml_dsa::Signature::<MlDsa65>::try_from(ml)
            .is_ok_and(|s| self.ml.verify_with_context(&m, CONTEXT, &s));
        ed && ml
    }
}

impl Public {
    pub fn vouched(&self, certificate_key: &[u8], signature: &[u8]) -> bool {
        self.verify(
            "certificate",
            &hash("certificate", &[certificate_key]),
            signature,
        )
    }
}

impl PartialEq for Public {
    fn eq(&self, other: &Public) -> bool {
        self.bytes == other.bytes
    }
}
impl Eq for Public {}

impl std::fmt::Debug for Public {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Public({:02x?})", &self.id[..4])
    }
}
