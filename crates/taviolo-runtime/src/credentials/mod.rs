//! Local password administration and verification, using maintained primitives.
//!
//! These privileged APIs bind existing principals; no default account, session,
//! network endpoint or later resource permission is created by verification.

mod password_work;
pub mod sessions;
use crate::persistence::store::{RequestError, StoreClient, StoreError, StoreOwner};
use password_work::PasswordWork;
use std::fmt;
use std::io::Read;
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::Arc;
pub use taviolo_core::security::PrincipalId;
use zeroize::Zeroizing;

const DUMMY_PASSWORD: &[u8] = b"taviolo unavailable principal";

/// Fixed diagnostics retaining no password, login, verifier, SQL or raw source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialError {
    /// Login is outside the exact case-sensitive ASCII handle grammar.
    InvalidLoginName,
    /// Password is empty, oversized or invalid bounded line input.
    InvalidPassword,
    /// Principal or revision cannot be represented by local storage.
    InvalidRequest,
    /// Password parallelism must be in 1..=16.
    InvalidLimit,
    /// Reading the supplied bounded secret input failed.
    Input,
    /// Expensive work or the bounded store queue has no available capacity.
    Busy,
    /// Store admission/delivery is unavailable; writes may already have committed.
    Unavailable,
    /// The selected local principal/credential does not exist.
    NotFound,
    /// Binding or checked expected revision conflicts with current state.
    Conflict,
    /// Storage failed; no raw database source is retained.
    Storage,
    /// Stored identity/history/hash scheme is incompatible.
    Integrity,
    /// Commit/rollback was unconfirmed; inspect before selecting a new revision.
    OutcomeUnknown,
    /// Native closure was unconfirmed; process restart is required.
    ShutdownUnconfirmed,
    /// Database worker completion was unconfirmed.
    WorkerPanicked,
    /// The bounded password worker could not complete.
    PasswordWorkFailed,
}
impl fmt::Display for CredentialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLoginName => "local credential login name is invalid",
            Self::InvalidPassword => "local credential password input is invalid",
            Self::InvalidRequest => "local credential request is invalid",
            Self::InvalidLimit => "password worker limit is invalid",
            Self::Input => "password input could not be read",
            Self::Busy => "local credential work capacity is full",
            Self::Unavailable => "local credential operation unavailable; inspect current state",
            Self::NotFound => "local credential selection was not found",
            Self::Conflict => "local credential binding or revision conflicts",
            Self::Storage => "local credential storage failed",
            Self::Integrity => "local credential state is incompatible",
            Self::OutcomeUnknown => "local credential outcome unknown; inspect current state",
            Self::ShutdownUnconfirmed => {
                "local credential shutdown unconfirmed; process restart required"
            }
            Self::WorkerPanicked => {
                "local credential database worker panicked; restart may be required"
            }
            Self::PasswordWorkFailed => "password worker failed",
        })
    }
}
impl std::error::Error for CredentialError {}
impl From<sqlx::Error> for CredentialError {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}
impl From<crate::persistence::DatabaseError> for CredentialError {
    fn from(error: crate::persistence::DatabaseError) -> Self {
        StoreError::from(error).into()
    }
}
impl From<StoreError> for CredentialError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Ownership => Self::Unavailable,
            StoreError::HostThread => Self::PasswordWorkFailed,
            StoreError::Storage => Self::Storage,
            StoreError::Integrity => Self::Integrity,
            StoreError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            StoreError::WorkerPanicked => Self::WorkerPanicked,
        }
    }
}
impl From<RequestError<Self>> for CredentialError {
    fn from(error: RequestError<Self>) -> Self {
        match error {
            RequestError::Busy => Self::Busy,
            RequestError::Unavailable => Self::Unavailable,
            RequestError::Operation(error) => error,
            RequestError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
        }
    }
}

/// Exact local login handle; neither a credential nor a global wire identifier.
#[derive(Clone)]
pub struct LoginName(pub(crate) String);
impl LoginName {
    /// Accepts 1..=64 ASCII alphanumeric/`._-`, without normalization.
    ///
    /// # Errors
    /// Invalid input is neither retained nor included in diagnostics.
    pub fn parse(value: &str) -> Result<Self, CredentialError> {
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(CredentialError::InvalidLoginName);
        }
        Ok(Self(value.to_owned()))
    }
}
impl fmt::Debug for LoginName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LoginName([REDACTED])")
    }
}

/// Owned bounded secret, zeroized on drop with no cloning/serialization API.
/// Caller copies, allocator/OS copies and process abort are outside this promise.
///
/// ```compile_fail
/// use taviolo_runtime::credentials::Password;
/// let password = Password::new(b"synthetic value".to_vec()).unwrap();
/// let duplicate = password.clone();
/// ```
///
/// ```compile_fail
/// use taviolo_runtime::credentials::Password;
/// let password = Password::new(b"synthetic value".to_vec()).unwrap();
/// let exported = serde_json::to_string(&password);
/// ```
pub struct Password(Zeroizing<Vec<u8>>);
impl Password {
    /// Moves 1..=1024 exact bytes into a zeroizing secret container.
    /// These are input bounds; public account-strength policy is separate.
    ///
    /// # Errors
    /// Invalid owned buffers are zeroized without retaining their values.
    pub fn new(value: Vec<u8>) -> Result<Self, CredentialError> {
        let value = Zeroizing::new(value);
        if value.is_empty() || value.len() > 1024 {
            return Err(CredentialError::InvalidPassword);
        }
        Ok(Self(value))
    }

    /// Reads a bounded single secret line, stripping one final LF/CRLF only.
    ///
    /// # Errors
    /// Empty, multiline, oversized or failed reads produce value-free errors.
    pub fn from_reader(reader: impl Read) -> Result<Self, CredentialError> {
        let mut value = Zeroizing::new(Vec::new());
        reader
            .take(1027)
            .read_to_end(&mut value)
            .map_err(|_| CredentialError::Input)?;
        if value.last() == Some(&b'\n') {
            value.pop();
            if value.last() == Some(&b'\r') {
                value.pop();
            }
        }
        if value.is_empty()
            || value.len() > 1024
            || value.iter().any(|b| matches!(b, b'\r' | b'\n'))
        {
            return Err(CredentialError::InvalidPassword);
        }
        Ok(Self(value))
    }
}
impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password([REDACTED])")
    }
}

pub(crate) struct Verifier(Zeroizing<String>);
impl Verifier {
    pub(crate) fn stored(value: String) -> Result<Self, CredentialError> {
        let value = Zeroizing::new(value);
        if !(32..=512).contains(&value.len()) || !value.is_ascii() {
            return Err(CredentialError::Integrity);
        }
        Ok(Self(value))
    }
    fn check_scheme(&self) -> Result<(), CredentialError> {
        match password_auth::is_hash_obsolete(&self.0) {
            Ok(false) => Ok(()),
            _ => Err(CredentialError::Integrity),
        }
    }
    pub(crate) fn encoded(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for Verifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Verifier([REDACTED])")
    }
}

/// Nonsecret current credential metadata; no verifier or login value is exposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CredentialStatus {
    /// Positive checked local revision.
    pub revision: u64,
    /// Whether password verification is enabled.
    pub enabled: bool,
}

/// Verified current identity observation, not a session or later effect permit.
pub struct AuthenticatedPrincipal {
    principal: PrincipalId,
    revision: u64,
    context: Arc<()>,
}
impl AuthenticatedPrincipal {
    /// Database-local handle resolved through actual password verification.
    pub fn principal(&self) -> PrincipalId {
        self.principal
    }
    /// Credential revision checked after the password work completed.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}
impl fmt::Debug for AuthenticatedPrincipal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuthenticatedPrincipal([REDACTED])")
    }
}

pub(crate) struct Candidate {
    pub principal: i64,
    pub revision: i64,
    pub verifier: Verifier,
}
pub(crate) enum CredentialOperation {
    AnyActive,
    Set {
        principal: i64,
        name: LoginName,
        expected: i64,
        verifier: Verifier,
    },
    Revoke {
        principal: i64,
        expected: i64,
    },
    Inspect {
        principal: i64,
    },
    Find {
        name: LoginName,
    },
    Confirm {
        principal: i64,
        revision: i64,
    },
}
pub(crate) enum CredentialOutcome {
    ActivePresent(bool),
    Status(Option<CredentialStatus>),
    Candidate(Option<Candidate>),
    Confirmed(bool),
}

fn local_principal(principal: PrincipalId) -> Result<i64, CredentialError> {
    i64::try_from(principal.0)
        .ok()
        .filter(|value| *value > 0)
        .ok_or(CredentialError::InvalidRequest)
}
fn local_revision(value: u64, allow_zero: bool) -> Result<i64, CredentialError> {
    i64::try_from(value)
        .ok()
        .filter(|value| allow_zero || *value > 0)
        .ok_or(CredentialError::InvalidRequest)
}

/// Privileged local credential administration and password authentication.
/// Clone one service per installation to share its expensive-work bound.
#[derive(Clone)]
pub struct CredentialService {
    store: StoreClient,
    work: PasswordWork,
    dummy: Arc<Verifier>,
    context: Arc<()>,
    #[cfg(test)]
    after_verify: Arc<std::sync::Mutex<Option<VerifyCheckpoint>>>,
}
impl CredentialService {
    /// Reports only whether local operator password setup/recovery is required.
    /// This privileged discovery observation reveals no account names or counts.
    ///
    /// # Errors
    /// Unavailable/current-state failures deny; no implicit setup is performed.
    pub async fn password_setup_needed(&self) -> Result<bool, CredentialError> {
        match self
            .store
            .credentials(CredentialOperation::AnyActive)
            .await?
        {
            CredentialOutcome::ActivePresent(active) => Ok(!active),
            _ => Err(CredentialError::Integrity),
        }
    }
    /// Creates a shared 1..=16 worker budget and an unusable dummy verifier.
    /// This synchronous startup performs hashing; async hosts need a blocking
    /// startup boundary. No real account/password is created by this method.
    ///
    /// # Errors
    /// Invalid limits or failed library initialization return fixed diagnostics.
    pub fn new(store: StoreClient, maximum: NonZeroU16) -> Result<Self, CredentialError> {
        let work = PasswordWork::new(maximum)?;
        let dummy = std::panic::catch_unwind(|| password_auth::generate_hash(DUMMY_PASSWORD))
            .map_err(|_| CredentialError::PasswordWorkFailed)?;
        let dummy = Arc::new(Verifier::stored(dummy)?);
        dummy.check_scheme()?;
        Ok(Self {
            store,
            work,
            dummy,
            context: Arc::new(()),
            #[cfg(test)]
            after_verify: Arc::new(std::sync::Mutex::new(None)),
        })
    }

    /// Binds/resets an existing principal at an exact expected credential revision.
    /// Expected0 creates; later transitions increment, retaining only current hash.
    ///
    /// # Errors
    /// A lost result can follow commit. Inspect current metadata; never advance
    /// expected revision automatically or assume a stale reset did not commit.
    pub async fn set_password(
        &self,
        principal: PrincipalId,
        name: &LoginName,
        expected_revision: u64,
        password: Password,
    ) -> Result<CredentialStatus, CredentialError> {
        let principal = local_principal(principal)?;
        let expected = local_revision(expected_revision, true)?;
        expected
            .checked_add(1)
            .ok_or(CredentialError::InvalidRequest)?;
        let verifier = self
            .work
            .execute(move || {
                let verifier =
                    Verifier::stored(password_auth::generate_hash(password.0.as_slice()))?;
                drop(password);
                verifier.check_scheme()?;
                Ok(verifier)
            })
            .await?;
        match self
            .store
            .credentials(CredentialOperation::Set {
                principal,
                name: name.clone(),
                expected,
                verifier,
            })
            .await?
        {
            CredentialOutcome::Status(Some(status)) => Ok(status),
            _ => Err(CredentialError::Integrity),
        }
    }

    /// Revokes password authentication without changing data grants or bindings.
    ///
    /// # Errors
    /// Checked-revision conflicts and uncertain writes require inspecting state.
    pub async fn revoke_password(
        &self,
        principal: PrincipalId,
        expected_revision: u64,
    ) -> Result<CredentialStatus, CredentialError> {
        let principal = local_principal(principal)?;
        let expected = local_revision(expected_revision, false)?;
        match self
            .store
            .credentials(CredentialOperation::Revoke {
                principal,
                expected,
            })
            .await?
        {
            CredentialOutcome::Status(Some(status)) => Ok(status),
            _ => Err(CredentialError::Integrity),
        }
    }

    /// Returns current metadata for trusted administration, never a verifier.
    ///
    /// # Errors
    /// Invalid/missing principals, incompatible state and store failures deny.
    pub async fn inspect_password(
        &self,
        principal: PrincipalId,
    ) -> Result<Option<CredentialStatus>, CredentialError> {
        match self
            .store
            .credentials(CredentialOperation::Inspect {
                principal: local_principal(principal)?,
            })
            .await?
        {
            CredentialOutcome::Status(status) => Ok(status),
            _ => Err(CredentialError::Integrity),
        }
    }

    /// Authenticates against current state, with bounded work outside SQLite.
    /// Unknown/revoked names perform dummy verification and always return None.
    /// A successful password is rechecked against current credential revision.
    ///
    /// # Errors
    /// Capacity, unavailable state, malformed schemes and worker failures deny.
    /// No constant-time whole-request or complete remote-abuse claim is made.
    pub async fn authenticate(
        &self,
        name: &LoginName,
        password: Password,
    ) -> Result<Option<AuthenticatedPrincipal>, CredentialError> {
        let candidate = match self
            .store
            .credentials(CredentialOperation::Find { name: name.clone() })
            .await?
        {
            CredentialOutcome::Candidate(candidate) => candidate,
            _ => return Err(CredentialError::Integrity),
        };
        let identity = candidate
            .as_ref()
            .map(|value| (value.principal, value.revision));
        let verifier = candidate.map(|value| value.verifier);
        let dummy = Arc::clone(&self.dummy);
        #[cfg(test)]
        let checkpoint = Arc::clone(&self.after_verify);
        let correct = self
            .work
            .execute(move || {
                let selected = verifier.as_ref().unwrap_or(&dummy);
                selected.check_scheme()?;
                let correct =
                    password_auth::verify_password(password.0.as_slice(), selected.encoded())
                        .is_ok();
                #[cfg(test)]
                {
                    let gate = checkpoint.lock().expect("verification checkpoint").take();
                    if let Some(gate) = gate {
                        gate.wait();
                    }
                }
                drop(password);
                drop(verifier);
                Ok(correct)
            })
            .await?;
        if !correct {
            return Ok(None);
        }
        let Some((principal, revision)) = identity else {
            return Ok(None);
        };
        match self
            .store
            .credentials(CredentialOperation::Confirm {
                principal,
                revision,
            })
            .await?
        {
            CredentialOutcome::Confirmed(true) => Ok(Some(AuthenticatedPrincipal {
                principal: PrincipalId(principal as u128),
                revision: revision as u64,
                context: Arc::clone(&self.context),
            })),
            CredentialOutcome::Confirmed(false) => Ok(None),
            _ => Err(CredentialError::Integrity),
        }
    }

    /// Checks an observation against current state; still not a later effect permit.
    ///
    /// # Errors
    /// Unavailable or incompatible state fails closed.
    pub async fn is_current(
        &self,
        identity: &AuthenticatedPrincipal,
    ) -> Result<bool, CredentialError> {
        // Local numeric IDs are not portable authentication between services.
        if !Arc::ptr_eq(&self.context, &identity.context) {
            return Ok(false);
        }
        match self
            .store
            .credentials(CredentialOperation::Confirm {
                principal: local_principal(identity.principal)?,
                revision: local_revision(identity.revision, false)?,
            })
            .await?
        {
            CredentialOutcome::Confirmed(current) => Ok(current),
            _ => Err(CredentialError::Integrity),
        }
    }
}

enum LocalRequest {
    Set {
        principal: PrincipalId,
        name: LoginName,
        expected: u64,
        password: Password,
    },
    Revoke {
        principal: PrincipalId,
        expected: u64,
    },
    Inspect {
        principal: PrincipalId,
    },
}
fn offline(
    root: &Path,
    request: LocalRequest,
) -> Result<Option<CredentialStatus>, CredentialError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|_| CredentialError::PasswordWorkFailed)?;
    let owner = StoreOwner::open(root, NonZeroU16::new(1).expect("nonzero"))?;
    let service = CredentialService::new(owner.client(), NonZeroU16::new(1).expect("nonzero"));
    match service {
        Ok(service) => {
            let outcome = runtime.block_on(async {
                match request {
                    LocalRequest::Set {
                        principal,
                        name,
                        expected,
                        password,
                    } => service
                        .set_password(principal, &name, expected, password)
                        .await
                        .map(Some),
                    LocalRequest::Revoke {
                        principal,
                        expected,
                    } => service.revoke_password(principal, expected).await.map(Some),
                    LocalRequest::Inspect { principal } => {
                        service.inspect_password(principal).await
                    }
                }
            });
            runtime.block_on(owner.shutdown())?;
            outcome
        }
        Err(error) => {
            runtime.block_on(owner.shutdown())?;
            Err(error)
        }
    }
}

/// Sets a local password and acknowledges store shutdown before returning.
/// The root must already contain the current prepared database.
///
/// # Errors
/// Lost output can follow commit; inspect current revision before recovery.
pub fn set_local_password(
    root: &Path,
    principal: PrincipalId,
    name: &LoginName,
    expected_revision: u64,
    password: Password,
) -> Result<CredentialStatus, CredentialError> {
    local_principal(principal)?;
    local_revision(expected_revision, true)?
        .checked_add(1)
        .ok_or(CredentialError::InvalidRequest)?;
    offline(
        root,
        LocalRequest::Set {
            principal,
            name: name.clone(),
            expected: expected_revision,
            password,
        },
    )?
    .ok_or(CredentialError::Integrity)
}

/// Revokes a local password and acknowledges store shutdown before returning.
///
/// # Errors
/// Invalid selections, conflicts or unconfirmed storage fail closed.
pub fn revoke_local_password(
    root: &Path,
    principal: PrincipalId,
    expected_revision: u64,
) -> Result<CredentialStatus, CredentialError> {
    local_principal(principal)?;
    local_revision(expected_revision, false)?;
    offline(
        root,
        LocalRequest::Revoke {
            principal,
            expected: expected_revision,
        },
    )?
    .ok_or(CredentialError::Integrity)
}

/// Inspects local credential metadata without exposing a login or verifier.
///
/// # Errors
/// Invalid/missing principals and unavailable/incompatible state fail closed.
pub fn inspect_local_password(
    root: &Path,
    principal: PrincipalId,
) -> Result<Option<CredentialStatus>, CredentialError> {
    local_principal(principal)?;
    offline(root, LocalRequest::Inspect { principal })
}

#[cfg(test)]
struct VerifyCheckpoint {
    entered: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}
#[cfg(test)]
impl VerifyCheckpoint {
    fn wait(self) {
        self.entered.send(()).expect("verify observer");
        self.release
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("verify release deadline");
    }
}

#[cfg(test)]
mod tests;
