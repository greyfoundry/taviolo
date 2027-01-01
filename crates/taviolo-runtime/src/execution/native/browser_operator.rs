//! Explicit private foreground recipe; existing host, TLS and signal owners.
use super::{
    BrowserHostComposition, BrowserHostError, BrowserHostSettings,
    browser_host::serve_browser_with_shutdown, read_operator_document,
};
use crate::{
    configuration::BootstrapConfig,
    execution::interrupt::Interrupt,
    http::{HttpJobAdmissionLimits, TlsError, TlsIdentity},
};
use serde::Deserialize;
use std::{
    fmt,
    io::Read,
    net::SocketAddr,
    num::{NonZeroU16, NonZeroU32, NonZeroU64},
    path::PathBuf,
    time::Duration,
};

/// Value-free foreground input, identity or owned hosting failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserOperatorError {
    InvalidInput,
    InputTerminal,
    Identity(TlsError),
    Host(BrowserHostError),
}
impl fmt::Display for BrowserOperatorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput => f.write_str("invalid browser host operator input"),
            Self::InputTerminal => f.write_str("browser host input must come from piped stdin"),
            Self::Identity(error) => error.fmt(f),
            Self::Host(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for BrowserOperatorError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    schema_version: u8,
    address: SocketAddr,
    canonical_origin: String,
    certificate_chain: PathBuf,
    private_key: PathBuf,
    password_workers: NonZeroU16,
    session_lifetime_seconds: NonZeroU64,
    requests_per_minute: NonZeroU32,
    max_in_flight: NonZeroU16,
    max_connections: NonZeroU16,
    composition: Composition,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Composition {
    Session,
    HttpQueue {
        operator_permits: bool,
    },
    HttpQueueControl {
        operator_permits: bool,
    },
    HttpQueueAdmission {
        operator_permits: bool,
        max_pending: NonZeroU32,
        max_bytes: u64,
        max_attempts: u32,
    },
}

/// Serves the native browser host in the foreground until a process interrupt.
///
/// Reads one complete private version-1 JSON recipe of at most 8192 bytes.
/// All fields are mandatory, unknown fields are refused, identity paths must
/// be absolute, and resource/origin bounds use the existing host primitives.
/// Identity files are loaded before opening already-prepared native state.
/// The recipe is not retained or logged. No account, worker or grant is created.
///
/// This executable-oriented opt-in registers the existing process-wide Unix
/// INT/TERM or Windows Ctrl-C/Ctrl-Break handlers before bind and `ready`.
/// Registrations outlive their receiver; embedding callers should instead use
/// [`super::serve_browser_until`] with their own shutdown future. `ready` and
/// ordinary network/store closure have that function's same contract.
///
/// # Errors
/// Returns only fixed input, identity or owned host categories. Interrupted
/// serving returns success only after the existing acknowledged store shutdown;
/// forced termination or unwinding establishes no successful acknowledgment.
pub fn serve_browser(
    config: &BootstrapConfig,
    reader: impl Read,
    ready: impl FnOnce(SocketAddr) -> Result<(), ()>,
) -> Result<(), BrowserOperatorError> {
    let recipe: Recipe =
        read_operator_document(reader).map_err(|_| BrowserOperatorError::InvalidInput)?;
    if recipe.schema_version != 1
        || !recipe.certificate_chain.is_absolute()
        || !recipe.private_key.is_absolute()
    {
        return Err(BrowserOperatorError::InvalidInput);
    }
    let identity = TlsIdentity::from_files(&recipe.certificate_chain, &recipe.private_key)
        .map_err(BrowserOperatorError::Identity)?;
    let settings = BrowserHostSettings {
        address: recipe.address,
        canonical_origin: recipe.canonical_origin,
        password_workers: recipe.password_workers,
        session_lifetime: Duration::from_secs(recipe.session_lifetime_seconds.get()),
        requests_per_minute: recipe.requests_per_minute,
        max_in_flight: recipe.max_in_flight,
        max_connections: recipe.max_connections,
        composition: match recipe.composition {
            Composition::Session => BrowserHostComposition::Session,
            Composition::HttpQueue { operator_permits } => {
                BrowserHostComposition::HttpQueue { operator_permits }
            }
            Composition::HttpQueueControl { operator_permits } => {
                BrowserHostComposition::HttpQueueControl { operator_permits }
            }
            Composition::HttpQueueAdmission {
                operator_permits,
                max_pending,
                max_bytes,
                max_attempts,
            } => BrowserHostComposition::HttpQueueAdmission {
                operator_permits,
                limits: HttpJobAdmissionLimits::new(max_pending, max_bytes, max_attempts)
                    .map_err(|_| BrowserOperatorError::InvalidInput)?,
            },
        },
    };
    serve_browser_with_shutdown(config, settings, identity, ready, || {
        let mut interrupt = Interrupt::new().map_err(|_| BrowserHostError::Startup)?;
        Ok(async move { interrupt.recv().await })
    })
    .map_err(BrowserOperatorError::Host)
}
