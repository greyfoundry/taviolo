use super::HttpError;
use rustls::{ClientConfig, RootCertStore};
use rustls_pki_types::CertificateDer;
use std::{fmt, sync::Arc};

/// Normal server-chain/hostname trust; no verification bypass or global trust changes.
pub struct HttpTrust {
    roots: RootCertStore,
}
impl fmt::Debug for HttpTrust {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpTrust([REDACTED])")
    }
}
impl HttpTrust {
    /// Uses the pinned Mozilla root snapshot. Update it through application security releases.
    ///
    /// # Errors
    /// Refuses an empty bundled snapshot.
    pub fn bundled() -> Result<Self, HttpError> {
        let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if roots.is_empty() {
            return Err(HttpError::InvalidTrust);
        }
        Ok(Self { roots })
    }
    /// Uses only explicitly supplied trusted operator DER roots, not the system store.
    ///
    /// # Errors
    /// Requires1..256 valid certificates, each at most64KiB and at most4MiB in total.
    pub fn from_der(certificates: &[Vec<u8>]) -> Result<Self, HttpError> {
        Self {
            roots: RootCertStore::empty(),
        }
        .with_additional_der(certificates)
    }
    /// Adds bounded explicit roots without changing certificate or hostname verification.
    ///
    /// # Errors
    /// Invalid/bound-exceeding roots fail instead of being silently skipped.
    pub fn with_additional_der(mut self, certificates: &[Vec<u8>]) -> Result<Self, HttpError> {
        if certificates.is_empty()
            || certificates.len() > 256
            || self.roots.len() + certificates.len() > 512
        {
            return Err(HttpError::InvalidTrust);
        }
        let mut total = 0usize;
        for certificate in certificates {
            total = total
                .checked_add(certificate.len())
                .ok_or(HttpError::InvalidTrust)?;
            if certificate.is_empty() || certificate.len() > 65536 || total > 4 * 1024 * 1024 {
                return Err(HttpError::InvalidTrust);
            }
            self.roots
                .add(CertificateDer::from(certificate.clone()))
                .map_err(|_| HttpError::InvalidTrust)?;
        }
        Ok(self)
    }
    /// Licence accompanying the compiled-in root data, for distribution notices.
    #[must_use]
    pub fn bundled_data_license() -> &'static str {
        include_str!("licenses/webpki-roots-CDLA.txt")
    }
    pub(super) fn into_config(self) -> Result<Arc<ClientConfig>, HttpError> {
        let mut config = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| HttpError::InvalidTrust)?
        .with_root_certificates(self.roots)
        .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Arc::new(config))
    }
}
