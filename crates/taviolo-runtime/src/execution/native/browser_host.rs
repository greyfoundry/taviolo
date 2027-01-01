//! Explicit blocking native ownership for the existing browser TLS transport.
use crate::{
    configuration::BootstrapConfig,
    credentials::{
        CredentialError, CredentialService,
        sessions::{SessionError, SessionService},
    },
    http::{
        BrowserAuth, BrowserAuthError, BrowserServer, HttpJobAdmissionLimits, ServerError,
        TlsIdentity,
    },
    persistence::store::{StoreError, StoreOwner},
};
use std::{
    fmt,
    net::SocketAddr,
    num::{NonZeroU16, NonZeroU32},
    time::Duration,
};

/// Explicit route composition; enabling observation does not grant library access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserHostComposition {
    Session,
    HttpQueue {
        operator_permits: bool,
    },
    HttpQueueControl {
        operator_permits: bool,
    },
    HttpQueueAdmission {
        operator_permits: bool,
        limits: HttpJobAdmissionLimits,
    },
}

/// Trusted caller settings, with no default address, origin or resource budgets.
/// The origin is the externally selected canonical HTTPS authority. It is not
/// inferred from the numeric bind address, including when port zero is used.
/// This native Rust input is not a stable serialized configuration format.
pub struct BrowserHostSettings {
    pub address: SocketAddr,
    pub canonical_origin: String,
    pub password_workers: NonZeroU16,
    pub session_lifetime: Duration,
    pub requests_per_minute: NonZeroU32,
    pub max_in_flight: NonZeroU16,
    pub max_connections: NonZeroU16,
    pub composition: BrowserHostComposition,
}
impl fmt::Debug for BrowserHostSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BrowserHostSettings([REDACTED])")
    }
}

/// Fixed diagnostics without raw configuration, filesystem, TLS or I/O sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserHostError {
    InvalidContext,
    Startup,
    Store(StoreError),
    Credential(CredentialError),
    Session(SessionError),
    Auth(BrowserAuthError),
    Server(ServerError),
    Ready,
}
impl fmt::Display for BrowserHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidContext => {
                f.write_str("native browser hosting requires a blocking context")
            }
            Self::Startup => f.write_str("native browser host startup failed"),
            Self::Store(error) => error.fmt(f),
            Self::Credential(error) => error.fmt(f),
            Self::Session(error) => error.fmt(f),
            Self::Auth(error) => error.fmt(f),
            Self::Server(error) => error.fmt(f),
            Self::Ready => f.write_str("native browser host readiness failed"),
        }
    }
}
impl std::error::Error for BrowserHostError {}

/// Serves the selected native browser routes through one owned prepared store.
///
/// Creates the current-thread runtime and existing 64-request native store queue,
/// then composes the existing password/session/router/TLS primitives. It creates
/// no account, grant, migration, source worker, signal handler or implicit HTTP
/// listener. The caller loads its TLS identity before this call and supplies its
/// own shutdown future; dropping that signal may be used as an explicit stop.
///
/// `ready` is a trusted synchronous callback receiving the actual bound address.
/// It must return promptly: serving has not started while it runs. Returning an
/// error closes the bound listener. Address disclosure/output is the callback's
/// explicit responsibility; this function logs nothing.
///
/// On ordinary return, including configuration, bind, readiness or serving
/// failures, owned network work has ended before acknowledged store shutdown.
/// Closure failure takes precedence over the original result. Callback unwind or
/// process termination supplies no successful acknowledgment; existing owner
/// Drops retain their cleanup responsibilities. Connection loss never establishes
/// that a login or admitted native operation did not commit.
///
/// # Errors
/// Rejects a nested Tokio context, unprepared/unavailable state and invalid
/// explicit settings through the existing primitives. No raw error is retained.
pub fn serve_browser_until(
    config: &BootstrapConfig,
    settings: BrowserHostSettings,
    identity: TlsIdentity,
    ready: impl FnOnce(SocketAddr) -> Result<(), ()>,
    shutdown: impl Future<Output = ()>,
) -> Result<(), BrowserHostError> {
    serve_browser_with_shutdown(config, settings, identity, ready, || Ok(shutdown))
}

// The executable opts into process signals through this factory, inside the
// owned runtime and before bind/readiness. Embedded SDK callers keep supplying
// their own future and do not register a process-wide handler.
pub(super) fn serve_browser_with_shutdown<Stop: Future<Output = ()>>(
    config: &BootstrapConfig,
    settings: BrowserHostSettings,
    identity: TlsIdentity,
    ready: impl FnOnce(SocketAddr) -> Result<(), ()>,
    make_shutdown: impl FnOnce() -> Result<Stop, BrowserHostError>,
) -> Result<(), BrowserHostError> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(BrowserHostError::InvalidContext);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| BrowserHostError::Startup)?;
    let owner = StoreOwner::open(config.state_root(), NonZeroU16::new(64).unwrap())
        .map_err(BrowserHostError::Store)?;
    let result = (|| {
        let credentials = CredentialService::new(owner.client(), settings.password_workers)
            .map_err(BrowserHostError::Credential)?;
        let sessions = SessionService::new(credentials, settings.session_lifetime)
            .map_err(BrowserHostError::Session)?;
        let auth = match settings.composition {
            BrowserHostComposition::Session => BrowserAuth::new(
                sessions,
                &settings.canonical_origin,
                settings.requests_per_minute,
                settings.max_in_flight,
            ),
            BrowserHostComposition::HttpQueue { operator_permits } => {
                BrowserAuth::new_with_http_queue(
                    sessions,
                    &settings.canonical_origin,
                    settings.requests_per_minute,
                    settings.max_in_flight,
                    operator_permits,
                )
            }
            BrowserHostComposition::HttpQueueControl { operator_permits } => {
                BrowserAuth::new_with_http_queue_control(
                    sessions,
                    &settings.canonical_origin,
                    settings.requests_per_minute,
                    settings.max_in_flight,
                    operator_permits,
                )
            }
            BrowserHostComposition::HttpQueueAdmission {
                operator_permits,
                limits,
            } => BrowserAuth::new_with_http_job_admission(
                sessions,
                &settings.canonical_origin,
                settings.requests_per_minute,
                settings.max_in_flight,
                operator_permits,
                limits,
            ),
        }
        .map_err(BrowserHostError::Auth)?;
        runtime.block_on(async {
            let shutdown = make_shutdown()?;
            let server = BrowserServer::bind(settings.address, identity, settings.max_connections)
                .await
                .map_err(BrowserHostError::Server)?;
            ready(server.local_addr().map_err(BrowserHostError::Server)?)
                .map_err(|()| BrowserHostError::Ready)?;
            server
                .serve_until(auth, shutdown)
                .await
                .map_err(BrowserHostError::Server)
        })
    })();
    runtime
        .block_on(owner.shutdown())
        .map_err(BrowserHostError::Store)?;
    result
}
