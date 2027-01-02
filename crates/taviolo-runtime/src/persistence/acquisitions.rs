//! Scoped durable HTTP acquisition input and intent, behind the one store owner.
//!
//! This privileged interface does not authenticate callers, authorize network
//! destinations or start transfers. Source material is encrypted; job metadata
//! contains no URL. Input keys and local IDs are not authentication credentials.

pub use cycles::{
    CalendarDecisionInput, CalendarDecisionPosition, CalendarDecisionReceipt, CalendarPolicy,
    CalendarScheduleId, CalendarScheduleKey, CalendarSchedulePosition, CalendarScheduleRecord,
    CalendarScheduleRef, CalendarScheduleSaved,
};
pub use cycles::{FeedRunReadyCursor, FeedRunReadyPage, FeedRunReadyQuery};
pub use cycles::{Opds2RunReadyCursor, Opds2RunReadyPage, Opds2RunReadyQuery};
pub use cycles::{
    Opds12IdentityReviewInput, Opds12IdentityReviewRecord, Opds12IdentityReviewSaved,
    Opds12OriginalIdentityKind, Opds12ProjectedIdentityResolution, Opds12ProjectedItem,
    Opds12ProjectionInput, Opds12ProjectionRecord, Opds12ProjectionSaved, Opds12PublicationStatus,
    Opds12RepresentationRef, RecurringOpds12HttpItem, RecurringOpds12ItemAdmission,
    ResolvedOpds12Representation,
};
pub use cycles::{Opds12RunReadyCursor, Opds12RunReadyPage, Opds12RunReadyQuery};
pub use cycles::{
    RecurringCalendarSourceBinding, RecurringCalendarSourceBound, RecurringCalendarSourceFamily,
};

mod attempts;
#[cfg(test)]
pub(super) use cycles::feed_run_26_fixture;
#[cfg(test)]
pub(super) use cycles::feed_run_26_upgrade_fixture_on_connection;
#[cfg(test)]
pub(super) use cycles::opds_catalog_29_fixture_on_connection;
#[cfg(test)]
pub(super) use cycles::{opds_admission_fixture, opds_projection_30_fixture_on_connection};
#[cfg(test)]
pub(in crate::persistence) use cycles::{opds_collection_fixture, opds_review_fixture};
mod cooldowns;
pub(super) mod cycles;
#[cfg(test)]
pub(in crate::persistence) use cycles::opds_run_31_fixture;
pub(crate) use cycles::validate_recurring_source_page_input;
pub use cycles::{
    DiscoveryCycleId, DiscoveryCycleKey, DiscoveryCycleOpened, DiscoveryCycleRecord,
    DiscoveryCycleSourceInput, DiscoveryCycleSourceRecord, DiscoveryCycleSourceSaved,
    DiscoveryEligibility, DiscoveryHttpItem, DiscoveryItemAdmission, DiscoveryItemKey,
    DiscoveryPageAdmission, DiscoveryPageEnd, DiscoveryPageInput, DiscoveryPageItemInput,
    DiscoveryPageItemRecord, DiscoveryPageKey, DiscoveryPageRecord, DiscoveryPageRef,
    DiscoveryPageSaved, DiscoverySourceAliasId, DiscoverySourceAliasInput, DiscoverySourceAliasKey,
    DiscoverySourceAliasRecord, DiscoverySourceAliasRef, DiscoverySourceAliasSaved,
    DiscoverySourceId, DiscoverySourceIdentifier, DiscoverySourceNamespace, DiscoverySourceRecord,
    DiscoverySourceRegistered, FeedHostCooldownCleared, FeedHostCooldownId,
    FeedHostCooldownMetadata, FeedHostCooldownPage, FeedRunAdapter, FeedRunAttempt, FeedRunClaim,
    FeedRunClaimDecision, FeedRunClaimLimits, FeedRunCooldown, FeedRunCooldownCleared,
    FeedRunDeferReason, FeedRunLease, FeedRunLeaseStatus, FeedRunMode, FeedRunObserved,
    FeedRunStoppedRecord, FeedSourceConfigurationInput, FeedSourceConfigurationRecord,
    FeedSourceConfigurationRef, FeedSourceConfigurationSaved, IntervalCatchUp,
    IntervalCycleReceipt, IntervalPolicy, IntervalScheduleId, IntervalScheduleKey,
    IntervalSchedulePosition, IntervalScheduleRecord, IntervalScheduleRef, IntervalScheduleSaved,
    Opds2CatalogInput, Opds2CatalogOrigin, Opds2CatalogRecord, Opds2CatalogRef, Opds2CatalogSaved,
    Opds2Collection, Opds2HostCooldownCleared, Opds2HostCooldownId, Opds2HostCooldownMetadata,
    Opds2HostCooldownPage, Opds2IdentityReviewInput, Opds2IdentityReviewRecord,
    Opds2IdentityReviewSaved, Opds2OriginalIdentityKind, Opds2ProjectedIdentityResolution,
    Opds2ProjectedItem, Opds2ProjectionInput, Opds2ProjectionRecord, Opds2ProjectionSaved,
    Opds2PublicationStatus, Opds2RepresentationRef, Opds2RunAdapter, Opds2RunAttempt,
    Opds2RunClaim, Opds2RunClaimDecision, Opds2RunClaimLimits, Opds2RunCooldown,
    Opds2RunCooldownCleared, Opds2RunDeferReason, Opds2RunFailureDisposition, Opds2RunLease,
    Opds2RunLeaseStatus, Opds2RunObserved, Opds2RunStoppedRecord, Opds2SourceConfigurationInput,
    Opds2SourceConfigurationRecord, Opds2SourceConfigurationRef, Opds2SourceConfigurationSaved,
    Opds12DocumentInput, Opds12DocumentOrigin, Opds12DocumentRecord, Opds12DocumentRef,
    Opds12DocumentSaved, Opds12RunAdapter, Opds12RunAttempt, Opds12RunClaim,
    Opds12RunClaimDecision, Opds12RunClaimLimits, Opds12RunDeferReason,
    Opds12RunFailureDisposition, Opds12RunLease, Opds12RunLeaseStatus, Opds12RunStoppedRecord,
    Opds12SourceConfigurationInput, Opds12SourceConfigurationRecord, Opds12SourceConfigurationRef,
    Opds12SourceConfigurationSaved, PendingFeedClaim, PendingFeedClaimDecision,
    PendingFeedClaimLimits, PendingFeedDrained, PendingFeedLease, RecurringAdmissionLimits,
    RecurringCandidateRecord, RecurringCyclePolicyInput, RecurringCyclePolicySaved,
    RecurringCyclePolicySnapshot, RecurringCyclePreferenceInput, RecurringCyclePreferenceSaved,
    RecurringCyclePreferenceSnapshot, RecurringCyclePurpose, RecurringFeedRunId,
    RecurringFeedRunInput, RecurringFeedRunPlanned, RecurringFeedRunRecord,
    RecurringFeedScheduleBinding, RecurringFeedScheduleBound, RecurringHttpItem,
    RecurringItemAdmission, RecurringItemCharge, RecurringObservationRef, RecurringOpds2HttpItem,
    RecurringOpds2ItemAdmission, RecurringOpds2RunId, RecurringOpds2RunInput,
    RecurringOpds2RunPlanned, RecurringOpds2RunRecord, RecurringOpds2ScheduleBinding,
    RecurringOpds2ScheduleBound, RecurringOpds12RunId, RecurringOpds12RunInput,
    RecurringOpds12RunPlanned, RecurringOpds12RunRecord, RecurringOpds12ScheduleBinding,
    RecurringOpds12ScheduleBound, RecurringPageCandidate, RecurringPageInput,
    RecurringPageItemInput, RecurringPageObservation, RecurringPageRecord, RecurringPageSaved,
    RecurringPendingCursor, RecurringPendingPage, RecurringSourceHttpItem,
    RecurringSourceItemAdmission, RecurringSourcePageInput, RecurringSourcePageRecord,
    RecurringSourcePageSaved, ResolvedFeedSourceConfiguration, ResolvedOpds2Catalog,
    ResolvedOpds2SourceConfiguration, ResolvedOpds2SourceRepresentation, ResolvedOpds12Document,
    ResolvedOpds12SourceConfiguration, ResolvedSourceDocument, ResolvedSourceRepresentation,
    SourceAdapterTag, SourceItemMaterialInput, SourceItemMaterialRecord, SourcePublicationInput,
    SourcePublicationStatus, SourceRepresentationInput, SourceRepresentationRef,
};
pub use cycles::{
    Opds12HostCooldownCleared, Opds12HostCooldownId, Opds12HostCooldownMetadata,
    Opds12HostCooldownPage, Opds12RunCooldown, Opds12RunCooldownCleared, Opds12RunObserved,
};
pub(crate) use cycles::{PendingFeedCommand, PendingFeedReply};

pub use cycles::{
    Opds2RunMode, PendingOpds2Claim, PendingOpds2ClaimDecision, PendingOpds2ClaimLimits,
    PendingOpds2Drained, PendingOpds2Lease,
};
pub use cycles::{
    Opds12RunMode, PendingOpds12Claim, PendingOpds12ClaimDecision, PendingOpds12ClaimLimits,
    PendingOpds12Drained, PendingOpds12Lease,
};
pub(crate) use cycles::{PendingOpds2Command, PendingOpds2Reply};
pub(crate) use cycles::{PendingOpds12Command, PendingOpds12Reply};

#[cfg(test)]
pub(in crate::persistence) use cycles::opds_run_31_upgrade_fixture_on_connection;

mod key_file;
mod selection;
pub(crate) mod storage;

pub use attempts::{
    AcquisitionCapacity, AcquisitionClaim, AcquisitionLease, AcquisitionLeaseStatus,
};
pub use cooldowns::{
    SourceCooldownBatch, SourceCooldownDelay, SourceCooldownId, SourceCooldownMetadata,
    SourceCooldownScope,
};
#[cfg(test)]
pub(crate) use cooldowns::{
    TEST_SOURCE_ELIGIBILITY_PLAN, TEST_SOURCE_LIST_PLAN, TEST_SOURCE_LOOKUP_PLAN,
};
pub use selection::{
    AcquisitionScanCursor, AcquisitionSelection, AcquisitionSelectionFailure, HttpClaimWindow,
    SelectionPressure, SourceHost,
};

#[cfg(test)]
pub(super) use cycles::feed_configuration_25_fixture_on_connection;
#[cfg(test)]
pub(super) use cycles::opds2_configuration_28_fixture_on_connection;
#[cfg(test)]
pub(super) use cycles::source_material_24_fixture_on_connection;

use super::local_authority::{self, AuthorityOperation, AuthorityOutcome};
use key_file::KeyFile;
use serde::{Deserialize, Serialize};
use sqlx::{Connection, SqliteConnection};
use std::fmt;
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU128};
use std::path::Path;
pub use taviolo_core::jobs::JobState;
use taviolo_core::jobs::{Job, JobSnapshot};
use taviolo_core::security::{Action, LibraryId, PrincipalId};
use zeroize::Zeroizing;

const MAX_URI: usize = 8192;
const MAX_PLAINTEXT: usize = 32768;
const MAX_CIPHERTEXT: usize = MAX_PLAINTEXT + 40;
const CHECK_MARKER: &[u8] = b"taviolo-acquisition-key-v1:";

/// Bounded owned source address. Debug is redacted; parser/OS copies are not erased.
pub struct SourceUri(Zeroizing<String>);

impl SourceUri {
    /// Reads one bounded UTF8 line from a trusted local producer; no I/O deadline.
    ///
    /// # Errors
    /// Rejects read failure, oversized/multiline/nontext input without retaining it.
    pub fn from_reader(reader: impl std::io::Read) -> Result<Self, AcquisitionError> {
        use std::io::Read;
        let mut bytes = Zeroizing::new(Vec::new());
        reader
            .take((MAX_URI + 3) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| AcquisitionError::InvalidSource)?;
        if bytes.len() > MAX_URI + 2 {
            return Err(AcquisitionError::InvalidSource);
        }
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
        }
        let value = match String::from_utf8(std::mem::take(&mut *bytes)) {
            Ok(value) => value,
            Err(error) => {
                let _wiped = Zeroizing::new(error.into_bytes());
                return Err(AcquisitionError::InvalidSource);
            }
        };
        Self::from_owned(value)
    }
    /// Parses an HTTP(S) source without contacting or authorizing its host.
    ///
    /// # Errors
    /// Rejects empty/oversized/control-bearing, whitespace-padded or invalid URLs.
    pub fn from_owned(value: String) -> Result<Self, AcquisitionError> {
        let value = Zeroizing::new(value);
        if value.is_empty()
            || value.len() > MAX_URI
            || value.trim() != value.as_str()
            || value.chars().any(char::is_control)
        {
            return Err(AcquisitionError::InvalidSource);
        }
        let parsed = url::Url::parse(&value).map_err(|_| AcquisitionError::InvalidSource)?;
        if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
            return Err(AcquisitionError::InvalidSource);
        }
        Ok(Self(value))
    }

    /// Explicit secret exposure for trusted native adapters; never log this value.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for SourceUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SourceUri([REDACTED])")
    }
}

/// One immutable direct-HTTP request. Limits are separate from runtime admission.
pub struct HttpAcquisitionRequest {
    source: SourceUri,
    max_bytes: i64,
    max_attempts: NonZeroU32,
}
impl HttpAcquisitionRequest {
    /// Validates positive representable bytes and a finite 1..65535 attempt budget.
    ///
    /// # Errors
    /// Returns a value-free limit failure; owned source is cleaned up on rejection.
    pub fn new(
        source: SourceUri,
        max_bytes: u64,
        max_attempts: u32,
    ) -> Result<Self, AcquisitionError> {
        let max_bytes = i64::try_from(max_bytes)
            .ok()
            .filter(|value| *value > 0)
            .ok_or(AcquisitionError::InvalidLimits)?;
        let max_attempts = NonZeroU32::new(max_attempts)
            .filter(|value| value.get() <= 65535)
            .ok_or(AcquisitionError::InvalidLimits)?;
        Ok(Self {
            source,
            max_bytes,
            max_attempts,
        })
    }
}
impl fmt::Debug for HttpAcquisitionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpAcquisitionRequest([REDACTED])")
    }
}

/// Principal/library-scoped retry identity, not a credential or content identity.
#[derive(Clone)]
pub struct AcquisitionKey(String);
impl AcquisitionKey {
    /// Accepts 1..64 ASCII letters/digits/`.`/`_`/`-` without normalization.
    ///
    /// # Errors
    /// Rejects invalid input without retaining its value.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(AcquisitionError::InvalidRequestKey);
        }
        Ok(Self(value.to_owned()))
    }
}
impl fmt::Debug for AcquisitionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AcquisitionKey([REDACTED])")
    }
}

/// Positive installation-local storage handle, not an authenticated wire claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcquisitionId(i64);
impl AcquisitionId {
    /// # Errors
    /// Rejects zero or values not representable by the local store.
    pub fn from_u64(value: u64) -> Result<Self, AcquisitionError> {
        i64::try_from(value)
            .ok()
            .filter(|id| *id > 0)
            .map(Self)
            .ok_or(AcquisitionError::InvalidId)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}

/// Safe local metadata; no source URI, key bytes or ciphertext are exposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcquisitionRecord {
    pub id: AcquisitionId,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub max_bytes: u64,
    pub snapshot: JobSnapshot,
    pub created_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcquisitionAdmission {
    pub record: AcquisitionRecord,
    pub replayed: bool,
}

/// One scoped metadata observation. A damaged record never hides later IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcquisitionQueueEntry {
    Record(AcquisitionRecord),
    /// The ID was present, but its metadata could not be validated.
    Blocked(AcquisitionId),
}

/// Ascending local-ID page, bounded to the requested count (at most 255).
/// Pages are live observations, not a snapshot spanning multiple requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcquisitionQueuePage {
    pub entries: Vec<AcquisitionQueueEntry>,
    /// Last returned ID, only when a further ID existed during this read.
    /// `None` means the end observed now; later admissions may extend it.
    pub next_after: Option<AcquisitionId>,
}

/// Fixed diagnostics, never raw paths, URLs, SQL, parser errors or secret bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcquisitionError {
    InvalidOpds2Projection,
    InvalidOpds12Run,
    InvalidOpds12Projection,
    Opds12ProjectionInterface,
    Opds12ProjectionConflict,
    Opds12ResolutionRequired,
    Opds12RunInterface,
    Opds12RunConflict,
    Opds12RunNotFound,
    InvalidOpds2Run,
    Opds2RunInterface,
    Opds2RunConflict,
    Opds2RunNotFound,
    Opds2ProjectionConflict,
    Opds2ResolutionRequired,
    InvalidOpds12Document,
    Opds12DocumentConflict,
    InvalidOpds2Catalog,
    Opds2CatalogConflict,
    InvalidFeedRun,
    FeedRunConflict,
    FeedRunInterface,
    FeedRunNotFound,
    FeedRunObservationRequired,
    FeedRunModeMismatch,
    InvalidSourceConfiguration,
    SourceConfigurationConflict,
    InvalidSourceMaterial,
    SourceMaterialInterface,
    SourceRepresentationStale,
    InvalidSource,
    RecurringCandidateUnavailable,
    RecurringPolicyNotFound,
    RecurringPolicyConflict,
    RecurringInterestDisabled,
    InvalidRecurringPolicy,
    RecurringCycleInterface,
    InvalidLimits,
    InvalidRequestKey,
    InvalidId,
    Denied,
    Conflict,
    Capacity,
    KeyUnavailable,
    Integrity,
    Storage,
    Clock,
    OutcomeUnknown,
    StaleAttempt,
    SourceCooling,
    CooldownNotFound,
    CooldownConflict,
    CycleNotFound,
    CycleConflict,
    CycleClosed,
    CycleBudgetExhausted,
    InvalidDiscoveryIdentifier,
    SourceConflict,
    InvalidDiscoveryPage,
    DiscoveryPageConflict,
    DiscoveryPageUnbound,
    IntervalNotFound,
    IntervalConflict,
    InvalidCalendarPolicy,
    CalendarNotFound,
    CalendarConflict,
    CalendarPlanningRejected,
}
impl fmt::Display for AcquisitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidCalendarPolicy => "invalid bounded calendar policy",
            Self::CalendarNotFound => "calendar schedule not found",
            Self::CalendarConflict => "calendar request conflicts with retained planning state",
            Self::CalendarPlanningRejected => {
                "calendar policy or supported civil range rejects planning"
            }
            Self::Opds12RunInterface => "owned OPDS 1.2 run interface required",
            Self::InvalidOpds12Projection => "invalid bounded OPDS 1.2 projection",
            Self::Opds12ProjectionInterface => "original XML projection interface required",
            Self::Opds12ProjectionConflict => {
                "OPDS 1.2 projection conflicts with original observation"
            }
            Self::Opds12ResolutionRequired => "OPDS 1.2 identity resolution required",
            Self::InvalidOpds12Run => "invalid OPDS 1.2 source run",
            Self::Opds12RunConflict => "OPDS 1.2 source run intent conflicts",
            Self::Opds12RunNotFound => "OPDS 1.2 source run not found",
            Self::Opds2RunInterface => "owned OPDS2 run interface required",
            Self::InvalidOpds2Run => "invalid OPDS2 source run",
            Self::Opds2RunConflict => "OPDS2 source run intent conflicts",
            Self::Opds2RunNotFound => "OPDS2 source run not found",
            Self::InvalidOpds2Projection => "invalid bounded OPDS2 projection or selection",
            Self::Opds2ProjectionConflict => "OPDS2 projection conflicts with original observation",
            Self::Opds2ResolutionRequired => {
                "OPDS2 collection, identity or capture requires explicit resolution"
            }
            Self::InvalidOpds12Document => "invalid bounded supplied OPDS1.2 document",
            Self::Opds12DocumentConflict => "OPDS1.2 document conflicts with original observation",
            Self::InvalidOpds2Catalog => "invalid bounded supplied OPDS2 catalog",
            Self::Opds2CatalogConflict => "OPDS2 catalog conflicts with original observation",
            Self::InvalidFeedRun => "invalid bounded recurring feed run",
            Self::FeedRunConflict => "recurring feed run conflicts with original binding",
            Self::FeedRunInterface => "schedule requires configured feed run interface",
            Self::FeedRunNotFound => "recurring feed run binding is unavailable",
            Self::FeedRunObservationRequired => {
                "recurring feed run requires a complete stopped observation"
            }
            Self::FeedRunModeMismatch => {
                "recurring feed run mode does not match the requested operation"
            }
            Self::InvalidSourceConfiguration => "invalid bounded source configuration",
            Self::SourceConfigurationConflict => {
                "source configuration conflicts with stored revision"
            }
            Self::InvalidSourceMaterial => "invalid bounded source material",
            Self::SourceRepresentationStale => "source representation is no longer current",
            Self::SourceMaterialInterface => "cycle requires complete source-material interface",
            Self::InvalidSource => "invalid acquisition source",
            Self::RecurringCandidateUnavailable => {
                "no eligible uncharged canonical candidate is available"
            }
            Self::RecurringPolicyNotFound => "recurring cycle interest or policy is unavailable",
            Self::RecurringPolicyConflict => {
                "recurring cycle policy conflicts with its original input"
            }
            Self::RecurringInterestDisabled => "recurring interest is disabled for new planning",
            Self::InvalidRecurringPolicy => "recurring cycle policy or budget cannot be resolved",
            Self::RecurringCycleInterface => {
                "interest-bound cycle requires the compound discovery interface"
            }
            Self::InvalidLimits => "invalid acquisition limits",
            Self::InvalidRequestKey => "invalid acquisition request key",
            Self::InvalidId => "invalid acquisition identifier",
            Self::Denied => "acquisition permission denied",
            Self::Conflict => "acquisition request key conflicts with its original input",
            Self::Capacity => "acquisition queue ceiling reached",
            Self::KeyUnavailable => {
                "acquisition key registration unavailable; restore a consistent backup offline"
            }
            Self::Integrity => "acquisition state is incompatible or damaged",
            Self::Storage => "acquisition storage failed",
            Self::Clock => "acquisition clock is invalid",
            Self::OutcomeUnknown => "acquisition outcome unknown; retry the identical request",
            Self::StaleAttempt => "acquisition attempt is stale or unavailable",
            Self::SourceCooling => {
                "source cooldown active; inspect source cooldowns before retrying"
            }
            Self::InvalidDiscoveryPage => "invalid bounded discovery page",
            Self::DiscoveryPageConflict => "discovery page body or position conflicts",
            Self::DiscoveryPageUnbound => "discovery cycle requires a pinned source",
            Self::InvalidDiscoveryIdentifier => "invalid discovery identifier",
            Self::SourceConflict => "discovery source or alias revision conflicts",
            Self::IntervalNotFound => "interval schedule not found",
            Self::IntervalConflict => "interval schedule or planning position conflicts",
            Self::CycleNotFound => "discovery cycle not found",
            Self::CycleConflict => "discovery cycle input conflicts with its original receipt",
            Self::CycleClosed => "discovery cycle is closed",
            Self::CycleBudgetExhausted => "discovery cycle item budget exhausted",
            Self::CooldownNotFound => "source cooldown not found",
            Self::CooldownConflict => {
                "source cooldown changed; inspect before choosing a clear revision"
            }
        })
    }
}
impl std::error::Error for AcquisitionError {}
impl From<sqlx::Error> for AcquisitionError {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}

pub(super) enum AcquisitionOperation {
    Cycle(cycles::CycleOperation),
    SourceGate {
        lease: AcquisitionLease,
        host: SourceHost,
    },
    RecordCooldown(crate::sources::http::SourceCooldownObservation),
    ListCooldowns {
        after: Option<SourceCooldownId>,
        limit: NonZeroU8,
    },
    ClearCooldown {
        id: SourceCooldownId,
        expected: u64,
    },
    Select {
        operator_permits: bool,
        window: HttpClaimWindow,
    },
    CurrentClaim {
        lease: AcquisitionLease,
        operator_permits: bool,
    },
    Claim {
        operator_permits: bool,
        capacity: AcquisitionCapacity,
        lease_seconds: NonZeroU16,
    },
    Renew {
        lease: AcquisitionLease,
        operator_permits: bool,
        lease_seconds: NonZeroU16,
    },
    Recover {
        limit: NonZeroU8,
    },
    Admit {
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: AcquisitionKey,
        request: HttpAcquisitionRequest,
        max_pending: NonZeroU32,
    },
    AdmitAuthenticated {
        session: crate::credentials::sessions::SessionCondition,
        library: LibraryId,
        operator_permits: bool,
        key: AcquisitionKey,
        request: HttpAcquisitionRequest,
        max_pending: NonZeroU32,
    },
    Inspect {
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: AcquisitionId,
    },
    List {
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        after: Option<AcquisitionId>,
        limit: NonZeroU8,
    },
    Cancel {
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: AcquisitionId,
    },
    CancelAuthenticated {
        session: crate::credentials::sessions::SessionCondition,
        library: LibraryId,
        operator_permits: bool,
        id: AcquisitionId,
    },
}
pub(super) enum AcquisitionOutcome {
    Cycle(cycles::CycleOutcome),
    SourceGate(Option<SourceCooldownDelay>),
    Cooldown(SourceCooldownMetadata),
    Cooldowns(SourceCooldownBatch),
    Selected(AcquisitionSelection),
    Claimed(Option<AcquisitionClaim>),
    Renewed(AcquisitionLeaseStatus),
    Recovered(Vec<AcquisitionRecord>),
    Admitted(AcquisitionAdmission),
    Record(Option<AcquisitionRecord>),
    Page(AcquisitionQueuePage),
}

const QUEUE_IDS_SQL: &str = "SELECT id FROM acquisition_jobs WHERE principal_id=? AND library_id=? AND id>? ORDER BY id LIMIT ?";

pub(super) fn valid_scope(principal: PrincipalId, library: LibraryId, permits: bool) -> bool {
    AuthorityOperation::check(principal, library, Action::CreateJob, permits).is_some()
}

struct State {
    material: [u8; 16],
    incarnation: NonZeroU128,
    key_check: Vec<u8>,
    pending: i64,
}

/// Exists only inside the root owner's serial store loop; no independent writer.
pub(super) struct SourceRuntime<'a> {
    root: &'a Path,
    key: Option<KeyFile>,
    audited_material: Option<[u8; 16]>,
    run: Option<NonZeroU128>,
    leases_audited: bool,
}
impl<'a> SourceRuntime<'a> {
    pub(super) fn new(root: &'a Path) -> Self {
        Self {
            root,
            key: None,
            audited_material: None,
            run: None,
            leases_audited: false,
        }
    }

    fn key(&mut self) -> Result<&mut KeyFile, AcquisitionError> {
        self.key.as_mut().ok_or(AcquisitionError::KeyUnavailable)
    }

    async fn ensure(
        &mut self,
        connection: &mut SqliteConnection,
    ) -> Result<State, AcquisitionError> {
        let state = match read_state(connection).await? {
            Some(state) => {
                if self.key.is_none() {
                    self.key = Some(KeyFile::load(self.root)?);
                }
                let check = self
                    .key()?
                    .open(&state.key_check)
                    .map_err(|_| AcquisitionError::KeyUnavailable)?;
                if check.as_slice() != check_plaintext(&state.material).as_slice() {
                    return Err(AcquisitionError::KeyUnavailable);
                }
                state
            }
            None => {
                let orphan_jobs: bool =
                    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM acquisition_jobs)")
                        .fetch_one(&mut *connection)
                        .await?;
                if orphan_jobs {
                    return Err(AcquisitionError::Integrity);
                }
                self.key = None; // A prior registration may have rolled back.
                self.audited_material = None;
                self.key = Some(KeyFile::initialize(self.root)?);
                let material = random_identity()?;
                let incarnation = NonZeroU128::new(u128::from_be_bytes(random_identity()?))
                    .ok_or(AcquisitionError::Storage)?;
                let key_check = self.key()?.seal(&check_plaintext(&material))?;
                let inserted = sqlx::query("INSERT INTO acquisition_state(id,material_id,execution_incarnation,key_check,pending_jobs) VALUES(1,?,?,?,0)")
                    .bind(material.as_slice()).bind(incarnation.get().to_be_bytes().as_slice()).bind(&key_check)
                    .execute(&mut *connection).await?;
                if inserted.rows_affected() != 1 {
                    return Err(AcquisitionError::Integrity);
                }
                State {
                    material,
                    incarnation,
                    key_check,
                    pending: 0,
                }
            }
        };
        if self.audited_material != Some(state.material) {
            let actual: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM acquisition_jobs WHERE phase IN (0,1,2,3)",
            )
            .fetch_one(connection)
            .await?;
            if actual != state.pending {
                return Err(AcquisitionError::Integrity);
            }
            self.audited_material = Some(state.material);
        }
        Ok(state)
    }
}

fn random_identity() -> Result<[u8; 16], AcquisitionError> {
    let mut bytes = [0; 16];
    orion::util::secure_rand_bytes(&mut bytes).map_err(|_| AcquisitionError::Storage)?;
    if bytes == [0; 16] {
        return Err(AcquisitionError::Storage);
    }
    Ok(bytes)
}
fn check_plaintext(material: &[u8; 16]) -> Vec<u8> {
    [CHECK_MARKER, material.as_slice()].concat()
}

async fn read_state(connection: &mut SqliteConnection) -> Result<Option<State>, AcquisitionError> {
    type Raw = (Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>, i64);
    let row: Option<Raw> = sqlx::query_as("SELECT CASE WHEN length(material_id)=16 THEN material_id END, CASE WHEN length(execution_incarnation)=16 THEN execution_incarnation END, CASE WHEN length(key_check) BETWEEN 41 AND 128 THEN key_check END, pending_jobs FROM acquisition_state WHERE id=1")
        .fetch_optional(connection).await?;
    row.map(|(material, incarnation, key_check, pending)| {
        let material = material
            .ok_or(AcquisitionError::Integrity)?
            .try_into()
            .map_err(|_| AcquisitionError::Integrity)?;
        let incarnation: [u8; 16] = incarnation
            .ok_or(AcquisitionError::Integrity)?
            .try_into()
            .map_err(|_| AcquisitionError::Integrity)?;
        if pending < 0 {
            return Err(AcquisitionError::Integrity);
        }
        Ok(State {
            material,
            incarnation: NonZeroU128::new(u128::from_be_bytes(incarnation))
                .ok_or(AcquisitionError::Integrity)?,
            key_check: key_check.ok_or(AcquisitionError::Integrity)?,
            pending,
        })
    })
    .transpose()
}

#[derive(Serialize)]
struct Envelope<'a> {
    schema: u8,
    material: [u8; 16],
    job: i64,
    principal: i64,
    library: i64,
    request_key: &'a str,
    max_bytes: i64,
    max_attempts: u32,
    source: &'a str,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodedEnvelope {
    schema: u8,
    material: [u8; 16],
    job: i64,
    principal: i64,
    library: i64,
    request_key: String,
    max_bytes: i64,
    max_attempts: u32,
    #[serde(deserialize_with = "deserialize_source")]
    source: SourceUri,
}
fn deserialize_source<'de, D: serde::Deserializer<'de>>(input: D) -> Result<SourceUri, D::Error> {
    SourceUri::from_owned(String::deserialize(input)?)
        .map_err(|_| serde::de::Error::custom("invalid stored acquisition source"))
}

pub(super) async fn apply(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: AcquisitionOperation,
) -> Result<AcquisitionOutcome, AcquisitionError> {
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    let outcome = apply_in(&mut transaction, runtime, operation).await;
    match outcome {
        Ok(value) => {
            transaction
                .commit()
                .await
                .map_err(|_| AcquisitionError::OutcomeUnknown)?;
            Ok(value)
        }
        Err(error) => {
            transaction
                .rollback()
                .await
                .map_err(|_| AcquisitionError::OutcomeUnknown)?;
            Err(error)
        }
    }
}

async fn authorize(
    connection: &mut SqliteConnection,
    principal: PrincipalId,
    library: LibraryId,
    permits: bool,
) -> Result<(), AcquisitionError> {
    let check = AuthorityOperation::check(principal, library, Action::CreateJob, permits)
        .ok_or(AcquisitionError::Denied)?;
    match local_authority::apply(connection, check)
        .await
        .map_err(|_| AcquisitionError::Storage)?
    {
        AuthorityOutcome::Allowed(true) => Ok(()),
        AuthorityOutcome::Allowed(false) => Err(AcquisitionError::Denied),
        _ => Err(AcquisitionError::Integrity),
    }
}

async fn apply_in(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: AcquisitionOperation,
) -> Result<AcquisitionOutcome, AcquisitionError> {
    match operation {
        AcquisitionOperation::SourceGate { lease, host } => cooldowns::gate(
            connection,
            runtime,
            lease,
            &host,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        )
        .await
        .map(AcquisitionOutcome::SourceGate),
        AcquisitionOperation::RecordCooldown(proof) => cooldowns::record(
            connection,
            runtime,
            proof,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        )
        .await
        .map(AcquisitionOutcome::Cooldown),
        AcquisitionOperation::ListCooldowns { after, limit } => {
            cooldowns::list(connection, after, limit)
                .await
                .map(AcquisitionOutcome::Cooldowns)
        }
        AcquisitionOperation::ClearCooldown { id, expected } => cooldowns::clear(
            connection,
            id,
            expected,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        )
        .await
        .map(AcquisitionOutcome::Cooldown),
        operation @ (AcquisitionOperation::Claim { .. }
        | AcquisitionOperation::Select { .. }
        | AcquisitionOperation::CurrentClaim { .. }
        | AcquisitionOperation::Renew { .. }
        | AcquisitionOperation::Recover { .. }) => {
            attempts::apply(
                connection,
                runtime,
                operation,
                time::OffsetDateTime::now_utc().unix_timestamp(),
            )
            .await
        }
        AcquisitionOperation::Cycle(operation) => cycles::apply(connection, runtime, operation)
            .await
            .map(AcquisitionOutcome::Cycle),
        AcquisitionOperation::Admit {
            principal,
            library,
            operator_permits,
            key,
            request,
            max_pending,
        } => admit_owned(
            connection,
            runtime,
            HttpAdmission {
                principal,
                library,
                operator_permits,
                key,
                request,
                max_pending,
            },
        )
        .await
        .map(AcquisitionOutcome::Admitted),
        AcquisitionOperation::AdmitAuthenticated {
            session,
            library,
            operator_permits,
            key,
            request,
            max_pending,
        } => {
            let principal =
                authorize_session(connection, session, library, operator_permits).await?;
            admit_owned(
                connection,
                runtime,
                HttpAdmission {
                    principal,
                    library,
                    operator_permits,
                    key,
                    request,
                    max_pending,
                },
            )
            .await
            .map(AcquisitionOutcome::Admitted)
        }
        AcquisitionOperation::List {
            principal,
            library,
            operator_permits,
            after,
            limit,
        } => {
            authorize(connection, principal, library, operator_permits).await?;
            let ids: Vec<i64> = sqlx::query_scalar(QUEUE_IDS_SQL)
                .bind(principal.0 as i64)
                .bind(library.0 as i64)
                .bind(after.map_or(0, |id| id.0))
                .bind(i64::from(limit.get()) + 1)
                .fetch_all(&mut *connection)
                .await?;
            let more = ids.len() > usize::from(limit.get());
            let mut entries = Vec::with_capacity(ids.len().min(usize::from(limit.get())));
            let mut last = None;
            for raw in ids.into_iter().take(usize::from(limit.get())) {
                let id = AcquisitionId::from_u64(
                    u64::try_from(raw).map_err(|_| AcquisitionError::Integrity)?,
                )?;
                let entry = match load_record(connection, principal, library, id).await {
                    Ok(Some(record)) => AcquisitionQueueEntry::Record(record),
                    Ok(None) | Err(AcquisitionError::Integrity) => {
                        AcquisitionQueueEntry::Blocked(id)
                    }
                    Err(error) => return Err(error),
                };
                entries.push(entry);
                last = Some(id);
            }
            Ok(AcquisitionOutcome::Page(AcquisitionQueuePage {
                entries,
                next_after: if more { last } else { None },
            }))
        }
        AcquisitionOperation::Inspect {
            principal,
            library,
            operator_permits,
            id,
        } => {
            authorize(connection, principal, library, operator_permits).await?;
            Ok(AcquisitionOutcome::Record(
                load_record(connection, principal, library, id).await?,
            ))
        }
        AcquisitionOperation::Cancel {
            principal,
            library,
            operator_permits,
            id,
        } => {
            authorize(connection, principal, library, operator_permits).await?;
            cancel(connection, principal, library, id).await
        }
        AcquisitionOperation::CancelAuthenticated {
            session,
            library,
            operator_permits,
            id,
        } => {
            let principal =
                authorize_session(connection, session, library, operator_permits).await?;
            cancel(connection, principal, library, id).await
        }
    }
}

async fn authorize_session(
    connection: &mut SqliteConnection,
    session: crate::credentials::sessions::SessionCondition,
    library: LibraryId,
    operator_permits: bool,
) -> Result<PrincipalId, AcquisitionError> {
    let principal = PrincipalId(session.binding.principal as u128);
    if !super::local_sessions::permits(
        connection,
        session,
        library,
        Action::CreateJob,
        operator_permits,
    )
    .await
    .map_err(|error| match error {
        crate::credentials::sessions::SessionError::Clock => AcquisitionError::Clock,
        crate::credentials::sessions::SessionError::Integrity => AcquisitionError::Integrity,
        _ => AcquisitionError::Storage,
    })? {
        return Err(AcquisitionError::Denied);
    }
    Ok(principal)
}

async fn cancel(
    connection: &mut SqliteConnection,
    principal: PrincipalId,
    library: LibraryId,
    id: AcquisitionId,
) -> Result<AcquisitionOutcome, AcquisitionError> {
    let Some(mut record) = load_record(connection, principal, library, id).await? else {
        return Ok(AcquisitionOutcome::Record(None));
    };
    let mut job = Job::from_snapshot(record.snapshot).map_err(|_| AcquisitionError::Integrity)?;
    if job.request_cancel() {
        let (phase, cancel) = match job.snapshot().state {
            JobState::Cancelled => (5, 0),
            JobState::Cancelling => (2, 0),
            JobState::Reconciling { cancel_requested } => (3, i64::from(cancel_requested)),
            _ => return Err(AcquisitionError::Integrity),
        };
        let changed = sqlx::query("UPDATE acquisition_jobs SET phase=?,cancel_requested=? WHERE id=? AND principal_id=? AND library_id=? AND attempts=?")
                    .bind(phase).bind(cancel).bind(id.0).bind(principal.0 as i64).bind(library.0 as i64).bind(record.snapshot.attempts)
                    .execute(connection).await?;
        if changed.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
        record.snapshot = job.snapshot();
    }
    Ok(AcquisitionOutcome::Record(Some(record)))
}

async fn load_source(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    state: &State,
    record: &AcquisitionRecord,
    request_key: &str,
) -> Result<SourceUri, AcquisitionError> {
    let stored: Option<Option<Vec<u8>>> = sqlx::query_scalar("SELECT CASE WHEN length(ciphertext) BETWEEN 41 AND 32808 THEN ciphertext END FROM acquisition_inputs WHERE job_id=?")
        .bind(record.id.0).fetch_optional(connection).await?;
    let ciphertext = stored.flatten().ok_or(AcquisitionError::Integrity)?;
    let plaintext = runtime.key()?.open(&ciphertext)?;
    let decoded: DecodedEnvelope =
        serde_json::from_slice(&plaintext).map_err(|_| AcquisitionError::Integrity)?;
    if decoded.schema != 1
        || decoded.material != state.material
        || decoded.job != record.id.0
        || decoded.principal != record.principal.0 as i64
        || decoded.library != record.library.0 as i64
        || decoded.request_key != request_key
        || decoded.max_bytes != record.max_bytes as i64
        || decoded.max_attempts != record.snapshot.max_attempts.get()
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(decoded.source)
}

async fn load_record(
    connection: &mut SqliteConnection,
    principal: PrincipalId,
    library: LibraryId,
    id: AcquisitionId,
) -> Result<Option<AcquisitionRecord>, AcquisitionError> {
    type Raw = (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        Option<Vec<u8>>,
    );
    let row: Option<Raw> = sqlx::query_as("SELECT j.id,j.principal_id,j.library_id,j.max_bytes,j.max_attempts,j.attempts,j.phase,j.not_before,j.cancel_requested,j.created_at,CASE WHEN length(s.execution_incarnation)=16 THEN s.execution_incarnation END FROM acquisition_jobs AS j JOIN acquisition_state AS s ON s.id=j.state_id WHERE j.id=? AND j.principal_id=? AND j.library_id=?")
        .bind(id.0).bind(principal.0 as i64).bind(library.0 as i64).fetch_optional(connection).await?;
    row.map(
        |(
            id,
            p,
            l,
            max_bytes,
            max_attempts,
            attempts,
            phase,
            due,
            cancel,
            created_at,
            incarnation,
        )| {
            if p <= 0
                || l <= 0
                || max_bytes <= 0
                || created_at < 0
                || due < 0
                || !(0..=1).contains(&cancel)
                || (phase != 3 && cancel != 0)
            {
                return Err(AcquisitionError::Integrity);
            }
            let max_attempts = u32::try_from(max_attempts)
                .ok()
                .and_then(NonZeroU32::new)
                .filter(|value| value.get() <= 65535)
                .ok_or(AcquisitionError::Integrity)?;
            let attempts = u32::try_from(attempts).map_err(|_| AcquisitionError::Integrity)?;
            let incarnation: [u8; 16] = incarnation
                .ok_or(AcquisitionError::Integrity)?
                .try_into()
                .map_err(|_| AcquisitionError::Integrity)?;
            let state = match phase {
                0 => JobState::Ready { not_before: due },
                1 => JobState::Running,
                2 => JobState::Cancelling,
                3 => JobState::Reconciling {
                    cancel_requested: cancel == 1,
                },
                4 => JobState::Completed,
                5 => JobState::Cancelled,
                6 => JobState::Failed,
                _ => return Err(AcquisitionError::Integrity),
            };
            let id = AcquisitionId::from_u64(
                u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?,
            )?;
            let snapshot = Job::from_snapshot(JobSnapshot {
                id: NonZeroU128::new(id.0 as u128).ok_or(AcquisitionError::Integrity)?,
                incarnation: NonZeroU128::new(u128::from_be_bytes(incarnation))
                    .ok_or(AcquisitionError::Integrity)?,
                attempts,
                max_attempts,
                state,
            })
            .map_err(|_| AcquisitionError::Integrity)?
            .snapshot();
            Ok(AcquisitionRecord {
                id,
                principal: PrincipalId(p as u128),
                library: LibraryId(l as u128),
                max_bytes: max_bytes as u64,
                snapshot,
                created_at,
            })
        },
    )
    .transpose()
}

struct HttpAdmission {
    principal: PrincipalId,
    library: LibraryId,
    operator_permits: bool,
    key: AcquisitionKey,
    request: HttpAcquisitionRequest,
    max_pending: NonZeroU32,
}

async fn admit_owned(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    input: HttpAdmission,
) -> Result<AcquisitionAdmission, AcquisitionError> {
    let HttpAdmission {
        principal,
        library,
        operator_permits,
        key,
        request,
        max_pending,
    } = input;
    authorize(connection, principal, library, operator_permits).await?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let state = runtime.ensure(connection).await?;
    let existing_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM acquisition_jobs WHERE principal_id=? AND library_id=? AND request_key=?",
    )
    .bind(principal.0 as i64)
    .bind(library.0 as i64)
    .bind(&key.0)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some(id) = existing_id {
        let record = load_record(connection, principal, library, AcquisitionId(id))
            .await?
            .ok_or(AcquisitionError::Integrity)?;
        let source = load_source(connection, runtime, &state, &record, &key.0).await?;
        if source.expose_secret() != request.source.expose_secret()
            || record.max_bytes as i64 != request.max_bytes
            || record.snapshot.max_attempts != request.max_attempts
        {
            return Err(AcquisitionError::Conflict);
        }
        return Ok(AcquisitionAdmission {
            record,
            replayed: true,
        });
    }
    if state.pending >= i64::from(max_pending.get()) {
        return Err(AcquisitionError::Capacity);
    }
    let id: i64 = sqlx::query_scalar("INSERT INTO acquisition_jobs(principal_id,library_id,request_key,max_bytes,max_attempts,attempts,phase,not_before,cancel_requested,created_at) VALUES(?,?,?,?,?,0,0,?,0,?) RETURNING id")
                .bind(principal.0 as i64).bind(library.0 as i64).bind(&key.0).bind(request.max_bytes).bind(request.max_attempts.get())
                .bind(now).bind(now).fetch_one(&mut *connection).await?;
    let id = AcquisitionId::from_u64(u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?)?;
    let job = Job::new(
        NonZeroU128::new(id.0 as u128).ok_or(AcquisitionError::Integrity)?,
        state.incarnation,
        request.max_attempts,
        now,
    )
    .map_err(|_| AcquisitionError::Integrity)?;
    let envelope = Envelope {
        schema: 1,
        material: state.material,
        job: id.0,
        principal: principal.0 as i64,
        library: library.0 as i64,
        request_key: &key.0,
        max_bytes: request.max_bytes,
        max_attempts: request.max_attempts.get(),
        source: request.source.expose_secret(),
    };
    let plaintext =
        Zeroizing::new(serde_json::to_vec(&envelope).map_err(|_| AcquisitionError::Integrity)?);
    let ciphertext = runtime.key()?.seal(&plaintext)?;
    let inserted = sqlx::query("INSERT INTO acquisition_inputs(job_id,ciphertext) VALUES(?,?)")
        .bind(id.0)
        .bind(ciphertext)
        .execute(connection)
        .await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(AcquisitionAdmission {
        record: AcquisitionRecord {
            id,
            principal,
            library,
            max_bytes: request.max_bytes as u64,
            snapshot: job.snapshot(),
            created_at: now,
        },
        replayed: false,
    })
}

#[cfg(test)]
pub(super) struct RecurringPendingFixture {
    pub root: tempfile::TempDir,
    pub scope: super::local_authority::ProvisionedScope,
    pub policy: RecurringCyclePolicyInput,
    pub page: RecurringPageInput,
}
#[cfg(test)]
pub(super) fn recurring_pending_fixture() -> RecurringPendingFixture {
    use super::{
        local_authority::{ProvisioningKey, provision_local_scope},
        local_profiles::{ProfileKey, ProfileParent, ProfileResolutionContext},
        recurring_interests::{
            RecurringInterestContext, RecurringInterestInput, RecurringInterestKey,
        },
        store::StoreOwner,
    };
    use std::num::NonZeroU16;
    use taviolo_core::{
        policy::discovery::{
            CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
            InitialBackfill,
        },
        subscriptions::intervals::IntervalCatchUp,
    };
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("pending-unit-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let (policy, page) = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let profile = ProfileParent {
                key: ProfileKey::parse("pending-unit-profile").unwrap(),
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
                    &DiscoverySourceNamespace::parse("pending-unit-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("pending-unit-source").unwrap(),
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
                    &RecurringInterestKey::parse("pending-unit-interest").unwrap(),
                    0,
                    &RecurringInterestInput {
                        source,
                        profile,
                        enabled: true,
                        discovery: DiscoveryPatch {
                            recurring_item_limit: NonZeroU32::new(3),
                            ..DiscoveryPatch::default()
                        },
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
                    &DiscoveryCycleKey::parse("pending-unit-cycle").unwrap(),
                    NonZeroU32::new(3).unwrap(),
                )
                .await
                .unwrap()
                .cycle;
            let policy = RecurringCyclePolicyInput {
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
                        recurring_item_limit: NonZeroU32::new(8).unwrap(),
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
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, policy)
                .await
                .unwrap();
            let page = RecurringPageInput {
                cycle: cycle.id,
                key: DiscoveryPageKey::parse("pending-unit-page").unwrap(),
                expected_previous: 0,
                observed_at: 123,
                end: DiscoveryPageEnd::Exhausted,
                items: ["pending-unit-one", "pending-unit-two"]
                    .iter()
                    .map(|i| RecurringPageItemInput {
                        identifier: super::catalogue::SourceItemIdentifier::parse(i).unwrap(),
                        eligibility: DiscoveryEligibility::Eligible,
                        published_at: None,
                    })
                    .collect(),
            };
            owner.shutdown().await.unwrap();
            (policy, page)
        });
    RecurringPendingFixture {
        root,
        scope,
        policy,
        page,
    }
}

#[cfg(test)]
pub(in crate::persistence) use cycles::{
    opds12_pending_item_fixture, opds12_review_fixture, opds12_run_37_fixture,
};

#[cfg(test)]
mod queue_index_tests {
    use super::*;
    use sqlx::ConnectOptions;

    // Removing the scoped ID index must reintroduce the unbounded temporary sort.
    #[test]
    fn queue_selector_uses_covering_scope_range_without_temporary_sort() {
        let root = tempfile::tempdir().unwrap();
        super::super::prepare_database(root.path()).unwrap();
        let guard = super::super::StateAuthority::try_acquire(root.path()).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new("EXPLAIN QUERY PLAN ");
                query.push(QUEUE_IDS_SQL);
                let rows: Vec<(i64, i64, i64, String)> = query
                    .build_query_as()
                    .bind(1_i64)
                    .bind(1_i64)
                    .bind(0_i64)
                    .bind(256_i64)
                    .fetch_all(&mut connection)
                    .await
                    .unwrap();
                connection.close().await.unwrap();
                assert!(
                    rows.iter().any(|row| row
                        .3
                        .contains("COVERING INDEX acquisition_jobs_scope_id")
                        && row.3.contains("id>?")),
                    "scoped range must avoid sorting the entire queue"
                );
                assert!(rows.iter().all(|row| !row.3.contains("TEMP B-TREE")));
            });
    }
}
