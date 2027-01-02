//! Installation-owned local state with bounded, typed asynchronous requests.
//!
//! This interface is privileged in-process composition, not authentication.
//! Requests acknowledge typed operations on one owned connection; final native
//! closure and root release are acknowledged by shutdown. State must be current.

use super::acquisitions::storage::{ContentOperation, ContentOutcome};
use super::acquisitions::{
    self, AcquisitionAdmission, AcquisitionError, AcquisitionId, AcquisitionKey,
    AcquisitionOperation, AcquisitionOutcome, AcquisitionQueuePage, AcquisitionRecord,
    HttpAcquisitionRequest,
};
use super::catalogue::{CatalogueError, CatalogueOperation, CatalogueOutcome};
use super::local_authority::{
    AuthorityError, AuthorityOperation, AuthorityOutcome, ProvisionedScope, ProvisioningKey,
};
use super::local_profiles::{
    BehaviorProfileExplanation, BehaviorProfileInput, BehaviorProfileSnapshot,
    DiscoveryPreferenceProfileContext, DiscoveryPreferenceProfileExplanation,
    DiscoveryPreferenceProfileInput, DiscoveryPreferenceProfileSnapshot, DiscoveryProfileContext,
    DiscoveryProfileExplanation, DiscoveryProfileInput, DiscoveryProfileSnapshot,
    ProfileExplanation, ProfileKey, ProfileOperation, ProfileOutcome, ProfileResolutionContext,
    ProfileSnapshot, ProfileStoreError,
};
use super::recurring_interests::{InterestOperation, InterestOutcome, RecurringInterestError};
use super::{DatabaseError, sqlite};
use crate::content::ContentError;
use crate::credentials::sessions::{SessionError, SessionOperation, SessionOutcome};
use crate::credentials::{CredentialError, CredentialOperation, CredentialOutcome};
use std::fmt;
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use taviolo_core::security::{Action, LibraryId, PrincipalId};
use tokio::sync::{mpsc, oneshot};

/// Redacted startup/shutdown failures, without source paths or raw SQL errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// Exclusive state ownership could not be acquired.
    Ownership,
    /// A worker thread or local async runtime could not be initialized.
    HostThread,
    /// A filesystem, connection or query operation failed.
    Storage,
    /// Native identity, settings or current migration history is incompatible.
    Integrity,
    /// Connection closure is unconfirmed; ownership remains until process exit.
    ShutdownUnconfirmed,
    /// Worker completion is unconfirmed; restart may be required.
    WorkerPanicked,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ownership => "state store ownership failed",
            Self::HostThread => "state store worker initialization failed",
            Self::Storage => "state store storage failed",
            Self::Integrity => "state store is incompatible",
            Self::ShutdownUnconfirmed => {
                "state store shutdown unconfirmed; process restart required"
            }
            Self::WorkerPanicked => "state store worker panicked; process restart may be required",
        })
    }
}
impl std::error::Error for StoreError {}

impl From<DatabaseError> for StoreError {
    fn from(error: DatabaseError) -> Self {
        match error {
            DatabaseError::Ownership(_) => Self::Ownership,
            DatabaseError::HostThread(_) => Self::HostThread,
            DatabaseError::Sqlite(_) => Self::Storage,
            DatabaseError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            DatabaseError::WorkerPanicked => Self::WorkerPanicked,
            DatabaseError::NativeMismatch
            | DatabaseError::ConfigurationMismatch
            | DatabaseError::ForeignDatabase
            | DatabaseError::Migration(_)
            | DatabaseError::Integrity => Self::Integrity,
        }
    }
}

/// A typed request failure. Unavailable delivery never proves no commit occurred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError<E> {
    /// The bounded queue was full; this request was not admitted.
    Busy,
    /// Admission or result delivery is unavailable; inspect/retry the same tuple.
    Unavailable,
    /// The domain operation failed; uncertainty requires connection replacement.
    Operation(E),
    /// Connection closure was unconfirmed; restart the process before retrying.
    ShutdownUnconfirmed,
}

impl<E: fmt::Display> fmt::Display for RequestError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("state store request queue is full"),
            Self::Unavailable => {
                f.write_str("state store request unavailable; inspect or retry the same operation")
            }
            Self::Operation(error) => write!(f, "state store operation failed: {error}"),
            Self::ShutdownUnconfirmed => {
                f.write_str("state store shutdown unconfirmed; process restart required")
            }
        }
    }
}
impl<E: std::error::Error + 'static> std::error::Error for RequestError<E> {}

pub(super) enum Command {
    Interest(
        InterestOperation,
        oneshot::Sender<Result<InterestOutcome, RequestError<RecurringInterestError>>>,
    ),
    Catalogue(
        CatalogueOperation,
        oneshot::Sender<Result<CatalogueOutcome, RequestError<CatalogueError>>>,
    ),
    Content(
        ContentOperation,
        std::sync::mpsc::SyncSender<Result<ContentOutcome, RequestError<ContentError>>>,
    ),
    Acquisition(
        AcquisitionOperation,
        oneshot::Sender<Result<AcquisitionOutcome, RequestError<AcquisitionError>>>,
    ),
    Session(
        SessionOperation,
        oneshot::Sender<Result<SessionOutcome, RequestError<SessionError>>>,
    ),
    Credential(
        CredentialOperation,
        oneshot::Sender<Result<CredentialOutcome, RequestError<CredentialError>>>,
    ),
    Authority(
        AuthorityOperation,
        oneshot::Sender<Result<AuthorityOutcome, RequestError<AuthorityError>>>,
    ),
    Profile(
        ProfileOperation,
        oneshot::Sender<Result<ProfileOutcome, RequestError<ProfileStoreError>>>,
    ),
    Shutdown,
    #[cfg(test)]
    NativeProbe(NativeProbe),
}

struct Admission {
    sender: mpsc::Sender<Command>,
    shutdown: Option<mpsc::OwnedPermit<Command>>,
    accepting: bool,
}

/// Sole shutdown owner for an installation. Dropping signals cleanup; it does
/// not wait for acknowledgement. Retain this value for the server lifetime.
///
/// ```compile_fail
/// use taviolo_runtime::persistence::store::StoreOwner;
/// fn duplicate(owner: &StoreOwner) -> StoreOwner { owner.clone() }
/// ```
pub struct StoreOwner {
    admission: Arc<Mutex<Admission>>,
    completion: Option<oneshot::Receiver<Result<(), StoreError>>>,
    canonical_root: PathBuf,
    native_content: AtomicBool,
}

/// Cloneable privileged local client, containing neither credentials nor SQL.
#[derive(Clone)]
pub struct StoreClient {
    admission: Arc<Mutex<Admission>>,
}

impl StoreOwner {
    /// Starts ownership and validates current state without creating/migrating.
    ///
    /// This is synchronous startup; async composition needs a blocking boundary.
    /// `queue_capacity` bounds queued work, excluding one executing request and
    /// the separately reserved shutdown slot. No unbounded admission waiters.
    ///
    /// # Errors
    ///
    /// Incompatible state is never upgraded here. Unconfirmed native closure
    /// retains ownership until process exit, including failed startup.
    pub fn open(root: &Path, queue_capacity: NonZeroU16) -> Result<Self, StoreError> {
        let (sender, receiver) = mpsc::channel(usize::from(queue_capacity.get()) + 1);
        let shutdown = sender
            .clone()
            .try_reserve_owned()
            .map_err(|_| StoreError::HostThread)?;
        let admission = Arc::new(Mutex::new(Admission {
            sender,
            shutdown: Some(shutdown),
            accepting: true,
        }));
        let (ready_send, ready) = std::sync::mpsc::channel();
        let (complete, completion) = oneshot::channel();
        sqlite::start_store(root, receiver, ready_send, complete)?;
        let canonical_root = ready.recv().map_err(|_| StoreError::WorkerPanicked)??;
        Ok(Self {
            admission,
            completion: Some(completion),
            canonical_root,
            native_content: AtomicBool::new(false),
        })
    }

    pub(crate) fn content_root(&self) -> &Path {
        &self.canonical_root
    }
    pub(crate) fn content_registration(&self) -> &AtomicBool {
        &self.native_content
    }

    /// Returns a client whose clones cannot prolong ownership after shutdown.
    pub fn client(&self) -> StoreClient {
        StoreClient {
            admission: Arc::clone(&self.admission),
        }
    }

    fn signal_shutdown(&self) {
        // Poison rejects request admission; cleanup must still be signalled.
        let mut admission = self
            .admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        admission.accepting = false;
        if let Some(permit) = admission.shutdown.take() {
            drop(permit.send(Command::Shutdown));
        }
    }

    /// Stops admission, drains accepted work and awaits acknowledged cleanup.
    ///
    /// Cancelling this future never cancels worker cleanup. A future dropped
    /// before its first poll still drops the owner and signals shutdown.
    ///
    /// # Errors
    ///
    /// Unconfirmed close/panic can retain ownership until process exit. Never
    /// delete locks/sidecars or start a second store to work around this.
    pub async fn shutdown(mut self) -> Result<(), StoreError> {
        self.signal_shutdown();
        self.completion
            .take()
            .expect("completion belongs to owner")
            .await
            .map_err(|_| StoreError::WorkerPanicked)?
    }
}
impl Drop for StoreOwner {
    fn drop(&mut self) {
        self.signal_shutdown();
    }
}

impl StoreClient {
    pub(in crate::persistence) fn acquisition_blocking(
        &self,
        operation: AcquisitionOperation,
    ) -> Result<AcquisitionOutcome, RequestError<AcquisitionError>> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Acquisition(operation, reply))?;
        result
            .blocking_recv()
            .map_err(|_| RequestError::Unavailable)?
    }
    pub(crate) async fn current_http_claim(
        &self,
        lease: super::acquisitions::AcquisitionLease,
    ) -> Result<super::acquisitions::AcquisitionClaim, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::CurrentClaim {
                lease,
                operator_permits: true,
            })
            .await?
        {
            AcquisitionOutcome::Claimed(Some(claim)) => Ok(claim),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    #[cfg(test)]
    pub(crate) fn content_without_reply(
        &self,
        operation: ContentOperation,
    ) -> Result<(), RequestError<ContentError>> {
        let (reply, result) = std::sync::mpsc::sync_channel(1);
        self.enqueue(Command::Content(operation, reply))?;
        drop(result);
        Ok(())
    }
    pub(crate) fn content_blocking(
        &self,
        operation: ContentOperation,
    ) -> Result<ContentOutcome, ContentError> {
        // A private single reply and capacity one ensure delivery cannot block
        // the actor; abandoned delivery still runs the admitted transaction.
        let (reply, result) = std::sync::mpsc::sync_channel(1);
        self.enqueue(Command::Content(operation, reply))
            .map_err(ContentError::request)?;
        result
            .recv()
            .map_err(|_| ContentError::Unavailable)?
            .map_err(ContentError::request)
    }
    /// Claims one due authorized HTTP request under trusted operator ceilings.
    ///
    /// Source and lease are delivered only after commit. A lost reply can leave
    /// an active attempt; no physical task is created or stopped by this API.
    ///
    /// # Errors
    /// Returns fixed storage/key/policy failures. Unknown output may follow commit.
    pub async fn claim_http_acquisition(
        &self,
        operator_permits: bool,
        capacity: super::acquisitions::AcquisitionCapacity,
        lease_seconds: std::num::NonZeroU16,
    ) -> Result<Option<super::acquisitions::AcquisitionClaim>, RequestError<AcquisitionError>> {
        if !operator_permits {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        match self
            .acquisition(AcquisitionOperation::Claim {
                operator_permits,
                capacity,
                lease_seconds,
            })
            .await?
        {
            AcquisitionOutcome::Claimed(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    /// Selects at most one useful claim from a bounded, finite admission sweep.
    ///
    /// Host/size/row blocks advance the cursor without reserving attempts. Global
    /// state/key/storage errors remain failures; lost replies may follow commit.
    ///
    /// # Errors
    /// Operator denial, incompatible cursor or uncertain storage leaves no physical task.
    pub async fn select_http_acquisition(
        &self,
        operator_permits: bool,
        window: super::acquisitions::HttpClaimWindow,
    ) -> Result<super::acquisitions::AcquisitionSelection, RequestError<AcquisitionError>> {
        if !operator_permits {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        match self
            .acquisition(AcquisitionOperation::Select {
                operator_permits,
                window,
            })
            .await?
        {
            AcquisitionOutcome::Selected(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    /// Renews an exact current-run attempt and observes cancellation/reconciliation.
    ///
    /// # Errors
    /// Stale ownership, denied current policy or storage failure never frees capacity.
    pub async fn renew_acquisition_lease(
        &self,
        lease: super::acquisitions::AcquisitionLease,
        operator_permits: bool,
        lease_seconds: std::num::NonZeroU16,
    ) -> Result<super::acquisitions::AcquisitionLeaseStatus, RequestError<AcquisitionError>> {
        if !operator_permits {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        match self
            .acquisition(AcquisitionOperation::Renew {
                lease,
                operator_permits,
                lease_seconds,
            })
            .await?
        {
            AcquisitionOutcome::Renewed(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    /// Marks bounded expired, prior-owner or backwards-clock claims for recovery.
    ///
    /// Privileged maintenance, not retry permission or proof of physical stop.
    /// Sources and all slot/byte reservations remain retained.
    ///
    /// # Errors
    /// Invalid persistent state and storage errors fail closed without silent repair.
    pub async fn reconcile_acquisition_leases(
        &self,
        limit: std::num::NonZeroU8,
    ) -> Result<Vec<AcquisitionRecord>, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Recover { limit })
            .await?
        {
            AcquisitionOutcome::Recovered(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    /// Inspects bounded local policy history without revealing source identities.
    ///
    /// # Errors
    /// Unknown cursors and unavailable or inconsistent state are refused.
    pub async fn list_source_cooldowns(
        &self,
        after: Option<acquisitions::SourceCooldownId>,
        limit: std::num::NonZeroU8,
    ) -> Result<acquisitions::SourceCooldownBatch, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::ListCooldowns { after, limit })
            .await?
        {
            AcquisitionOutcome::Cooldowns(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Clears the selected policy only at its exact current revision.
    ///
    /// # Errors
    /// Stale revisions never clear newer feedback. After lost output inspect
    /// current metadata before choosing another revision; no jobs or files change.
    pub async fn clear_source_cooldown(
        &self,
        id: acquisitions::SourceCooldownId,
        expected_revision: u64,
    ) -> Result<acquisitions::SourceCooldownMetadata, RequestError<AcquisitionError>> {
        if expected_revision == 0 || expected_revision >= i64::MAX as u64 {
            return Err(RequestError::Operation(AcquisitionError::InvalidLimits));
        }
        match self
            .acquisition(AcquisitionOperation::ClearCooldown {
                id,
                expected: expected_revision,
            })
            .await?
        {
            AcquisitionOutcome::Cooldown(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) async fn source_cooldown_gate(
        &self,
        lease: acquisitions::AcquisitionLease,
        host: acquisitions::SourceHost,
    ) -> Result<Option<acquisitions::SourceCooldownDelay>, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::SourceGate { lease, host })
            .await?
        {
            AcquisitionOutcome::SourceGate(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) async fn record_source_cooldown(
        &self,
        proof: crate::sources::http::SourceCooldownObservation,
    ) -> Result<acquisitions::SourceCooldownMetadata, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::RecordCooldown(proof))
            .await?
        {
            AcquisitionOutcome::Cooldown(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    #[cfg(test)]
    pub(crate) fn source_cooldown_without_reply(
        &self,
        proof: crate::sources::http::SourceCooldownObservation,
    ) -> Result<(), RequestError<AcquisitionError>> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Acquisition(
            AcquisitionOperation::RecordCooldown(proof),
            reply,
        ))?;
        drop(result);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn pause_for_source_policy_test(
        &self,
        entered: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    ) -> Result<(), RequestError<AcquisitionError>> {
        self.enqueue(Command::NativeProbe(NativeProbe {
            entered,
            release,
            mode: ProbeMode::Close,
        }))
    }

    pub(in crate::persistence) async fn acquisition(
        &self,
        operation: AcquisitionOperation,
    ) -> Result<AcquisitionOutcome, RequestError<AcquisitionError>> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Acquisition(operation, reply))?;
        result.await.map_err(|_| RequestError::Unavailable)?
    }

    /// Commits scoped HTTP input and a ready intent atomically; does not download.
    ///
    /// This is privileged composition, not authentication. The operator supplies
    /// the pending ceiling; user request fields cannot override it. Equal-key
    /// replay checks the exact original input and current grant, even at capacity.
    ///
    /// # Errors
    /// Unavailable/unknown output can follow commit. Retry the identical tuple;
    /// never replace an existing missing/damaged acquisition key automatically.
    pub async fn admit_http_acquisition(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: &AcquisitionKey,
        request: HttpAcquisitionRequest,
        max_pending: NonZeroU32,
    ) -> Result<AcquisitionAdmission, RequestError<AcquisitionError>> {
        if !acquisitions::valid_scope(principal, library, operator_permits) {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        match self
            .acquisition(AcquisitionOperation::Admit {
                principal,
                library,
                operator_permits,
                key: key.clone(),
                request,
                max_pending,
            })
            .await?
        {
            AcquisitionOutcome::Admitted(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    pub(crate) async fn admit_authenticated_acquisition(
        &self,
        session: crate::credentials::sessions::SessionCondition,
        library: LibraryId,
        operator_permits: bool,
        key: &AcquisitionKey,
        request: HttpAcquisitionRequest,
        max_pending: NonZeroU32,
    ) -> Result<AcquisitionAdmission, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::AdmitAuthenticated {
                session,
                library,
                operator_permits,
                key: key.clone(),
                request,
                max_pending,
            })
            .await?
        {
            AcquisitionOutcome::Admitted(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    /// Reads current own-scope metadata without needing/decrypting source material.
    ///
    /// # Errors
    /// Requires current CreateJob grant and operator approval; no foreign row leaks.
    pub async fn inspect_acquisition(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: AcquisitionId,
    ) -> Result<Option<AcquisitionRecord>, RequestError<AcquisitionError>> {
        if !acquisitions::valid_scope(principal, library, operator_permits) {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        match self
            .acquisition(AcquisitionOperation::Inspect {
                principal,
                library,
                operator_permits,
                id,
            })
            .await?
        {
            AcquisitionOutcome::Record(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    /// Observes bounded ascending-ID metadata under the current own-scope grant.
    /// No input key is opened and no job or content is changed. A cursor is a
    /// local position, not an authorization credential or multi-page snapshot.
    ///
    /// # Errors
    /// Current operator permission and CreateJob grant, intact query state and
    /// a live owner are required. Per-record integrity failures are blocked entries.
    pub async fn list_http_acquisitions(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        after: Option<AcquisitionId>,
        limit: NonZeroU8,
    ) -> Result<AcquisitionQueuePage, RequestError<AcquisitionError>> {
        if !acquisitions::valid_scope(principal, library, operator_permits) {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        match self
            .acquisition(AcquisitionOperation::List {
                principal,
                library,
                operator_permits,
                after,
                limit,
            })
            .await?
        {
            AcquisitionOutcome::Page(page) => Ok(page),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    /// Persists best-effort cancellation using core policy; no physical stop claim.
    ///
    /// # Errors
    /// Current own-scope grant is required. Key loss does not prevent cancellation.
    pub async fn cancel_acquisition(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: AcquisitionId,
    ) -> Result<Option<AcquisitionRecord>, RequestError<AcquisitionError>> {
        if !acquisitions::valid_scope(principal, library, operator_permits) {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        match self
            .acquisition(AcquisitionOperation::Cancel {
                principal,
                library,
                operator_permits,
                id,
            })
            .await?
        {
            AcquisitionOutcome::Record(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    pub(crate) async fn cancel_authenticated_acquisition(
        &self,
        session: crate::credentials::sessions::SessionCondition,
        library: LibraryId,
        operator_permits: bool,
        id: AcquisitionId,
    ) -> Result<Option<AcquisitionRecord>, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::CancelAuthenticated {
                session,
                library,
                operator_permits,
                id,
            })
            .await?
        {
            AcquisitionOutcome::Record(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

    pub(crate) async fn sessions(
        &self,
        operation: SessionOperation,
    ) -> Result<SessionOutcome, SessionError> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Session(operation, reply))
            .map_err(SessionError::from)?;
        result
            .await
            .map_err(|_| SessionError::Unavailable)?
            .map_err(SessionError::from)
    }
    pub(crate) async fn credentials(
        &self,
        operation: CredentialOperation,
    ) -> Result<CredentialOutcome, CredentialError> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Credential(operation, reply))
            .map_err(CredentialError::from)?;
        result
            .await
            .map_err(|_| CredentialError::Unavailable)?
            .map_err(CredentialError::from)
    }

    fn enqueue<E>(&self, command: Command) -> Result<(), RequestError<E>> {
        let admission = self
            .admission
            .lock()
            .map_err(|_| RequestError::Unavailable)?;
        if !admission.accepting {
            return Err(RequestError::Unavailable);
        }
        admission
            .sender
            .try_send(command)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => RequestError::Busy,
                mpsc::error::TrySendError::Closed(_) => RequestError::Unavailable,
            })
    }

    async fn authority(
        &self,
        operation: AuthorityOperation,
    ) -> Result<AuthorityOutcome, RequestError<AuthorityError>> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Authority(operation, reply))?;
        result.await.map_err(|_| RequestError::Unavailable)?
    }

    pub(in crate::persistence) async fn interest(
        &self,
        operation: InterestOperation,
    ) -> Result<InterestOutcome, RequestError<RecurringInterestError>> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Interest(operation, reply))?;
        result.await.map_err(|_| RequestError::Unavailable)?
    }

    pub(in crate::persistence) async fn catalogue(
        &self,
        operation: CatalogueOperation,
    ) -> Result<CatalogueOutcome, RequestError<CatalogueError>> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Catalogue(operation, reply))?;
        result.await.map_err(|_| RequestError::Unavailable)?
    }

    async fn profile(
        &self,
        operation: ProfileOperation,
    ) -> Result<ProfileOutcome, RequestError<ProfileStoreError>> {
        let (reply, result) = oneshot::channel();
        self.enqueue(Command::Profile(operation, reply))?;
        result.await.map_err(|_| RequestError::Unavailable)?
    }

    /// Provisions/replays a trusted-local scope in current state. This neither
    /// authenticates a caller nor restores a grant revoked after provisioning.
    ///
    /// # Errors
    /// Busy means no admission. After unavailable/uncertain output, inspect or
    /// retry the identical key; cancellation after admission can follow commit.
    pub async fn provision_local_scope(
        &self,
        key: &ProvisioningKey,
    ) -> Result<ProvisionedScope, RequestError<AuthorityError>> {
        match self
            .authority(AuthorityOperation::Provision(key.clone()))
            .await?
        {
            AuthorityOutcome::Provisioned(scope) => Ok(scope),
            _ => Err(RequestError::Operation(AuthorityError::Integrity)),
        }
    }

    /// Observes exact current scope/operator restrictions; never an effect permit.
    /// Impossible IDs and operator denial return false without admission.
    ///
    /// # Errors
    /// Unavailable, storage and incompatible state fail closed.
    pub async fn check_local_authority(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
        operator_permits: bool,
    ) -> Result<bool, RequestError<AuthorityError>> {
        let Some(operation) =
            AuthorityOperation::check(principal, library, action, operator_permits)
        else {
            return Ok(false);
        };
        match self.authority(operation).await? {
            AuthorityOutcome::Allowed(value) => Ok(value),
            _ => Err(RequestError::Operation(AuthorityError::Integrity)),
        }
    }

    /// Explicitly grants one action to existing local identities.
    ///
    /// Privileged operator composition only; this does not authenticate callers.
    /// Provisioning remains read-only. Returns whether a grant was inserted;
    /// unknown/impossible identities return false without creating them.
    ///
    /// # Errors
    /// Inspect/retry the same grant after uncertain outcomes or lost delivery.
    pub async fn grant_local_action(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
    ) -> Result<bool, RequestError<AuthorityError>> {
        let Some(operation) = AuthorityOperation::grant(principal, library, action) else {
            return Ok(false);
        };
        match self.authority(operation).await? {
            AuthorityOutcome::Granted(value) => Ok(value),
            _ => Err(RequestError::Operation(AuthorityError::Integrity)),
        }
    }

    /// Revokes precisely one grant, preserving immutable retry receipts.
    /// Impossible IDs return false without admission.
    ///
    /// # Errors
    /// Inspect/retry the same grant after uncertain outcomes or lost delivery.
    pub async fn revoke_local_grant(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
    ) -> Result<bool, RequestError<AuthorityError>> {
        let Some(operation) = AuthorityOperation::revoke(principal, library, action) else {
            return Ok(false);
        };
        match self.authority(operation).await? {
            AuthorityOutcome::Revoked(value) => Ok(value),
            _ => Err(RequestError::Operation(AuthorityError::Integrity)),
        }
    }

    /// Appends/replays the same immutable library/key/target/value operation.
    ///
    /// # Errors
    /// Scalar/tuple errors precede admission. After uncertain/lost output, retry
    /// the identical tuple and contents, never advance the expected revision.
    pub async fn revise_local_profile(
        &self,
        library: LibraryId,
        key: &ProfileKey,
        expected_revision: u64,
        parallelism: u16,
    ) -> Result<ProfileSnapshot, RequestError<ProfileStoreError>> {
        let operation = ProfileOperation::revise(library, key, expected_revision, parallelism)
            .map_err(RequestError::Operation)?;
        match self.profile(operation).await? {
            ProfileOutcome::Revised(snapshot) => Ok(snapshot),
            _ => Err(RequestError::Operation(ProfileStoreError::Integrity)),
        }
    }

    /// Explains an exact revision against this call's current operator ceiling.
    /// No history, grant or future permission is changed by the copied result.
    ///
    /// # Errors
    /// Invalid scalar policy precedes admission; unknown selections fail closed.
    pub async fn explain_local_profile(
        &self,
        library: LibraryId,
        key: &ProfileKey,
        revision: u64,
        explicit_parallelism: Option<u16>,
        operator_ceiling: u16,
    ) -> Result<ProfileExplanation, RequestError<ProfileStoreError>> {
        let operation = ProfileOperation::explain(
            library,
            key,
            revision,
            explicit_parallelism,
            operator_ceiling,
        )
        .map_err(RequestError::Operation)?;
        match self.profile(operation).await? {
            ProfileOutcome::Explained(explanation) => Ok(explanation),
            _ => Err(RequestError::Operation(ProfileStoreError::Integrity)),
        }
    }

    /// Appends/replays one typed sparse revision through the existing owner.
    ///
    /// # Errors
    /// Requires current prepared state, exact scoped ancestry and the expected
    /// unified head. After uncertain output retry identical target and payload.
    pub async fn revise_behavior_profile(
        &self,
        library: LibraryId,
        key: &ProfileKey,
        expected: u64,
        input: &BehaviorProfileInput,
    ) -> Result<BehaviorProfileSnapshot, RequestError<ProfileStoreError>> {
        let operation = ProfileOperation::revise_behavior(library, key, expected, input)
            .map_err(RequestError::Operation)?;
        match self.profile(operation).await? {
            ProfileOutcome::BehaviorRevised(snapshot) => Ok(snapshot),
            _ => Err(RequestError::Operation(ProfileStoreError::Integrity)),
        }
    }

    /// Explains one exact legacy/sparse profile with current caller conditions.
    /// No job, grant, source or effective execution snapshot is changed.
    ///
    /// # Errors
    /// Rejects missing/damaged ancestry and current scalar policy violations.
    pub async fn explain_behavior_profile(
        &self,
        library: LibraryId,
        key: &ProfileKey,
        revision: u64,
        context: ProfileResolutionContext,
    ) -> Result<BehaviorProfileExplanation, RequestError<ProfileStoreError>> {
        let operation = ProfileOperation::explain_behavior(library, key, revision, context)
            .map_err(RequestError::Operation)?;
        match self.profile(operation).await? {
            ProfileOutcome::BehaviorExplained(explanation) => Ok(explanation),
            _ => Err(RequestError::Operation(ProfileStoreError::Integrity)),
        }
    }

    /// Appends/replays one composite desired profile through this owned connection.
    ///
    /// # Errors
    /// Requires current state, exact bounded ancestry and the expected unified head.
    pub async fn revise_discovery_profile(
        &self,
        library: LibraryId,
        key: &ProfileKey,
        expected: u64,
        input: &DiscoveryProfileInput,
    ) -> Result<DiscoveryProfileSnapshot, RequestError<ProfileStoreError>> {
        let operation = ProfileOperation::revise_discovery(library, key, expected, input)
            .map_err(RequestError::Operation)?;
        match self.profile(operation).await? {
            ProfileOutcome::DiscoveryRevised(s) => Ok(s),
            _ => Err(RequestError::Operation(ProfileStoreError::Integrity)),
        }
    }
    /// Resolves copied discovery preferences and the existing scalar projection.
    ///
    /// # Errors
    /// Rejects missing/malformed exact ancestry and fresh current policy violations.
    pub async fn explain_discovery_profile(
        &self,
        library: LibraryId,
        key: &ProfileKey,
        requested: u64,
        context: DiscoveryProfileContext,
    ) -> Result<DiscoveryProfileExplanation, RequestError<ProfileStoreError>> {
        let operation = ProfileOperation::explain_discovery(library, key, requested, context)
            .map_err(RequestError::Operation)?;
        match self.profile(operation).await? {
            ProfileOutcome::DiscoveryExplained(e) => Ok(*e),
            _ => Err(RequestError::Operation(ProfileStoreError::Integrity)),
        }
    }
    /// Appends/replays an exact calendar-capable desired revision on this owner.
    /// # Errors
    /// Requires current state and complete same-library bounded ancestry. Retry
    /// the identical target and desired body after an uncertain acknowledgement.
    pub async fn revise_discovery_preference_profile(
        &self,
        library: LibraryId,
        key: &ProfileKey,
        expected: u64,
        input: &DiscoveryPreferenceProfileInput,
    ) -> Result<DiscoveryPreferenceProfileSnapshot, RequestError<ProfileStoreError>> {
        let operation = ProfileOperation::revise_preferences(library, key, expected, input)
            .map_err(RequestError::Operation)?;
        match self.profile(operation).await? {
            ProfileOutcome::PreferencesRevised(s) => Ok(s),
            _ => Err(RequestError::Operation(ProfileStoreError::Integrity)),
        }
    }
    /// Resolves exact interval/calendar intent against fresh caller conditions.
    /// # Errors
    /// Rejects inconsistent ancestry or current bounds without adopting rules,
    /// starting a schedule or obtaining any future effect permission.
    pub async fn explain_discovery_preference_profile(
        &self,
        library: LibraryId,
        key: &ProfileKey,
        requested: u64,
        context: DiscoveryPreferenceProfileContext,
    ) -> Result<DiscoveryPreferenceProfileExplanation, RequestError<ProfileStoreError>> {
        let operation = ProfileOperation::explain_preferences(library, key, requested, context)
            .map_err(RequestError::Operation)?;
        match self.profile(operation).await? {
            ProfileOutcome::PreferencesExplained(s) => Ok(*s),
            _ => Err(RequestError::Operation(ProfileStoreError::Integrity)),
        }
    }
}

#[cfg(test)]
pub(super) struct NativeProbe {
    pub entered: std::sync::mpsc::Sender<()>,
    pub release: std::sync::mpsc::Receiver<()>,
    pub mode: ProbeMode,
}
#[cfg(test)]
pub(super) enum ProbeMode {
    Close,
    FailNextCommit,
    Panic,
    Unconfirmed,
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

#[cfg(test)]
mod catalogue_queue_tests {
    use super::*;
    use crate::persistence::{
        acquisitions::{DiscoverySourceIdentifier, DiscoverySourceNamespace},
        catalogue::SourceItemIdentifier,
        local_authority::{ProvisioningKey, provision_local_scope},
    };
    use std::{
        future::{Future, poll_fn},
        task::Poll,
        time::Duration,
    };
    #[test]
    fn admitted_catalogue_registration_survives_a_dropped_reply_and_exact_retry_recovers_it() {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("catalogue-reply").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let c = owner.client();
                c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                    .await
                    .unwrap();
                let source = c
                    .register_discovery_source(
                        scope.principal,
                        scope.library,
                        true,
                        &DiscoverySourceNamespace::parse("reply-account").unwrap(),
                        &DiscoverySourceIdentifier::parse("reply-source").unwrap(),
                    )
                    .await
                    .unwrap()
                    .source
                    .id;
                let native = SourceItemIdentifier::parse("reply-native-item").unwrap();
                let (entered, entry) = std::sync::mpsc::channel();
                let (release, resume) = std::sync::mpsc::channel();
                c.enqueue::<CatalogueError>(Command::NativeProbe(NativeProbe {
                    entered,
                    release: resume,
                    mode: ProbeMode::Close,
                }))
                .unwrap();
                let reached = entry.recv_timeout(Duration::from_secs(20));
                if reached.is_err() {
                    let _ = release.send(());
                    panic!("owned queue fixture did not reach its gate");
                }
                let mut request = Box::pin(c.register_source_item(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    &native,
                ));
                let readiness =
                    poll_fn(|context| Poll::Ready(request.as_mut().poll(context))).await;
                drop(request);
                release.send(()).unwrap();
                assert!(matches!(readiness, Poll::Pending));
                // The subsequent FIFO query runs after the admitted message whose reply was dropped.
                let found = c
                    .find_source_item(scope.principal, scope.library, true, source, &native)
                    .await
                    .unwrap()
                    .unwrap();
                assert!(found.provenance.is_some());
                let retry = c
                    .register_source_item(scope.principal, scope.library, true, source, &native)
                    .await
                    .unwrap();
                assert!(retry.replayed);
                assert_eq!(retry.item, found.item);
                assert_eq!(retry.identity, found.identity);
                assert_eq!(Some(retry.provenance), found.provenance);
                owner.shutdown().await.unwrap();
            });
        assert!(!root.path().join("acquisition.key").exists());
    }
}

#[cfg(test)]
mod interest_queue_tests {
    use super::*;
    use crate::persistence::{
        acquisitions::{DiscoverySourceIdentifier, DiscoverySourceNamespace},
        local_authority::{ProvisioningKey, provision_local_scope},
        local_profiles::ProfileParent,
        recurring_interests::{RecurringInterestInput, RecurringInterestKey},
    };
    use std::{
        future::{Future, poll_fn},
        task::Poll,
        time::Duration,
    };
    #[test]
    fn admitted_interest_revision_survives_a_dropped_reply_and_recovers_the_exact_original_snapshot()
     {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("interest-reply").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let c = owner.client();
                c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                    .await
                    .unwrap();
                let profile = ProfileParent {
                    key: ProfileKey::parse("reply-profile").unwrap(),
                    revision: 1,
                };
                c.revise_local_profile(scope.library, &profile.key, 0, 2)
                    .await
                    .unwrap();
                let source = c
                    .register_discovery_source(
                        scope.principal,
                        scope.library,
                        true,
                        &DiscoverySourceNamespace::parse("reply-account").unwrap(),
                        &DiscoverySourceIdentifier::parse("reply-source").unwrap(),
                    )
                    .await
                    .unwrap()
                    .source
                    .id;
                let input = RecurringInterestInput {
                    source,
                    profile,
                    enabled: true,
                    discovery: Default::default(),
                };
                let key = RecurringInterestKey::parse("reply-interest").unwrap();
                let (entered, entry) = std::sync::mpsc::channel();
                let (release, resume) = std::sync::mpsc::channel();
                c.enqueue::<RecurringInterestError>(Command::NativeProbe(NativeProbe {
                    entered,
                    release: resume,
                    mode: ProbeMode::Close,
                }))
                .unwrap();
                let reached = entry.recv_timeout(Duration::from_secs(20));
                if reached.is_err() {
                    let _ = release.send(());
                    panic!("owned interest queue did not reach its gate");
                }
                let mut request = Box::pin(c.revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    0,
                    &input,
                ));
                let readiness =
                    poll_fn(|context| Poll::Ready(request.as_mut().poll(context))).await;
                drop(request);
                release.send(()).unwrap();
                assert!(matches!(readiness, Poll::Pending));
                let found = c
                    .find_recurring_interest(scope.principal, scope.library, true, &key)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(found.revision, 1);
                assert_eq!(found.profile, input.profile);
                assert_eq!(found.discovery, input.discovery);
                let replay = c
                    .revise_recurring_interest(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        0,
                        &input,
                    )
                    .await
                    .unwrap();
                assert!(replay.replayed);
                assert_eq!(replay.snapshot, found);
                owner.shutdown().await.unwrap();
            });
        assert!(!root.path().join("acquisition.key").exists());
    }
}

#[cfg(test)]
mod cycle_policy_queue_tests {
    use super::*;
    use crate::persistence::{
        acquisitions::{
            DiscoveryCycleKey, DiscoverySourceIdentifier, DiscoverySourceNamespace,
            RecurringCyclePolicyInput, RecurringCyclePurpose,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
        local_profiles::ProfileParent,
        recurring_interests::{
            RecurringInterestContext, RecurringInterestInput, RecurringInterestKey,
        },
    };
    use std::{
        future::{Future, poll_fn},
        task::Poll,
        time::Duration,
    };
    use taviolo_core::{
        policy::discovery::{
            CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
            InitialBackfill,
        },
        subscriptions::intervals::IntervalCatchUp,
    };
    #[test]
    fn admitted_policy_binding_survives_a_dropped_reply_and_recovers_one_original_source_and_context()
     {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("policy-reply").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let c = owner.client();
                c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                    .await
                    .unwrap();
                let profile = ProfileParent {
                    key: ProfileKey::parse("reply-policy-profile").unwrap(),
                    revision: 1,
                };
                c.revise_local_profile(scope.library, &profile.key, 0, 4)
                    .await
                    .unwrap();
                let source = c
                    .register_discovery_source(
                        scope.principal,
                        scope.library,
                        true,
                        &DiscoverySourceNamespace::parse("reply-policy-account").unwrap(),
                        &DiscoverySourceIdentifier::parse("reply-policy-source").unwrap(),
                    )
                    .await
                    .unwrap()
                    .source
                    .id;
                let interest = c
                    .revise_recurring_interest(
                        scope.principal,
                        scope.library,
                        true,
                        &RecurringInterestKey::parse("reply-policy-interest").unwrap(),
                        0,
                        &RecurringInterestInput {
                            source,
                            profile,
                            enabled: true,
                            discovery: DiscoveryPatch::default(),
                        },
                    )
                    .await
                    .unwrap()
                    .snapshot;
                let cycle = c
                    .open_discovery_cycle(
                        scope.principal,
                        scope.library,
                        true,
                        &DiscoveryCycleKey::parse("reply-policy-cycle").unwrap(),
                        NonZeroU32::new(3).unwrap(),
                    )
                    .await
                    .unwrap()
                    .cycle;
                let input = RecurringCyclePolicyInput {
                    cycle: cycle.id,
                    interest: interest.interest.id,
                    revision: 1,
                    purpose: RecurringCyclePurpose::Recurring,
                    alias: None,
                    context: RecurringInterestContext {
                        parallelism: ProfileResolutionContext {
                            default_parallelism: 2,
                            group_parallelism: None,
                            operation_parallelism: None,
                            operator_ceiling: 8,
                        },
                        default_discovery: DiscoveryPolicy {
                            cadence: DiscoveryCadence {
                                interval_seconds: NonZeroU32::new(300).unwrap(),
                                catch_up: IntervalCatchUp::All,
                            },
                            recurring_item_limit: NonZeroU32::new(3).unwrap(),
                            initial_backfill: InitialBackfill::Disabled,
                            order: CandidateOrder::OldestObserved,
                        },
                        group_discovery: DiscoveryPatch::default(),
                        operation_discovery: DiscoveryPatch::default(),
                        discovery_bounds: DiscoveryBounds {
                            minimum_interval_seconds: NonZeroU32::new(30).unwrap(),
                            max_recurring_items: 16,
                            max_backfill_admissions: 4,
                            max_recent_selection: 64,
                        },
                    },
                };
                let (entered, entry) = std::sync::mpsc::channel();
                let (release, resume) = std::sync::mpsc::channel();
                c.enqueue::<AcquisitionError>(Command::NativeProbe(NativeProbe {
                    entered,
                    release: resume,
                    mode: ProbeMode::Close,
                }))
                .unwrap();
                let reached = entry.recv_timeout(Duration::from_secs(20));
                if reached.is_err() {
                    let _ = release.send(());
                    panic!("owned policy queue did not reach its gate");
                }
                let mut request = Box::pin(c.bind_recurring_cycle_policy(
                    scope.principal,
                    scope.library,
                    true,
                    input,
                ));
                let readiness =
                    poll_fn(|context| Poll::Ready(request.as_mut().poll(context))).await;
                drop(request);
                release.send(()).unwrap();
                assert!(matches!(readiness, Poll::Pending));
                let found = c
                    .inspect_recurring_cycle_policy(scope.principal, scope.library, true, cycle.id)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(found.context, input.context);
                assert_eq!(found.binding.source, source);
                let recovered = c
                    .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                    .await
                    .unwrap();
                assert!(recovered.replayed);
                assert_eq!(recovered.snapshot, found);
                owner.shutdown().await.unwrap();
            });
        assert!(!root.path().join("acquisition.key").exists());
    }
}

#[cfg(test)]
mod compound_pending_queue_tests {
    use super::*;
    use crate::persistence::acquisitions::{
        self, HttpAcquisitionRequest, RecurringAdmissionLimits, RecurringHttpItem,
        RecurringPendingFixture, SourceUri,
    };
    use std::{
        future::{Future, poll_fn},
        task::Poll,
        time::Duration,
    };
    #[test]
    fn admitted_compound_page_and_admission_survive_dropped_replies_and_recover_complete_original_receipts()
     {
        for admit in [false, true] {
            let RecurringPendingFixture {
                root,
                scope,
                policy,
                page,
            } = acquisitions::recurring_pending_fixture();
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(async {
                    let c = owner.client();
                    let recorded = if admit {
                        Some(
                            c.record_recurring_discovery_page(
                                scope.principal,
                                scope.library,
                                true,
                                page.clone(),
                            )
                            .await
                            .unwrap()
                            .page,
                        )
                    } else {
                        None
                    };
                    let limits = RecurringAdmissionLimits {
                        max_pending: NonZeroU32::new(16).unwrap(),
                        discovery_bounds: policy.context.discovery_bounds,
                        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
                    };
                    let request = || {
                        let observed = &recorded.as_ref().unwrap().observations[0];
                        RecurringHttpItem {
                            cycle: policy.cycle,
                            item: observed.item,
                            identity: observed.identity,
                            request_key: acquisitions::AcquisitionKey::parse(
                                "dropped-compound-admission",
                            )
                            .unwrap(),
                            request: HttpAcquisitionRequest::new(
                                SourceUri::from_owned(
                                    "https://fixture.invalid/dropped-pending".into(),
                                )
                                .unwrap(),
                                100,
                                2,
                            )
                            .unwrap(),
                        }
                    };
                    let (entered, entry) = std::sync::mpsc::channel();
                    let (release, resume) = std::sync::mpsc::channel();
                    c.enqueue::<AcquisitionError>(Command::NativeProbe(NativeProbe {
                        entered,
                        release: resume,
                        mode: ProbeMode::Close,
                    }))
                    .unwrap();
                    let reached = entry.recv_timeout(Duration::from_secs(20));
                    if reached.is_err() {
                        let _ = release.send(());
                        panic!("owned compound request did not reach its queue gate")
                    }
                    let readiness = if admit {
                        let mut pending = Box::pin(c.admit_recurring_http_item(
                            scope.principal,
                            scope.library,
                            true,
                            request(),
                            limits,
                        ));
                        let polled = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
                        drop(pending);
                        matches!(polled, Poll::Pending)
                    } else {
                        let mut pending = Box::pin(c.record_recurring_discovery_page(
                            scope.principal,
                            scope.library,
                            true,
                            page.clone(),
                        ));
                        let polled = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
                        drop(pending);
                        matches!(polled, Poll::Pending)
                    };
                    release.send(()).unwrap();
                    assert!(readiness);
                    let found = c
                        .inspect_recurring_discovery_page_head(
                            scope.principal,
                            scope.library,
                            true,
                            policy.cycle,
                        )
                        .await
                        .unwrap()
                        .unwrap();
                    assert_eq!(found.observations.len(), 2);
                    assert_eq!(found.candidates.len(), 2);
                    assert_eq!(found.policy.context, policy.context);
                    if admit {
                        let charge = found.candidates[0].cycle_admission.unwrap();
                        assert_eq!(charge.ordinal.get(), 1);
                        let replay = c
                            .admit_recurring_http_item(
                                scope.principal,
                                scope.library,
                                true,
                                request(),
                                limits,
                            )
                            .await
                            .unwrap();
                        assert!(replay.replayed);
                        assert_eq!(replay.charge, charge);
                        assert_eq!(
                            c.inspect_recurring_pending(
                                scope.principal,
                                scope.library,
                                true,
                                policy.interest,
                                None,
                                NonZeroU16::new(16).unwrap()
                            )
                            .await
                            .unwrap()
                            .items
                            .len(),
                            1
                        );
                    } else {
                        let replay = c
                            .record_recurring_discovery_page(
                                scope.principal,
                                scope.library,
                                true,
                                page,
                            )
                            .await
                            .unwrap();
                        assert!(replay.replayed);
                        assert_eq!(replay.page, found);
                        assert_eq!(
                            c.inspect_recurring_pending(
                                scope.principal,
                                scope.library,
                                true,
                                policy.interest,
                                None,
                                NonZeroU16::new(16).unwrap()
                            )
                            .await
                            .unwrap()
                            .items
                            .len(),
                            2
                        );
                    }
                    owner.shutdown().await.unwrap();
                });
            assert_eq!(root.path().join("acquisition.key").exists(), admit);
        }
    }
}

#[cfg(test)]
#[path = "store_source_material_tests.rs"]
mod source_material_queue_tests;

#[cfg(test)]
#[path = "store_feed_configuration_tests.rs"]
mod feed_configuration_queue_tests;

#[cfg(test)]
#[path = "store_feed_run_tests.rs"]
pub(in crate::persistence) mod feed_run_queue_tests;

#[cfg(test)]
#[path = "store_opds12_admission_tests.rs"]
mod opds12_admission_queue_tests;
#[cfg(test)]
#[path = "store_opds12_document_tests.rs"]
mod opds12_document_queue_tests;
#[cfg(test)]
#[path = "store_opds_admission_tests.rs"]
mod opds2_admission_queue_tests;
#[cfg(test)]
#[path = "store_opds_catalog_tests.rs"]
mod opds2_catalog_queue_tests;
#[cfg(test)]
#[path = "store_opds_configuration_tests.rs"]
mod opds2_configuration_queue_tests;

#[cfg(test)]
#[path = "store_opds_run_tests.rs"]
mod opds_run_ownership_queue_tests;

#[cfg(test)]
#[path = "store_opds_collection_tests.rs"]
mod opds_collection_tests;

#[cfg(test)]
#[path = "store_opds12_configuration_tests.rs"]
mod opds12_configuration_queue_tests;

#[cfg(test)]
#[path = "store_opds12_run_tests.rs"]
mod opds12_run_queue_tests;

#[cfg(test)]
#[path = "store_opds12_review_tests.rs"]
mod opds12_review_queue_tests;

#[cfg(test)]
#[path = "store_opds12_pending_tests.rs"]
mod opds12_pending_queue_tests;
