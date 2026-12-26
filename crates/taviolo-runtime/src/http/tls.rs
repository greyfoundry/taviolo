//! Explicit operator identity loading; no automatic certificate acquisition.
use rustls::ServerConfig;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use std::{fmt, fs::OpenOptions, io::Read, path::Path, sync::Arc};
use tokio_rustls::TlsAcceptor;
use zeroize::Zeroizing;

const MAX_CERTIFICATE_BYTES: usize = 262_144;
const MAX_KEY_BYTES: usize = 65_536;
const MAX_CERTIFICATES: usize = 16;

/// Value-free failures; source paths, input and library errors are discarded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsError {
    ReadFailed,
    NotRegularFile,
    TooLarge,
    InvalidIdentity,
}
impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ReadFailed => "TLS identity read failed",
            Self::NotRegularFile => "TLS identity source is not a regular file",
            Self::TooLarge => "TLS identity exceeds byte limit",
            Self::InvalidIdentity => "invalid TLS certificate or private key",
        })
    }
}
impl std::error::Error for TlsError {}

/// Immutable certificate/key configuration, sharing only private library state.
#[derive(Clone)]
pub struct TlsIdentity(Arc<ServerConfig>);
impl fmt::Debug for TlsIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TlsIdentity([REDACTED])")
    }
}
impl TlsIdentity {
    /// Loads explicit operator-selected certificate-chain and private-key PEM.
    ///
    /// Limits are 262144 certificate bytes, 65536 key bytes, 16 certificates and
    /// exactly one supported unencrypted private key. Matching is checked by
    /// Rustls, using its built-in AWS-LC provider and safe protocol defaults.
    /// Only HTTP/1.1 is advertised. No process-global provider is installed.
    ///
    /// This synchronous startup operation follows normal filesystem aliases,
    /// checks opened regular files, and requires stable operator-controlled
    /// local sources. It does not certify permissions or bound filesystem
    /// latency. Unix sources are opened nonblocking to reject FIFOs.
    ///
    /// Owned PEM and decoded key staging are zeroized on drop. Parser/provider
    /// copies and the active library key are outside that buffer guarantee.
    /// Clients still verify chain trust, hostname and validity; matching a key
    /// is not certification of those properties. Renewal requires a new identity
    /// and listener restart. No ACME, external key service or cleartext fallback.
    ///
    /// # Errors
    /// Returns fixed errors without raw paths, PEM or underlying error sources.
    pub fn from_files(certificate_chain: &Path, private_key: &Path) -> Result<Self, TlsError> {
        let certificate_bytes = read_file(certificate_chain, MAX_CERTIFICATE_BYTES)?;
        let key_bytes = read_file(private_key, MAX_KEY_BYTES)?;
        let certificates = CertificateDer::pem_slice_iter(&certificate_bytes)
            .take(MAX_CERTIFICATES + 1)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| TlsError::InvalidIdentity)?;
        if certificates.is_empty() || certificates.len() > MAX_CERTIFICATES {
            return Err(TlsError::InvalidIdentity);
        }
        let mut keys =
            PrivateKeyDer::pem_slice_iter(&key_bytes).map(|result| result.map(Zeroizing::new));
        let key = keys
            .next()
            .ok_or(TlsError::InvalidIdentity)?
            .map_err(|_| TlsError::InvalidIdentity)?;
        if keys.next().is_some() {
            return Err(TlsError::InvalidIdentity);
        }
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| TlsError::InvalidIdentity)?
            .with_no_client_auth()
            .with_single_cert(certificates, key.clone_key())
            .map_err(|_| TlsError::InvalidIdentity)?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Self(Arc::new(config)))
    }
    pub(super) fn acceptor(&self) -> TlsAcceptor {
        TlsAcceptor::from(self.0.clone())
    }
}

fn read_file(path: &Path, limit: usize) -> Result<Zeroizing<Vec<u8>>, TlsError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| TlsError::ReadFailed)?;
    let metadata = file.metadata().map_err(|_| TlsError::ReadFailed)?;
    if !metadata.is_file() {
        return Err(TlsError::NotRegularFile);
    }
    if metadata.len() > limit as u64 {
        return Err(TlsError::TooLarge);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| TlsError::ReadFailed)?;
    if bytes.len() > limit {
        return Err(TlsError::TooLarge);
    }
    Ok(bytes)
}
