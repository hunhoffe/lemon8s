//! The gateway's certificate, read from the mounted Secret and read again when it changes, as it
//! does when cert-manager renews it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::RwLock;
use rustls::ServerConfig;
use rustls::crypto::aws_lc_rs::default_provider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use x509_cert::Certificate;
use x509_cert::der::Decode;

/// How often the files are compared with what's loaded.
const RELOAD_EVERY: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub struct Reloading {
    certificate: PathBuf,
    key: PathBuf,
    current: RwLock<Arc<CertifiedKey>>,
}

fn load(certificate: &Path, key: &Path) -> Result<Arc<CertifiedKey>, String> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(certificate)
        .and_then(Iterator::collect)
        .map_err(|e| format!("{}: {e}", certificate.display()))?;
    let private =
        PrivateKeyDer::from_pem_file(key).map_err(|e| format!("{}: {e}", key.display()))?;
    // A renewal can land between the two reads; a mismatched pair is refused and read again later.
    CertifiedKey::from_der(chain, private, &default_provider())
        .map(Arc::new)
        .map_err(|e| format!("{} with {}: {e}", certificate.display(), key.display()))
}

/// When `certificate` expires, in seconds since the Unix epoch, or `None` if it doesn't parse.
fn expires(certificate: &CertificateDer) -> Option<u64> {
    let parsed = Certificate::from_der(certificate).ok()?;
    Some(
        parsed
            .tbs_certificate()
            .validity()
            .not_after
            .to_unix_duration()
            .as_secs(),
    )
}

impl Reloading {
    /// When the certificate being served expires, in seconds since the Unix epoch.
    pub fn expires(&self) -> Option<u64> {
        expires(self.current.read().end_entity_cert().ok()?)
    }

    pub fn new(certificate: PathBuf, key: PathBuf) -> Result<Arc<Self>, String> {
        let current = RwLock::new(load(&certificate, &key)?);
        Ok(Arc::new(Self {
            certificate,
            key,
            current,
        }))
    }

    /// Re-reads the files every 30 s, and swaps in a changed certificate that loads.
    pub async fn watch(self: Arc<Self>) {
        let mut every = tokio::time::interval(RELOAD_EVERY);
        loop {
            every.tick().await;
            match load(&self.certificate, &self.key) {
                Ok(loaded) if loaded.cert != self.current.read().cert => {
                    *self.current.write() = loaded;
                    tracing::info!("loaded a renewed certificate");
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "kept the loaded certificate"),
            }
        }
    }

    pub fn server_config(self: &Arc<Self>) -> Result<Arc<ServerConfig>, rustls::Error> {
        let mut config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(self.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Arc::new(config))
    }
}

impl ResolvesServerCert for Reloading {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.current.read().clone())
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair};
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    use super::*;

    #[test]
    fn a_certificates_expiry_is_its_not_after() {
        let certificate = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/certificate.pem");
        let der = CertificateDer::from_pem_file(certificate).unwrap();
        // notAfter=Nov  6 21:16:46 2126 GMT, as openssl x509 -enddate reads it.
        assert_eq!(expires(&der), Some(4_949_673_406));
        assert_eq!(
            expires(&CertificateDer::from(vec![0x30, 0x03, 0x02, 0x01, 0x01])),
            None
        );
    }

    #[test]
    fn a_key_read_from_another_renewal_than_its_certificate_is_refused() {
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &SystemRandom::new())
                .unwrap();
        let key = std::env::temp_dir().join(format!("l8s-tls-test-{}.key", std::process::id()));
        std::fs::write(
            &key,
            format!(
                "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
                STANDARD.encode(pkcs8.as_ref())
            ),
        )
        .unwrap();
        let certificate = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/certificate.pem");
        let refused = load(&certificate, &key);
        std::fs::remove_file(&key).unwrap();
        let error = refused.err().unwrap();
        assert!(error.contains("KeyMismatch"));
    }
}
