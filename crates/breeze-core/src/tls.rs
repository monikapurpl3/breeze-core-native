//! TLS 1.3 with a post-quantum key exchange and nothing older.
//!
//! The certificate is the server's own, on P-384. Its key is made once and
//! kept: apps pin the key, so a renewed certificate, or one with a new
//! address in it, is still the same server to them.

use std::io;
use std::net::IpAddr;
use std::sync::Arc;

use rcgen::{CertificateParams, DnType, KeyPair, PKCS_ECDSA_P384_SHA384, date_time_ymd};
use rustls::ServerConfig;
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

use crate::keep::{Kept, Server};

const DAY: u64 = 86_400;
/// Renewed on a start within the last of these.
const LIFE_DAYS: u64 = 730;
const RENEW_DAYS: u64 = 90;

/// What the certificate should be good for: this machine's names and
/// addresses, and whatever else the administrator says it is called.
pub fn names(own: Option<IpAddr>, more: &str) -> Vec<String> {
    let host = hostname::get().ok().and_then(|h| h.into_string().ok());
    let mut all: Vec<String> = ["localhost".into(), "127.0.0.1".into()]
        .into_iter()
        .chain(host)
        .chain(own.map(|ip| ip.to_string()))
        .collect();
    all.extend(
        more.split([',', ' '])
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    );
    all.iter_mut().for_each(|n| n.make_ascii_lowercase());
    all.sort();
    all.dedup();
    all
}

/// Year, month and day of a Unix time.
fn ymd(unix: u64) -> (i32, u8, u8) {
    let z = (unix / DAY) as i64 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        (yoe + era * 400 + i64::from(month <= 2)) as i32,
        month as u8,
        (doy - (153 * mp + 2) / 5 + 1) as u8,
    )
}

/// Make a certificate if there is none, or it is old, or says other names.
pub fn certify(server: &mut Kept<Server>, names: Vec<String>, now: u64) -> io::Result<()> {
    let bad = |e: rcgen::Error| io::Error::other(format!("making the certificate: {e}"));
    if !server.tls_cert.is_empty()
        && server.tls_names == names
        && now + RENEW_DAYS * DAY < server.tls_until
    {
        return Ok(());
    }
    let key = if server.tls_key.is_empty() {
        KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).map_err(bad)?
    } else {
        KeyPair::from_pem(&server.tls_key).map_err(bad)?
    };
    let mut p = CertificateParams::new(names.clone()).map_err(bad)?;
    p.distinguished_name.push(DnType::CommonName, "Breeze Core");
    let until = now + LIFE_DAYS * DAY;
    // Yesterday, for devices whose clock is a little behind.
    let ((a, b, c), (d, e, f)) = (ymd(now.saturating_sub(DAY)), ymd(until));
    p.not_before = date_time_ymd(a, b, c);
    p.not_after = date_time_ymd(d, e, f);
    let cert = p.self_signed(&key).map_err(bad)?.pem();
    server.change(|s| {
        s.tls_key = key.serialize_pem();
        s.tls_cert = cert;
        s.tls_names = names;
        s.tls_until = until;
    })
}

/// The server's side of TLS, from a certificate chain and its key, PEM.
/// And the certificate's public key, which apps pin.
pub fn config(cert: &str, key: &str) -> io::Result<(Arc<ServerConfig>, Vec<u8>)> {
    let bad = |e: String| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the TLS certificate or key: {e}"),
        )
    };
    let chain = CertificateDer::pem_slice_iter(cert.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| bad(e.to_string()))?;
    let first = chain.first().ok_or_else(|| bad("there is none".into()))?;
    let public = rustls::server::ParsedCertificate::try_from(first)
        .map_err(|e| bad(e.to_string()))?
        .subject_public_key_info()
        .to_vec();
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|e| bad(e.to_string()))?;
    let provider = rustls::crypto::CryptoProvider {
        // Hybrid only: whoever records this traffic to decrypt it with a
        // computer that does not exist yet has recorded nothing.
        kx_groups: vec![aws_lc_rs::kx_group::X25519MLKEM768],
        cipher_suites: vec![
            aws_lc_rs::cipher_suite::TLS13_AES_256_GCM_SHA384,
            aws_lc_rs::cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
        ],
        ..aws_lc_rs::default_provider()
    };
    let mut c = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .and_then(|b| b.with_no_client_auth().with_single_cert(chain, key))
        .map_err(|e| bad(e.to_string()))?;
    c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok((Arc::new(c), public))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(ymd(0), (1970, 1, 1));
        assert_eq!(ymd(951_782_400), (2000, 2, 29));
        assert_eq!(ymd(1_798_502_400), (2026, 12, 29));
    }

    #[test]
    fn a_certificate_is_renewed_but_its_key_is_not() {
        let dir = crate::testing::Folder::new();
        let mut s: Kept<Server> = Kept::open(&dir, "server.json").unwrap();
        let day = |n: u64| 1_798_502_400 + n * DAY;
        certify(&mut s, vec!["a".into()], day(0)).unwrap();
        let first = (*s).clone();
        config(&first.tls_cert, &first.tls_key).unwrap();
        certify(&mut s, vec!["a".into()], day(600)).unwrap();
        assert_eq!(s.tls_cert, first.tls_cert, "still good");
        certify(&mut s, vec!["a".into()], day(650)).unwrap();
        assert_ne!(s.tls_cert, first.tls_cert, "about to end");
        let second = s.tls_cert.clone();
        certify(&mut s, vec!["a".into(), "b".into()], day(650)).unwrap();
        assert_ne!(s.tls_cert, second, "a new name");
        assert_eq!(s.tls_key, first.tls_key);
    }
}
