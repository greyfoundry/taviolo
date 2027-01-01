//! Native authenticated sessions backed by the installation-owned store.
//!
//! Fixed absolute expiry; no listener, cookie policy or later effect permit.

use super::{AuthenticatedPrincipal, CredentialError, CredentialService, LoginName, Password};
use crate::persistence::store::{RequestError, StoreClient, StoreError};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{fmt, sync::Arc, time::Duration};
use taviolo_core::security::{Action, LibraryId, PrincipalId};
use time::OffsetDateTime;
use tower_sessions_core::{
    Expiry, Session, SessionStore,
    session::{self, Id, Record},
    session_store,
};
use zeroize::Zeroizing;

const AUTH_KEY: &str = "taviolo.local-auth";
pub(crate) const MAX_LIFETIME: i64 = 2_592_000;
pub(crate) const MAX_SESSIONS: i64 = 4096;
pub(crate) const MAX_PRINCIPAL_SESSIONS: i64 = 32;
pub(crate) const PRUNE_BATCH: i64 = 64;

/// Fixed, source-free diagnostics. Failed delivery never proves no commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionError {
    /// Bearer input is not a canonical library session ID.
    InvalidToken,
    /// Lifetime must be whole seconds in 1..=2592000.
    InvalidLifetime,
    /// The request or stored fixed record is incompatible.
    Integrity,
    /// Session/credential expired, changed, was revoked or belongs elsewhere.
    Inactive,
    /// Server UTC is unavailable or cannot be represented.
    Clock,
    /// The bounded installation queue is full.
    Busy,
    /// Admission/delivery is unavailable; an issuance may have committed.
    Unavailable,
    /// The bounded retained session count is full; prune/logout before retrying.
    Capacity,
    /// Library-generated IDs collided through all bounded creation attempts.
    Collision,
    /// Storage failed, without retaining raw SQL or bearer data.
    Storage,
    /// Commit/rollback was unconfirmed; issuance may have committed.
    OutcomeUnknown,
    /// Native closure is unconfirmed; process restart is required.
    ShutdownUnconfirmed,
    /// Store worker completion is unconfirmed.
    WorkerPanicked,
    /// Password service returned its fixed redacted error class.
    Credential(CredentialError),
}

const STORE_ERRORS: [SessionError; 11] = [
    SessionError::Integrity,
    SessionError::Inactive,
    SessionError::Clock,
    SessionError::Busy,
    SessionError::Unavailable,
    SessionError::Capacity,
    SessionError::Collision,
    SessionError::Storage,
    SessionError::OutcomeUnknown,
    SessionError::ShutdownUnconfirmed,
    SessionError::WorkerPanicked,
];

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidToken => "invalid session credential",
            Self::InvalidLifetime => "invalid session lifetime",
            Self::Integrity => "session state is incompatible",
            Self::Inactive => "session is inactive",
            Self::Clock => "session clock unavailable",
            Self::Busy => "session queue is full",
            Self::Unavailable => "session request unavailable; issuance may have committed",
            Self::Capacity => "session capacity reached; logout or prune before retrying",
            Self::Collision => "session creation collision limit reached",
            Self::Storage => "session storage failed",
            Self::OutcomeUnknown => "session write outcome unknown",
            Self::ShutdownUnconfirmed => "session store shutdown unconfirmed; restart required",
            Self::WorkerPanicked => "session worker completion unconfirmed",
            Self::Credential(_) => "session password authentication failed",
        })
    }
}
impl std::error::Error for SessionError {}
impl From<sqlx::Error> for SessionError {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}
impl From<crate::persistence::DatabaseError> for SessionError {
    fn from(error: crate::persistence::DatabaseError) -> Self {
        StoreError::from(error).into()
    }
}
impl From<StoreError> for SessionError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Ownership | StoreError::HostThread => Self::Unavailable,
            StoreError::Storage => Self::Storage,
            StoreError::Integrity => Self::Integrity,
            StoreError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            StoreError::WorkerPanicked => Self::WorkerPanicked,
        }
    }
}
impl From<RequestError<Self>> for SessionError {
    fn from(error: RequestError<Self>) -> Self {
        match error {
            RequestError::Busy => Self::Busy,
            RequestError::Unavailable => Self::Unavailable,
            RequestError::Operation(error) => error,
            RequestError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
        }
    }
}
impl From<CredentialError> for SessionError {
    fn from(error: CredentialError) -> Self {
        Self::Credential(error)
    }
}
fn backend(error: SessionError) -> session_store::Error {
    session_store::Error::Backend(error.to_string())
}
fn library_error(error: session::Error) -> SessionError {
    if let session::Error::Store(session_store::Error::Backend(message)) = error {
        return STORE_ERRORS
            .into_iter()
            .find(|error| error.to_string() == message)
            .unwrap_or(SessionError::Integrity);
    }
    SessionError::Integrity
}

/// An opaque bearer. Only explicit transport access reveals its bytes.
///
/// ```compile_fail
/// use taviolo_runtime::credentials::sessions::SessionToken;
/// fn serialize(token: &SessionToken) { let _ = serde_json::to_string(token); }
/// ```
pub struct SessionToken(Zeroizing<String>);
impl SessionToken {
    /// Takes ownership before validating a bounded canonical library ID.
    ///
    /// # Errors
    /// Invalid input is dropped with fixed diagnostics.
    pub fn from_owned(value: String) -> Result<Self, SessionError> {
        let value = Zeroizing::new(value);
        if value.len() != 22 || !value.is_ascii() {
            return Err(SessionError::InvalidToken);
        }
        let id: Id = value.parse().map_err(|_| SessionError::InvalidToken)?;
        if id.to_string() != *value {
            return Err(SessionError::InvalidToken);
        }
        Ok(Self(value))
    }
    /// Explicit bearer transport boundary; never log/export it as configuration.
    pub fn expose_secret(&self) -> &str {
        self.0.as_str()
    }
    fn id(&self) -> Result<Id, SessionError> {
        self.0.parse().map_err(|_| SessionError::InvalidToken)
    }
}
impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken([REDACTED])")
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    pub principal: i64,
    pub revision: i64,
    pub issued_at: i64,
    pub expires_at: i64,
}
impl Binding {
    pub(crate) fn validate(self) -> Result<Self, SessionError> {
        if self.principal <= 0
            || self.revision <= 0
            || self.issued_at < 0
            || self.expires_at <= self.issued_at
            || self
                .expires_at
                .checked_sub(self.issued_at)
                .is_none_or(|age| age > MAX_LIFETIME)
        {
            return Err(SessionError::Integrity);
        }
        Ok(self)
    }
}
pub(crate) struct SessionRow {
    pub id: String,
    pub binding: Binding,
}
// An input condition for a single store transaction, never a reusable permit.
pub(crate) struct SessionCondition {
    pub id: String,
    pub binding: Binding,
}
impl SessionRow {
    fn record(self) -> Result<Record, SessionError> {
        let binding = self.binding.validate()?;
        let id = SessionToken::from_owned(self.id)?.id()?;
        let expiry_date = date(binding.expires_at)?;
        let data = [(
            AUTH_KEY.into(),
            serde_json::to_value(binding).map_err(|_| SessionError::Integrity)?,
        )]
        .into();
        Ok(Record {
            id,
            data,
            expiry_date,
        })
    }
    fn from_record(record: &Record) -> Result<Self, SessionError> {
        if record.data.len() != 1 || record.expiry_date.nanosecond() != 0 {
            return Err(SessionError::Integrity);
        }
        let value = record.data.get(AUTH_KEY).ok_or(SessionError::Integrity)?;
        let binding: Binding =
            serde_json::from_value(value.clone()).map_err(|_| SessionError::Integrity)?;
        let binding = binding.validate()?;
        if binding.expires_at != record.expiry_date.unix_timestamp() {
            return Err(SessionError::Integrity);
        }
        Ok(Self {
            id: record.id.to_string(),
            binding,
        })
    }
}
pub(crate) enum SessionOperation {
    Create(SessionRow),
    Save(SessionRow),
    Load(String),
    Delete(String),
    Prune,
    Check {
        id: String,
        binding: Binding,
        library: LibraryId,
        action: Action,
        operator_permits: bool,
    },
}
pub(crate) enum SessionOutcome {
    Created,
    Saved(bool),
    Record(Option<SessionRow>),
    Deleted,
    Allowed(bool),
    Pruned(u16),
}
pub(crate) fn now() -> Result<i64, SessionError> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        Err(SessionError::Clock)
    } else {
        Ok(now)
    }
}
fn date(value: i64) -> Result<OffsetDateTime, SessionError> {
    OffsetDateTime::from_unix_timestamp(value).map_err(|_| SessionError::Clock)
}

#[derive(Clone)]
struct LocalSessions {
    store: StoreClient,
}
impl fmt::Debug for LocalSessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LocalSessions([REDACTED])")
    }
}
#[async_trait]
impl SessionStore for LocalSessions {
    async fn create(&self, record: &mut Record) -> session_store::Result<()> {
        for attempt in 0..4 {
            let row = SessionRow::from_record(record).map_err(backend)?;
            match self.store.sessions(SessionOperation::Create(row)).await {
                Ok(SessionOutcome::Created) => return Ok(()),
                Err(SessionError::Collision) if attempt < 3 => record.id = Id::default(),
                Err(error) => return Err(backend(error)),
                _ => return Err(backend(SessionError::Integrity)),
            }
        }
        Err(backend(SessionError::Collision))
    }
    async fn save(&self, record: &Record) -> session_store::Result<()> {
        let row = SessionRow::from_record(record).map_err(backend)?;
        match self
            .store
            .sessions(SessionOperation::Save(row))
            .await
            .map_err(backend)?
        {
            SessionOutcome::Saved(true) => Ok(()),
            SessionOutcome::Saved(false) => Err(backend(SessionError::Inactive)),
            _ => Err(backend(SessionError::Integrity)),
        }
    }
    async fn load(&self, id: &Id) -> session_store::Result<Option<Record>> {
        match self
            .store
            .sessions(SessionOperation::Load(id.to_string()))
            .await
            .map_err(backend)?
        {
            SessionOutcome::Record(row) => row.map(SessionRow::record).transpose().map_err(backend),
            _ => Err(backend(SessionError::Integrity)),
        }
    }
    async fn delete(&self, id: &Id) -> session_store::Result<()> {
        match self
            .store
            .sessions(SessionOperation::Delete(id.to_string()))
            .await
            .map_err(backend)?
        {
            SessionOutcome::Deleted => Ok(()),
            _ => Err(backend(SessionError::Integrity)),
        }
    }
}

/// Request-scoped restored session observation; recheck before protected work.
pub struct AuthenticatedSession {
    session: Session,
    binding: Binding,
    context: Arc<()>,
}
impl AuthenticatedSession {
    /// Database-local principal, not portable authority.
    pub fn principal(&self) -> PrincipalId {
        PrincipalId(self.binding.principal as u128)
    }
    /// Exact credential generation bound at issuance.
    pub fn revision(&self) -> u64 {
        self.binding.revision as u64
    }
    /// Fixed absolute expiration under the server's UTC clock.
    pub fn expires_at_unix_seconds(&self) -> i64 {
        self.binding.expires_at
    }
}
impl fmt::Debug for AuthenticatedSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuthenticatedSession([REDACTED])")
    }
}

/// Native login/restore/logout and current scoped permission checks.
/// Clone per installation; replacement services must restore bearer sessions.
#[derive(Clone)]
pub struct SessionService {
    credentials: CredentialService,
    adapter: Arc<LocalSessions>,
    lifetime: i64,
    context: Arc<()>,
}
impl SessionService {
    /// Native request composition stays bound to this service's existing owner.
    pub(crate) fn store_client(&self) -> crate::persistence::store::StoreClient {
        self.adapter.store.clone()
    }
    /// Minimal local-password discovery, not remote provisioning or account inventory.
    ///
    /// # Errors
    /// Current-state failures return fixed diagnostics.
    pub async fn password_setup_needed(&self) -> Result<bool, SessionError> {
        self.credentials
            .password_setup_needed()
            .await
            .map_err(Into::into)
    }
    /// Selects a fixed lifetime of whole seconds in 1..=30days; no idle renewal.
    ///
    /// # Errors
    /// Invalid bounds fail without opening state or hashing.
    pub fn new(credentials: CredentialService, lifetime: Duration) -> Result<Self, SessionError> {
        let lifetime = i64::try_from(lifetime.as_secs())
            .ok()
            .filter(|value| (1..=MAX_LIFETIME).contains(value) && lifetime.subsec_nanos() == 0)
            .ok_or(SessionError::InvalidLifetime)?;
        let adapter = Arc::new(LocalSessions {
            store: credentials.store.clone(),
        });
        Ok(Self {
            credentials,
            adapter,
            lifetime,
            context: Arc::new(()),
        })
    }
    /// Authenticates and transactionally binds the current credential generation.
    ///
    /// # Errors
    /// Bounded work/storage failures deny; uncertain delivery may follow issuance.
    pub async fn login(
        &self,
        name: &LoginName,
        password: Password,
    ) -> Result<Option<SessionToken>, SessionError> {
        let Some(identity) = self.credentials.authenticate(name, password).await? else {
            return Ok(None);
        };
        self.issue(&identity).await.map(Some)
    }
    /// Issues from an original-service observation, rechecking inside creation.
    ///
    /// # Errors
    /// Stale/foreign observations, expiry, caps and unavailable state deny.
    pub async fn issue(
        &self,
        identity: &AuthenticatedPrincipal,
    ) -> Result<SessionToken, SessionError> {
        if !Arc::ptr_eq(&self.credentials.context, &identity.context) {
            return Err(SessionError::Inactive);
        }
        let issued_at = now()?;
        let expires_at = issued_at
            .checked_add(self.lifetime)
            .ok_or(SessionError::Clock)?;
        let binding = Binding {
            principal: super::local_principal(identity.principal)?,
            revision: super::local_revision(identity.revision, false)?,
            issued_at,
            expires_at,
        };
        let session = Session::new(
            None,
            Arc::clone(&self.adapter),
            Some(Expiry::AtDateTime(date(expires_at)?)),
        );
        session
            .insert(AUTH_KEY, binding)
            .await
            .map_err(library_error)?;
        session.save().await.map_err(library_error)?;
        SessionToken::from_owned(session.id().ok_or(SessionError::Integrity)?.to_string())
    }
    /// Restores a live session from the current store; does not restore grants.
    ///
    /// # Errors
    /// Storage/history/delivery errors fail closed with fixed diagnostics.
    pub async fn resume(
        &self,
        token: &SessionToken,
    ) -> Result<Option<AuthenticatedSession>, SessionError> {
        let session = Session::new(Some(token.id()?), Arc::clone(&self.adapter), None);
        let Some(binding) = session
            .get::<Binding>(AUTH_KEY)
            .await
            .map_err(library_error)?
        else {
            return Ok(None);
        };
        let binding = binding.validate()?;
        session.set_expiry(Some(Expiry::AtDateTime(date(binding.expires_at)?)));
        Ok(Some(AuthenticatedSession {
            session,
            binding,
            context: Arc::clone(&self.context),
        }))
    }
    /// Rechecks an independently restored request without renewing its expiry.
    ///
    /// # Errors
    /// Unavailable state fails closed; stale/deleted requests return false.
    pub async fn is_current(&self, current: &AuthenticatedSession) -> Result<bool, SessionError> {
        if !Arc::ptr_eq(&self.context, &current.context) {
            return Ok(false);
        }
        match current.session.save().await.map_err(library_error) {
            Ok(()) => Ok(true),
            Err(SessionError::Inactive) => Ok(false),
            Err(error) => Err(error),
        }
    }
    /// Observes current session, credential generation and scope in one transaction.
    /// This observation does not authorize a later external effect.
    ///
    /// # Errors
    /// Missing/stale scope returns false; storage/history/delivery failures deny.
    pub async fn check_permission(
        &self,
        current: &AuthenticatedSession,
        library: LibraryId,
        action: Action,
        operator_permits: bool,
    ) -> Result<bool, SessionError> {
        if !Arc::ptr_eq(&self.context, &current.context) || !operator_permits {
            return Ok(false);
        }
        let Some(id) = current.session.id() else {
            return Ok(false);
        };
        match self
            .adapter
            .store
            .sessions(SessionOperation::Check {
                id: id.to_string(),
                binding: current.binding,
                library,
                action,
                operator_permits,
            })
            .await?
        {
            SessionOutcome::Allowed(value) => Ok(value),
            _ => Err(SessionError::Integrity),
        }
    }
    /// Admits one owned HTTP intent using the current normal session and grant.
    ///
    /// The session binding, fixed expiry, credential generation, library grant
    /// and explicit operator decision are checked in the same owned transaction
    /// as the existing native admission. Identity comes from this service's
    /// restored session; a prior permission observation is never an effect permit.
    /// Trusted composition supplies `max_pending`; request data must not choose
    /// that ceiling. Equal-key replay retains the native exact-input contract,
    /// including replay at capacity. No source request or worker is started.
    ///
    /// # Errors
    /// Inactive or foreign observations and current denial return `Denied`.
    /// Existing native fixed errors are preserved. Lost delivery can follow
    /// commit: retry the identical key and complete request, never a new key.
    pub async fn admit_http_job(
        &self,
        current: &AuthenticatedSession,
        library: LibraryId,
        operator_permits: bool,
        key: &crate::persistence::acquisitions::AcquisitionKey,
        request: crate::persistence::acquisitions::HttpAcquisitionRequest,
        max_pending: std::num::NonZeroU32,
    ) -> Result<
        crate::persistence::acquisitions::AcquisitionAdmission,
        RequestError<crate::persistence::acquisitions::AcquisitionError>,
    > {
        use crate::persistence::acquisitions::AcquisitionError;
        if !Arc::ptr_eq(&self.context, &current.context) || !operator_permits {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        let Some(id) = current.session.id() else {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        };
        self.adapter
            .store
            .admit_authenticated_acquisition(
                SessionCondition {
                    id: id.to_string(),
                    binding: current.binding,
                },
                library,
                operator_permits,
                key,
                request,
                max_pending,
            )
            .await
    }
    pub(crate) async fn cancel_http_job(
        &self,
        current: &AuthenticatedSession,
        library: LibraryId,
        operator_permits: bool,
        job: crate::persistence::acquisitions::AcquisitionId,
    ) -> Result<
        Option<crate::persistence::acquisitions::AcquisitionRecord>,
        RequestError<crate::persistence::acquisitions::AcquisitionError>,
    > {
        use crate::persistence::acquisitions::AcquisitionError;
        if !Arc::ptr_eq(&self.context, &current.context) || !operator_permits {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        let Some(id) = current.session.id() else {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        };
        self.adapter
            .store
            .cancel_authenticated_acquisition(
                SessionCondition {
                    id: id.to_string(),
                    binding: current.binding,
                },
                library,
                operator_permits,
                job,
            )
            .await
    }
    /// Deletes this bearer session; repetition is harmless. Other sessions survive.
    ///
    /// # Errors
    /// A lost result may follow deletion; retrying the same bearer is safe.
    pub async fn logout(&self, token: &SessionToken) -> Result<(), SessionError> {
        Session::new(Some(token.id()?), Arc::clone(&self.adapter), None)
            .flush()
            .await
            .map_err(library_error)
    }
    /// Deletes at most64 expired/current-generation-invalid retained records.
    ///
    /// # Errors
    /// Uncertain writes require retry/inspection, never unbounded cleanup.
    pub async fn prune(&self) -> Result<u16, SessionError> {
        match self.adapter.store.sessions(SessionOperation::Prune).await? {
            SessionOutcome::Pruned(count) => Ok(count),
            _ => Err(SessionError::Integrity),
        }
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "session_job_tests.rs"]
mod job_tests;
