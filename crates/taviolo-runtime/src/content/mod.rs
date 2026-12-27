//! Blocking native storage under a borrowed installation owner.
//!
//! File/hash work runs on the caller's owned blocking context, never on SQLite's
//! actor. No background native task or mutable file handle escapes this API.

mod files;
pub use files::{AssetReader, LocalContent, PublishedStage, SealedStage, StageWriter};

use crate::persistence::acquisitions::AcquisitionId;
use crate::persistence::acquisitions::storage::StagePlan;
use crate::persistence::acquisitions::{AcquisitionLease, AcquisitionRecord};
use crate::persistence::store::RequestError;
use std::fmt;
use taviolo_core::security::{LibraryId, PrincipalId};

pub const MAX_CHUNK: usize = 256 * 1024;

/// Positive installation-local asset handle; not an authenticated wire identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredAssetId(i64);
impl StoredAssetId {
    /// # Errors
    /// Rejects zero and values outside the local database range.
    pub fn from_u64(value: u64) -> Result<Self, ContentError> {
        i64::try_from(value)
            .ok()
            .filter(|id| *id > 0)
            .map(Self)
            .ok_or(ContentError::InvalidLimits)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}

/// Immutable metadata from a past verified native observation, not perpetual integrity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredAsset {
    pub id: StoredAssetId,
    pub library: LibraryId,
    pub created_by: PrincipalId,
    pub byte_length: u64,
    pub sha256: [u8; 32],
    pub verified_at: i64,
}

/// A bounded read chunk. Earlier chunks are unverified until the final observation.
pub struct AssetChunk {
    bytes: Vec<u8>,
    offset: u64,
    verified: bool,
}
impl AssetChunk {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    #[must_use]
    pub fn offset(&self) -> u64 {
        self.offset
    }
    #[must_use]
    pub fn verified(&self) -> bool {
        self.verified
    }
}
impl fmt::Debug for AssetChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AssetChunk([REDACTED])")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetVerification {
    pub asset: StoredAsset,
    pub observed_at: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveryFailure {
    pub job: AcquisitionId,
    pub error: ContentError,
}
#[derive(Debug)]
pub struct RecoveryBatch {
    pub completed: Vec<StoredAsset>,
    pub blocked: Vec<RecoveryFailure>,
    pub last_examined: Option<AcquisitionId>,
}

/// Explicit policy for a stopped native attempt; never a successful-byte receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartialDisposition {
    Fail,
    RetryAt { not_before: i64 },
}
/// Historical result for exactly one retired attempt, even after a later retry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartialReconciliation {
    pub record: AcquisitionRecord,
    pub retained_reservation_bytes: u64,
}
#[derive(Debug)]
pub struct PartialRecoveryBatch {
    pub reconciled: Vec<PartialReconciliation>,
    pub blocked: Vec<RecoveryFailure>,
    pub last_examined: Option<AcquisitionId>,
}

/// Installation-local stage selector. Every operation validates its retirement record.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RetiredStageId([u8; 16]);
impl RetiredStageId {
    /// Parses an installation-local selector, not a credential or deletion permit.
    ///
    /// # Errors
    /// Requires exactly32 lowercase ASCII hex digits encoding a nonzero ID.
    pub fn parse(value: &str) -> Result<Self, ContentError> {
        if value.len() != 32 || !value.bytes().all(|v| matches!(v,b'0'..=b'9'|b'a'..=b'f')) {
            return Err(ContentError::InvalidLimits);
        }
        let value = u128::from_str_radix(value, 16).map_err(|_| ContentError::InvalidLimits)?;
        Self::from_bytes(value.to_be_bytes())
    }
    pub(crate) fn from_bytes(value: [u8; 16]) -> Result<Self, ContentError> {
        if value == [0; 16] {
            return Err(ContentError::InvalidLimits);
        }
        Ok(Self(value))
    }
    pub(crate) fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}
impl fmt::Display for RetiredStageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
impl fmt::Debug for RetiredStageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeCleanupState {
    Unrequested,
    Pending,
    Confirmed,
}

/// Immutable receipt observations; not evidence of filesystem presence or free space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetiredPartial {
    pub id: RetiredStageId,
    pub job: AcquisitionId,
    pub generation: std::num::NonZeroU16,
    pub reservation_bytes: u64,
    pub retained_reservation_bytes: u64,
    pub cleanup: NativeCleanupState,
}
#[derive(Debug)]
pub struct RetiredPartialBatch {
    pub entries: Vec<RetiredPartial>,
    pub last_examined: Option<RetiredStageId>,
}

/// Historical namespace-removal observation, not proof of reclaimed disk space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartialCleanup {
    pub lease: AcquisitionLease,
    pub released_reservation_bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartialCleanupFailure {
    pub lease: AcquisitionLease,
    pub error: ContentError,
}
#[derive(Debug)]
pub struct PartialCleanupBatch {
    pub cleaned: Vec<PartialCleanup>,
    pub blocked: Vec<PartialCleanupFailure>,
    pub last_examined: Option<AcquisitionLease>,
}

pub(crate) struct NativeCleanupRequest {
    lease: AcquisitionLease,
    root: crate::persistence::acquisitions::storage::RootRecord,
    activity: std::sync::Arc<files::NativeActivity>,
}
impl NativeCleanupRequest {
    pub(crate) fn is_bound(&self) -> bool {
        self.activity.matches(self.lease, self.root)
    }
    pub(crate) fn lease(&self) -> AcquisitionLease {
        self.lease
    }
    pub(crate) fn root(&self) -> crate::persistence::acquisitions::storage::RootRecord {
        self.root
    }
    pub(crate) fn hold(&self) -> std::sync::Arc<files::NativeActivity> {
        std::sync::Arc::clone(&self.activity)
    }
}
/// Constructed after the native adapter has observed absence under exact exclusion.
pub(crate) struct NativeCleanupProof {
    request: NativeCleanupRequest,
    stage_id: [u8; 16],
}
impl NativeCleanupProof {
    pub(crate) fn request(&self) -> &NativeCleanupRequest {
        &self.request
    }
    pub(crate) fn stage_id(&self) -> [u8; 16] {
        self.stage_id
    }
}

/// Value-free diagnostics; no paths, SQL, URLs, bytes or underlying error chains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentError {
    InvalidLimits,
    InvalidChunk,
    Denied,
    NotFound,
    Busy,
    Unavailable,
    ShutdownUnconfirmed,
    Storage,
    OutcomeUnknown,
    StaleAttempt,
    Cancelled,
    Integrity,
    IdentityMismatch,
    Filesystem,
    StorageFull,
    MissingContent,
    TooLarge,
    OffsetConflict,
    Conflict,
    RecoveryRequired,
    Clock,
}
impl fmt::Display for ContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLimits => "invalid native content limits",
            Self::InvalidChunk => "invalid native content chunk",
            Self::Denied => "native content permission denied",
            Self::NotFound => "native content not found",
            Self::Busy => "native content capacity unavailable",
            Self::Unavailable => "native content owner unavailable",
            Self::ShutdownUnconfirmed => "native content shutdown unconfirmed; restart the process",
            Self::Storage => "native content database operation failed",
            Self::OutcomeUnknown => {
                "native content outcome unknown; inspect or recover the original attempt"
            }
            Self::StaleAttempt => "native content attempt is stale or unavailable",
            Self::Cancelled => "native content ingestion was cancelled",
            Self::Integrity => "native content integrity check failed",
            Self::IdentityMismatch => {
                "native storage identity unavailable; restore a consistent backup offline"
            }
            Self::Filesystem => "native content filesystem operation failed",
            Self::StorageFull => "native content storage is full",
            Self::MissingContent => "native content file is missing",
            Self::TooLarge => "native content exceeds its byte limit",
            Self::OffsetConflict => "native content offset or replay conflicts",
            Self::Conflict => "native partial reconciliation conflicts",
            Self::RecoveryRequired => "native content requires explicit recovery",
            Self::Clock => "native content clock is invalid",
        })
    }
}
impl std::error::Error for ContentError {}
impl From<sqlx::Error> for ContentError {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}
impl ContentError {
    pub(crate) fn request(error: RequestError<Self>) -> Self {
        match error {
            RequestError::Operation(error) => error,
            RequestError::Busy => Self::Busy,
            RequestError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            RequestError::Unavailable => Self::Unavailable,
        }
    }
    pub(crate) fn io(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::NotFound => Self::MissingContent,
            std::io::ErrorKind::StorageFull => Self::StorageFull,
            _ => Self::Filesystem,
        }
    }
}

/// Only the native adapter can create this after stopped writer and file verification.
pub(crate) struct NativeProof {
    plan: StagePlan,
    recovery: bool,
}
impl NativeProof {
    pub(crate) fn plan(&self) -> StagePlan {
        self.plan
    }
    pub(crate) fn recovery(&self) -> bool {
        self.recovery
    }
}

/// Constructed only while the exact native activity is exclusively registered.
pub(crate) struct NativeStoppedProof {
    lease: AcquisitionLease,
    root: crate::persistence::acquisitions::storage::RootRecord,
    disposition: PartialDisposition,
    activity: std::sync::Arc<files::NativeActivity>,
}
impl NativeStoppedProof {
    pub(crate) fn is_bound(&self) -> bool {
        self.activity.matches(self.lease, self.root)
    }
    pub(crate) fn lease(&self) -> AcquisitionLease {
        self.lease
    }
    pub(crate) fn root(&self) -> crate::persistence::acquisitions::storage::RootRecord {
        self.root
    }
    pub(crate) fn disposition(&self) -> PartialDisposition {
        self.disposition
    }
    pub(crate) fn hold(&self) -> std::sync::Arc<files::NativeActivity> {
        std::sync::Arc::clone(&self.activity)
    }
}
