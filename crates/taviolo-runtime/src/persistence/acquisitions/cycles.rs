//! Scoped logical-item charges through the existing acquisition transaction.

pub use feed_runs::{FeedRunReadyCursor, FeedRunReadyPage, FeedRunReadyQuery};
pub use opds_runs::{Opds2RunReadyCursor, Opds2RunReadyPage, Opds2RunReadyQuery};
pub use opds12_runs::{Opds12RunReadyCursor, Opds12RunReadyPage, Opds12RunReadyQuery};
mod feed_runs;
mod opds12_runs;
mod opds_runs;
#[cfg(test)]
pub(in crate::persistence) use opds_runs::opds_run_31_fixture;
#[cfg(test)]
pub(in crate::persistence) use pending::{opds_collection_fixture, opds_review_fixture};
mod source_capacity;
mod source_restrictions;
pub(in crate::persistence) use feed_runs::feed_host_restriction;
#[cfg(test)]
pub(in crate::persistence) use feed_runs::feed_run_26_fixture;
#[cfg(test)]
pub(in crate::persistence) use feed_runs::feed_run_26_upgrade_fixture_on_connection;
pub(crate) use feed_runs::{PendingFeedCommand, PendingFeedReply};

pub use opds_runs::{
    Opds2RunMode, PendingOpds2Claim, PendingOpds2ClaimDecision, PendingOpds2ClaimLimits,
    PendingOpds2Drained, PendingOpds2Lease,
};
pub(crate) use opds_runs::{PendingOpds2Command, PendingOpds2Reply};
pub use opds12_runs::{
    Opds12HostCooldownCleared, Opds12HostCooldownId, Opds12HostCooldownMetadata,
    Opds12HostCooldownPage, Opds12RunCooldown, Opds12RunCooldownCleared, Opds12RunObserved,
};
pub use opds12_runs::{
    Opds12RunAdapter, Opds12RunAttempt, Opds12RunClaim, Opds12RunClaimDecision,
    Opds12RunClaimLimits, Opds12RunDeferReason, Opds12RunFailureDisposition, Opds12RunLease,
    Opds12RunLeaseStatus, Opds12RunStoppedRecord, RecurringOpds12RunId, RecurringOpds12RunInput,
    RecurringOpds12RunPlanned, RecurringOpds12RunRecord, RecurringOpds12ScheduleBinding,
    RecurringOpds12ScheduleBound,
};

#[cfg(test)]
pub(in crate::persistence) use opds_runs::opds_run_31_upgrade_fixture_on_connection;

pub(in crate::persistence) use opds_runs::opds2_host_restriction;
pub use opds_runs::{
    Opds2HostCooldownCleared, Opds2HostCooldownId, Opds2HostCooldownMetadata,
    Opds2HostCooldownPage, Opds2RunAdapter, Opds2RunAttempt, Opds2RunClaim, Opds2RunClaimDecision,
    Opds2RunClaimLimits, Opds2RunCooldown, Opds2RunCooldownCleared, Opds2RunDeferReason,
    Opds2RunFailureDisposition, Opds2RunLease, Opds2RunLeaseStatus, Opds2RunObserved,
    Opds2RunStoppedRecord, RecurringOpds2RunId, RecurringOpds2RunInput, RecurringOpds2RunPlanned,
    RecurringOpds2RunRecord, RecurringOpds2ScheduleBinding, RecurringOpds2ScheduleBound,
};
pub(in crate::persistence) use opds12_runs::opds12_host_restriction;
mod calendar_sources;
mod calendars;
pub use calendar_sources::{
    RecurringCalendarSourceBinding, RecurringCalendarSourceBound, RecurringCalendarSourceFamily,
};
mod intervals;
pub use calendars::{
    CalendarDecisionInput, CalendarDecisionPosition, CalendarDecisionReceipt, CalendarPolicy,
    CalendarScheduleId, CalendarScheduleKey, CalendarSchedulePosition, CalendarScheduleRecord,
    CalendarScheduleRef, CalendarScheduleSaved,
};
pub use feed_runs::{
    FeedHostCooldownCleared, FeedHostCooldownId, FeedHostCooldownMetadata, FeedHostCooldownPage,
    FeedRunAdapter, FeedRunAttempt, FeedRunClaim, FeedRunClaimDecision, FeedRunClaimLimits,
    FeedRunCooldown, FeedRunCooldownCleared, FeedRunDeferReason, FeedRunLease, FeedRunLeaseStatus,
    FeedRunMode, FeedRunObserved, FeedRunStoppedRecord, PendingFeedClaim, PendingFeedClaimDecision,
    PendingFeedClaimLimits, PendingFeedDrained, PendingFeedLease, RecurringFeedRunId,
    RecurringFeedRunInput, RecurringFeedRunPlanned, RecurringFeedRunRecord,
    RecurringFeedScheduleBinding, RecurringFeedScheduleBound,
};
mod pending;
pub use pending::{
    Opds12IdentityReviewInput, Opds12IdentityReviewRecord, Opds12IdentityReviewSaved,
    Opds12OriginalIdentityKind, Opds12ProjectedIdentityResolution, Opds12ProjectedItem,
    Opds12ProjectionInput, Opds12ProjectionRecord, Opds12ProjectionSaved, Opds12PublicationStatus,
    Opds12RepresentationRef, RecurringOpds12HttpItem, RecurringOpds12ItemAdmission,
    ResolvedOpds12Representation,
};

pub use pending::{
    Opds2Collection, Opds2IdentityReviewInput, Opds2IdentityReviewRecord, Opds2IdentityReviewSaved,
    Opds2OriginalIdentityKind, Opds2ProjectedIdentityResolution, Opds2ProjectedItem,
    Opds2ProjectionInput, Opds2ProjectionRecord, Opds2ProjectionSaved, Opds2PublicationStatus,
    Opds2RepresentationRef, RecurringAdmissionLimits, RecurringCandidateRecord, RecurringHttpItem,
    RecurringItemAdmission, RecurringItemCharge, RecurringObservationRef, RecurringOpds2HttpItem,
    RecurringOpds2ItemAdmission, RecurringPageCandidate, RecurringPageInput,
    RecurringPageItemInput, RecurringPageObservation, RecurringPageRecord, RecurringPageSaved,
    RecurringPendingCursor, RecurringPendingPage, RecurringSourceHttpItem,
    RecurringSourceItemAdmission, RecurringSourcePageInput, RecurringSourcePageRecord,
    RecurringSourcePageSaved, ResolvedOpds2SourceRepresentation, ResolvedSourceDocument,
    ResolvedSourceRepresentation, SourceAdapterTag, SourceItemMaterialInput,
    SourceItemMaterialRecord, SourcePublicationInput, SourcePublicationStatus,
    SourceRepresentationInput, SourceRepresentationRef,
};
#[cfg(test)]
pub(in crate::persistence) use pending::{
    opds_admission_fixture, opds_projection_30_fixture_on_connection,
};
mod recurring_policy;
pub use recurring_policy::{
    RecurringCyclePolicyInput, RecurringCyclePolicySaved, RecurringCyclePolicySnapshot,
    RecurringCyclePreferenceInput, RecurringCyclePreferenceSaved, RecurringCyclePreferenceSnapshot,
    RecurringCyclePurpose,
};
mod pages;
pub use pages::{
    DiscoveryEligibility, DiscoveryPageAdmission, DiscoveryPageEnd, DiscoveryPageInput,
    DiscoveryPageItemInput, DiscoveryPageItemRecord, DiscoveryPageKey, DiscoveryPageRecord,
    DiscoveryPageRef, DiscoveryPageSaved,
};
mod sources;
pub use intervals::{
    IntervalCatchUp, IntervalCycleReceipt, IntervalPolicy, IntervalScheduleId, IntervalScheduleKey,
    IntervalSchedulePosition, IntervalScheduleRecord, IntervalScheduleRef, IntervalScheduleSaved,
};
pub use sources::{
    DiscoveryCycleSourceInput, DiscoveryCycleSourceRecord, DiscoveryCycleSourceSaved,
    DiscoverySourceAliasId, DiscoverySourceAliasInput, DiscoverySourceAliasKey,
    DiscoverySourceAliasRecord, DiscoverySourceAliasRef, DiscoverySourceAliasSaved,
    DiscoverySourceId, DiscoverySourceIdentifier, DiscoverySourceNamespace, DiscoverySourceRecord,
    DiscoverySourceRegistered, FeedSourceConfigurationInput, FeedSourceConfigurationRecord,
    FeedSourceConfigurationRef, FeedSourceConfigurationSaved, Opds2CatalogInput,
    Opds2CatalogOrigin, Opds2CatalogRecord, Opds2CatalogRef, Opds2CatalogSaved,
    Opds2SourceConfigurationInput, Opds2SourceConfigurationRecord, Opds2SourceConfigurationRef,
    Opds2SourceConfigurationSaved, Opds12DocumentInput, Opds12DocumentOrigin, Opds12DocumentRecord,
    Opds12DocumentRef, Opds12DocumentSaved, Opds12SourceConfigurationInput,
    Opds12SourceConfigurationRecord, Opds12SourceConfigurationRef, Opds12SourceConfigurationSaved,
    ResolvedFeedSourceConfiguration, ResolvedOpds2Catalog, ResolvedOpds2SourceConfiguration,
    ResolvedOpds12Document, ResolvedOpds12SourceConfiguration,
};

use super::{
    AcquisitionError, AcquisitionId, AcquisitionKey, AcquisitionOperation, AcquisitionOutcome,
    AcquisitionRecord, HttpAcquisitionRequest, HttpAdmission, SourceRuntime, admit_owned,
    authorize, load_record, valid_scope,
};
use crate::persistence::store::{RequestError, StoreClient};
use sqlx::SqliteConnection;
use std::{
    fmt,
    num::{NonZeroU32, NonZeroU128},
};
use taviolo_core::{
    security::{LibraryId, PrincipalId},
    subscriptions::{CycleBudget, CycleBudgetError, CycleBudgetSnapshot},
};

/// Scoped retry identity for one cycle, not a source identity or credential.
#[derive(Clone)]
pub struct DiscoveryCycleKey(String);
impl DiscoveryCycleKey {
    /// # Errors
    /// Accepts the same bounded case-sensitive ASCII grammar as request keys.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        AcquisitionKey::parse(value).map(|key| Self(key.0))
    }
}
impl fmt::Debug for DiscoveryCycleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiscoveryCycleKey([REDACTED])")
    }
}
/// Adapter-established logical-item identity within one cycle, not a URL.
#[derive(Clone, PartialEq, Eq)]
pub struct DiscoveryItemKey(String);
impl DiscoveryItemKey {
    /// # Errors
    /// Accepts 1..64 ASCII letters, digits, dot, underscore and hyphen.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        AcquisitionKey::parse(value).map(|key| Self(key.0))
    }
}
impl fmt::Debug for DiscoveryItemKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiscoveryItemKey([REDACTED])")
    }
}
/// Positive database-local cycle handle; no authenticated wire meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryCycleId(i64);
impl DiscoveryCycleId {
    /// # Errors
    /// Rejects zero and values outside the positive SQLite handle domain.
    pub fn from_u64(value: u64) -> Result<Self, AcquisitionError> {
        i64::try_from(value)
            .ok()
            .filter(|n| *n > 0)
            .map(Self)
            .ok_or(AcquisitionError::InvalidId)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryCycleRecord {
    pub id: DiscoveryCycleId,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub item_limit: NonZeroU32,
    pub admitted: u32,
    pub closed: bool,
    pub created_at: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryCycleOpened {
    pub cycle: DiscoveryCycleRecord,
    pub replayed: bool,
}
/// One complete intent; Debug preserves source/key redaction.
#[derive(Debug)]
pub struct DiscoveryHttpItem {
    pub cycle: DiscoveryCycleId,
    pub item_key: DiscoveryItemKey,
    pub request_key: AcquisitionKey,
    pub request: HttpAcquisitionRequest,
}
/// Original job/ordinal with the cycle's current observed count and closure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryItemAdmission {
    pub cycle: DiscoveryCycleRecord,
    pub ordinal: NonZeroU32,
    pub record: AcquisitionRecord,
    pub replayed: bool,
}

#[derive(Clone, Copy)]
pub(in crate::persistence) struct Scope {
    principal: PrincipalId,
    library: LibraryId,
    permits: bool,
}
impl Scope {
    fn new(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
    ) -> Result<Self, RequestError<AcquisitionError>> {
        if !valid_scope(principal, library, permits) {
            return Err(RequestError::Operation(AcquisitionError::Denied));
        }
        Ok(Self {
            principal,
            library,
            permits,
        })
    }
}
pub(in crate::persistence) enum CycleOperation {
    Opds2Run(opds_runs::Opds2RunOperation),
    Opds12Run(opds12_runs::Opds12RunOperation),
    FeedRun(feed_runs::FeedRunOperation),
    FeedConfiguration(sources::configuration::FeedOperation),
    Opds12Configuration(sources::opds12_configuration::Opds12Operation),
    Opds2Configuration(sources::opds_configuration::Opds2Operation),
    Opds2Catalog(sources::opds_catalog::CatalogOperation),
    Opds12Document(sources::opds12_document::DocumentOperation),
    Pending(pending::PendingOperation),
    Recurring(recurring_policy::RecurringOperation),
    Page(pages::PageOperation),
    Source(sources::SourceOperation),
    Interval(intervals::IntervalOperation),
    Calendar(Box<calendars::CalendarOperation>),
    CalendarSource(calendar_sources::CalendarSourceOperation),
    Open {
        scope: Scope,
        key: DiscoveryCycleKey,
        limit: NonZeroU32,
    },
    Inspect {
        scope: Scope,
        id: DiscoveryCycleId,
    },
    Close {
        scope: Scope,
        id: DiscoveryCycleId,
    },
    Admit {
        scope: Scope,
        item: DiscoveryHttpItem,
        max_pending: NonZeroU32,
    },
}
pub(in crate::persistence) enum CycleOutcome {
    Opds2Run(opds_runs::Opds2RunOutcome),
    Opds12Run(opds12_runs::Opds12RunOutcome),
    FeedRun(feed_runs::FeedRunOutcome),
    FeedConfiguration(sources::configuration::FeedOutcome),
    Opds12Configuration(sources::opds12_configuration::Opds12Outcome),
    Opds2Configuration(sources::opds_configuration::Opds2Outcome),
    Opds2Catalog(sources::opds_catalog::CatalogOutcome),
    Opds12Document(sources::opds12_document::DocumentOutcome),
    Pending(pending::PendingOutcome),
    Recurring(recurring_policy::RecurringOutcome),
    Page(pages::PageOutcome),
    Source(sources::SourceOutcome),
    Interval(intervals::IntervalOutcome),
    Calendar(calendars::CalendarOutcome),
    CalendarSource(calendar_sources::CalendarSourceOutcome),
    Opened(DiscoveryCycleOpened),
    Record(Option<DiscoveryCycleRecord>),
    Closed(DiscoveryCycleRecord),
    Admitted(DiscoveryItemAdmission),
}

impl StoreClient {
    /// Opens/replays one scoped cycle with a frozen logical-item limit.
    ///
    /// # Errors
    /// Requires current CreateJob grant/operator permission; a changed limit
    /// conflicts. Lost output is recovered with the same key and limit.
    pub async fn open_discovery_cycle(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: &DiscoveryCycleKey,
        limit: NonZeroU32,
    ) -> Result<DiscoveryCycleOpened, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Open {
                scope,
                key: key.clone(),
                limit,
            }))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Opened(value)) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads own-scope cycle metadata without reading source material.
    ///
    /// # Errors
    /// Requires the current grant/operator permission and valid stored state.
    pub async fn inspect_discovery_cycle(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: DiscoveryCycleId,
    ) -> Result<Option<DiscoveryCycleRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Inspect {
                scope,
                id,
            }))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Record(value)) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Closes new item admission idempotently; does not cancel jobs or refund.
    ///
    /// # Errors
    /// Requires current permission and an exact own-scope cycle. Unknown output
    /// may follow commit; retrying the same cycle does not reopen it.
    pub async fn close_discovery_cycle(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: DiscoveryCycleId,
    ) -> Result<DiscoveryCycleRecord, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Close {
                scope,
                id,
            }))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Closed(value)) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Commits one logical item, HTTP intent/input and cycle charge together.
    /// Exact original item/input replay precedes closure/budget/pending checks.
    /// Starts no transfer; the adapter owns stable logical-item identities.
    ///
    /// # Errors
    /// Current grant/operator policy still apply to replay. Changed input,
    /// reused job keys, full/closed cycles or queue pressure never charge.
    pub async fn admit_discovery_http_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        item: DiscoveryHttpItem,
        max_pending: NonZeroU32,
    ) -> Result<DiscoveryItemAdmission, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Admit {
                scope,
                item,
                max_pending,
            }))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Admitted(value)) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}

fn budget(record: DiscoveryCycleRecord) -> Result<CycleBudget, AcquisitionError> {
    CycleBudget::from_snapshot(CycleBudgetSnapshot {
        cycle: NonZeroU128::new(record.id.0 as u128).ok_or(AcquisitionError::Integrity)?,
        limit: record.item_limit,
        admitted: record.admitted,
        closed: record.closed,
    })
    .map_err(|_| AcquisitionError::Integrity)
}
async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    id: DiscoveryCycleId,
) -> Result<Option<DiscoveryCycleRecord>, AcquisitionError> {
    let raw:Option<(i64,i64,i64,i64)>=sqlx::query_as("SELECT item_limit,admitted,closed,created_at FROM discovery_cycles WHERE id=? AND principal_id=? AND library_id=?")
        .bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    raw.map(|(limit, admitted, closed, created_at)| {
        let item_limit = u32::try_from(limit)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or(AcquisitionError::Integrity)?;
        let admitted = u32::try_from(admitted).map_err(|_| AcquisitionError::Integrity)?;
        if !(0..=1).contains(&closed) || created_at < 0 {
            return Err(AcquisitionError::Integrity);
        }
        let record = DiscoveryCycleRecord {
            id,
            principal: scope.principal,
            library: scope.library,
            item_limit,
            admitted,
            closed: closed == 1,
            created_at,
        };
        budget(record)?;
        Ok(record)
    })
    .transpose()
}
async fn read_item(
    c: &mut SqliteConnection,
    cycle: DiscoveryCycleId,
    key: &DiscoveryItemKey,
) -> Result<Option<(NonZeroU32, AcquisitionId)>, AcquisitionError> {
    let raw: Option<(i64, i64)> = sqlx::query_as(
        "SELECT ordinal,job_id FROM discovery_cycle_items WHERE cycle_id=? AND item_key=?",
    )
    .bind(cycle.0)
    .bind(&key.0)
    .fetch_optional(c)
    .await?;
    raw.map(|(ordinal, id)| {
        let ordinal = u32::try_from(ordinal)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or(AcquisitionError::Integrity)?;
        let id = u64::try_from(id)
            .ok()
            .and_then(|n| AcquisitionId::from_u64(n).ok())
            .ok_or(AcquisitionError::Integrity)?;
        Ok((ordinal, id))
    })
    .transpose()
}

pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: CycleOperation,
) -> Result<CycleOutcome, AcquisitionError> {
    let scope = match &operation {
        CycleOperation::Opds2Run(op) => op.scope(),
        CycleOperation::Opds12Run(op) => op.scope(),
        CycleOperation::FeedRun(op) => op.scope(),
        CycleOperation::FeedConfiguration(op) => op.scope(),
        CycleOperation::Opds12Configuration(op) => op.scope(),
        CycleOperation::Opds2Configuration(op) => op.scope(),
        CycleOperation::Opds2Catalog(op) => op.scope(),
        CycleOperation::Opds12Document(op) => op.scope(),
        CycleOperation::Pending(operation) => operation.scope(),
        CycleOperation::Recurring(operation) => operation.scope(),
        CycleOperation::Page(operation) => operation.scope(),
        CycleOperation::Source(operation) => operation.scope(),
        CycleOperation::Interval(operation) => operation.scope(),
        CycleOperation::Calendar(operation) => operation.scope(),
        CycleOperation::CalendarSource(operation) => operation.scope(),
        CycleOperation::Open { scope, .. }
        | CycleOperation::Inspect { scope, .. }
        | CycleOperation::Close { scope, .. }
        | CycleOperation::Admit { scope, .. } => *scope,
    };
    let stopped = match &operation {
        CycleOperation::FeedRun(op) => op.stopped_receipt(),
        CycleOperation::Opds2Run(op) => op.stopped_receipt(),
        CycleOperation::Opds12Run(op) => op.stopped_receipt(),
        _ => false,
    };
    if !stopped {
        authorize(c, scope.principal, scope.library, scope.permits).await?;
    }
    match operation {
        CycleOperation::Opds12Run(op) => opds12_runs::apply(c, runtime, op)
            .await
            .map(CycleOutcome::Opds12Run),
        CycleOperation::Opds2Run(op) => opds_runs::apply(c, runtime, op)
            .await
            .map(CycleOutcome::Opds2Run),
        CycleOperation::FeedRun(op) => feed_runs::apply(c, runtime, op)
            .await
            .map(CycleOutcome::FeedRun),
        CycleOperation::FeedConfiguration(op) => sources::configuration::apply(c, runtime, op)
            .await
            .map(CycleOutcome::FeedConfiguration),
        CycleOperation::Opds12Configuration(op) => {
            sources::opds12_configuration::apply(c, runtime, op)
                .await
                .map(CycleOutcome::Opds12Configuration)
        }
        CycleOperation::Opds2Configuration(op) => {
            sources::opds_configuration::apply(c, runtime, op)
                .await
                .map(CycleOutcome::Opds2Configuration)
        }
        CycleOperation::Opds12Document(op) => sources::opds12_document::apply(c, runtime, op)
            .await
            .map(CycleOutcome::Opds12Document),
        CycleOperation::Opds2Catalog(op) => sources::opds_catalog::apply(c, runtime, op)
            .await
            .map(CycleOutcome::Opds2Catalog),
        CycleOperation::Pending(operation) => pending::apply(c, runtime, operation)
            .await
            .map(CycleOutcome::Pending),
        CycleOperation::Recurring(operation) => recurring_policy::apply(c, operation)
            .await
            .map(CycleOutcome::Recurring),
        CycleOperation::Page(operation) => pages::apply(c, operation).await.map(CycleOutcome::Page),
        CycleOperation::Source(operation) => {
            sources::apply(c, operation).await.map(CycleOutcome::Source)
        }
        CycleOperation::Interval(operation) => intervals::apply(c, operation)
            .await
            .map(CycleOutcome::Interval),
        CycleOperation::CalendarSource(operation) => calendar_sources::apply(c, operation)
            .await
            .map(CycleOutcome::CalendarSource),
        CycleOperation::Calendar(operation) => calendars::apply(c, *operation)
            .await
            .map(CycleOutcome::Calendar),
        CycleOperation::Open { key, limit, .. } => open_cycle(c, scope, &key, limit)
            .await
            .map(CycleOutcome::Opened),
        CycleOperation::Inspect { id, .. } => read(c, scope, id).await.map(CycleOutcome::Record),
        CycleOperation::Close { id, .. } => {
            feed_runs::require_unowned_cycle(c, scope, id).await?;
            let mut cycle = read(c, scope, id)
                .await?
                .ok_or(AcquisitionError::CycleNotFound)?;
            if cycle.closed {
                return Ok(CycleOutcome::Closed(cycle));
            }
            let changed=sqlx::query("UPDATE discovery_cycles SET closed=1 WHERE id=? AND principal_id=? AND library_id=? AND closed=0").bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).execute(&mut *c).await?;
            if changed.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
            cycle.closed = true;
            if read(c, scope, id).await? != Some(cycle) {
                return Err(AcquisitionError::Integrity);
            }
            Ok(CycleOutcome::Closed(cycle))
        }
        CycleOperation::Admit {
            item, max_pending, ..
        } => admit(c, runtime, scope, item, max_pending)
            .await
            .map(CycleOutcome::Admitted),
    }
}

async fn admit(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    item: DiscoveryHttpItem,
    max_pending: NonZeroU32,
) -> Result<DiscoveryItemAdmission, AcquisitionError> {
    recurring_policy::require_manual_cycle(c, scope, item.cycle).await?;
    admit_owned_item(c, runtime, scope, item, max_pending, None).await
}
async fn admit_owned_item(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    item: DiscoveryHttpItem,
    max_pending: NonZeroU32,
    canonical: Option<pending::CanonicalChargeInput>,
) -> Result<DiscoveryItemAdmission, AcquisitionError> {
    let DiscoveryHttpItem {
        cycle: id,
        item_key,
        request_key,
        request,
    } = item;
    let cycle = read(c, scope, id)
        .await?
        .ok_or(AcquisitionError::CycleNotFound)?;
    if let Some((ordinal, job)) = read_item(c, id, &item_key).await? {
        let policy = budget(cycle)?;
        let receipt = taviolo_core::subscriptions::CycleAdmissionReceipt {
            cycle: policy.snapshot().cycle,
            ordinal,
        };
        policy
            .replay(receipt)
            .map_err(|_| AcquisitionError::Integrity)?;
        let stored_key:Option<String>=sqlx::query_scalar("SELECT request_key FROM acquisition_jobs WHERE id=? AND principal_id=? AND library_id=?").bind(job.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
        if stored_key.as_deref() != Some(request_key.0.as_str()) {
            return Err(AcquisitionError::CycleConflict);
        }
        let original = admit_owned(
            c,
            runtime,
            HttpAdmission {
                principal: scope.principal,
                library: scope.library,
                operator_permits: scope.permits,
                key: request_key,
                request,
                max_pending,
            },
        )
        .await?;
        if !original.replayed || original.record.id != job {
            return Err(AcquisitionError::Integrity);
        }
        return Ok(DiscoveryItemAdmission {
            cycle,
            ordinal,
            record: original.record,
            replayed: true,
        });
    }
    let mut policy = budget(cycle)?;
    let receipt = policy.admit_new().map_err(|e| match e {
        CycleBudgetError::Closed => AcquisitionError::CycleClosed,
        CycleBudgetError::Exhausted => AcquisitionError::CycleBudgetExhausted,
        _ => AcquisitionError::Integrity,
    })?;
    let admitted = admit_owned(
        c,
        runtime,
        HttpAdmission {
            principal: scope.principal,
            library: scope.library,
            operator_permits: scope.permits,
            key: request_key,
            request,
            max_pending,
        },
    )
    .await?;
    if admitted.replayed {
        return Err(AcquisitionError::CycleConflict);
    }
    if let Some(input) = canonical {
        pending::insert_charge(c, input, id, receipt.ordinal, admitted.record.id).await?;
    }
    let inserted = sqlx::query(
        "INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) VALUES(?,?,?,?)",
    )
    .bind(id.0)
    .bind(&item_key.0)
    .bind(i64::from(receipt.ordinal.get()))
    .bind(admitted.record.id.0)
    .execute(&mut *c)
    .await?;
    if inserted.rows_affected() != 1
        || read_item(c, id, &item_key).await? != Some((receipt.ordinal, admitted.record.id))
    {
        return Err(AcquisitionError::Integrity);
    }
    let mut expected = cycle;
    expected.admitted = policy.snapshot().admitted;
    if read(c, scope, id).await? != Some(expected)
        || load_record(c, scope.principal, scope.library, admitted.record.id).await?
            != Some(admitted.record)
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(DiscoveryItemAdmission {
        cycle: expected,
        ordinal: receipt.ordinal,
        record: admitted.record,
        replayed: false,
    })
}

async fn open_cycle(
    c: &mut SqliteConnection,
    scope: Scope,
    key: &DiscoveryCycleKey,
    limit: NonZeroU32,
) -> Result<DiscoveryCycleOpened, AcquisitionError> {
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM discovery_cycles WHERE principal_id=? AND library_id=? AND cycle_key=?",
    )
    .bind(scope.principal.0 as i64)
    .bind(scope.library.0 as i64)
    .bind(&key.0)
    .fetch_optional(&mut *c)
    .await?;
    if let Some(id) = existing {
        let id = DiscoveryCycleId::from_u64(
            u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?,
        )?;
        let cycle = read(c, scope, id)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
        if cycle.item_limit != limit {
            return Err(AcquisitionError::CycleConflict);
        }
        return Ok(DiscoveryCycleOpened {
            cycle,
            replayed: true,
        });
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let id:Option<i64>=sqlx::query_scalar("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(?,?,?,?,?) RETURNING id").bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&key.0).bind(i64::from(limit.get())).bind(now).fetch_optional(&mut *c).await?;
    let id = DiscoveryCycleId::from_u64(
        u64::try_from(id.ok_or(AcquisitionError::Integrity)?)
            .map_err(|_| AcquisitionError::Integrity)?,
    )?;
    let cycle = read(c, scope, id)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if cycle.item_limit != limit || cycle.admitted != 0 || cycle.closed || cycle.created_at != now {
        return Err(AcquisitionError::Integrity);
    }
    Ok(DiscoveryCycleOpened {
        cycle,
        replayed: false,
    })
}

#[cfg(test)]
pub(in crate::persistence) use pending::source_material_24_fixture_on_connection;

#[cfg(test)]
pub(in crate::persistence) async fn feed_configuration_25_fixture_on_connection(
    c: &mut SqliteConnection,
    root: &std::path::Path,
    principal: PrincipalId,
    library: LibraryId,
    source: DiscoverySourceId,
) -> Result<[FeedSourceConfigurationRef; 2], AcquisitionError> {
    let scope = Scope::new(principal, library, true).map_err(|_| AcquisitionError::Denied)?;
    let mut runtime = SourceRuntime::new(root);
    let mut references = Vec::new();
    for (expected, name) in [(0, "genuine25-original-feed"), (1, "genuine25-future-feed")] {
        let outcome = apply(
            c,
            &mut runtime,
            CycleOperation::FeedConfiguration(sources::configuration::FeedOperation::Revise {
                scope,
                source,
                expected,
                input: Box::new(FeedSourceConfigurationInput {
                    document: super::SourceUri::from_owned(format!(
                        "https://owned.example.test/{name}"
                    ))?,
                    limits: crate::adapters::sources::feeds::FeedLimits::new(
                        65536, 64, 16, 4096, 4,
                    )
                    .map_err(|_| AcquisitionError::Integrity)?,
                }),
            }),
        )
        .await?;
        match outcome {
            CycleOutcome::FeedConfiguration(sources::configuration::FeedOutcome::Saved(v)) => {
                references.push(v.configuration.reference)
            }
            _ => return Err(AcquisitionError::Integrity),
        }
    }
    references
        .try_into()
        .map_err(|_| AcquisitionError::Integrity)
}

pub(crate) use pending::material::validate as validate_recurring_source_page_input;

#[cfg(test)]
pub(in crate::persistence) async fn opds2_configuration_28_fixture_on_connection(
    c: &mut SqliteConnection,
    root: &std::path::Path,
    principal: PrincipalId,
    library: LibraryId,
    source: DiscoverySourceId,
) -> Result<[Opds2SourceConfigurationRef; 2], AcquisitionError> {
    let scope = Scope::new(principal, library, true).map_err(|_| AcquisitionError::Denied)?;
    let mut runtime = SourceRuntime::new(root);
    let mut references = Vec::new();
    for (expected, name, limits) in [
        (
            0,
            "genuine28-original-opds",
            crate::adapters::sources::opds::OpdsLimits::new(65536, 64, 16, 4096, 32, 8192),
        ),
        (
            1,
            "genuine28-future-opds",
            crate::adapters::sources::opds::OpdsLimits::new(131072, 128, 32, 8192, 64, 16384),
        ),
    ] {
        let outcome = apply(
            c,
            &mut runtime,
            CycleOperation::Opds2Configuration(
                sources::opds_configuration::Opds2Operation::Revise {
                    scope,
                    source,
                    expected,
                    input: Box::new(Opds2SourceConfigurationInput {
                        document: super::SourceUri::from_owned(format!(
                            "https://owned.example.test/{name}"
                        ))?,
                        limits: limits.map_err(|_| AcquisitionError::Integrity)?,
                    }),
                },
            ),
        )
        .await?;
        match outcome {
            CycleOutcome::Opds2Configuration(sources::opds_configuration::Opds2Outcome::Saved(
                v,
            )) => references.push(v.configuration.reference),
            _ => return Err(AcquisitionError::Integrity),
        }
    }
    references
        .try_into()
        .map_err(|_| AcquisitionError::Integrity)
}

#[cfg(test)]
pub(in crate::persistence) async fn opds_catalog_29_fixture_on_connection(
    c: &mut SqliteConnection,
    root: &std::path::Path,
    principal: PrincipalId,
    library: LibraryId,
    configurations: [Opds2SourceConfigurationRef; 2],
    existing_cycle: DiscoveryCycleId,
) -> Result<([Opds2CatalogRef; 2], DiscoveryCycleId), AcquisitionError> {
    let scope = Scope::new(principal, library, true).map_err(|_| AcquisitionError::Denied)?;
    let mut runtime = SourceRuntime::new(root);
    let mut records = Vec::new();
    for (index, configuration) in configurations.into_iter().enumerate() {
        let mut value = serde_json::json!({"metadata":{"title":"genuine29 protected root"},"links":[{"rel":"self","href":"ignored-self.json"},{"rel":"next","href":"{?page}","templated":true}],
            "publications":[{"metadata":{"title":"one","identifier":"urn:owned:genuine29:one","published":"2026-12-01"},"links":[{"href":"one.bin","rel":"http://opds-spec.org/acquisition/open-access","size":999999}]},
                {"metadata":{"title":"two","identifier":"urn:owned:genuine29:two"},"links":[{"href":"two.bin","rel":"http://opds-spec.org/acquisition/open-access"}]}],"extension":{"protectedOriginal":"genuine29-complete-record"}});
        if index == 1 {
            value["groups"] = serde_json::json!([{"metadata":{"title":"genuine separate collection"},"publications":[{"metadata":{"title":"retained repeated identifier","identifier":"urn:owned:genuine29:one"},"links":[]}]}]);
        }
        let mut bytes = serde_json::to_vec(&value).map_err(|_| AcquisitionError::Integrity)?;
        bytes.resize(8193 + index, b' ');
        let result = apply(
            c,
            &mut runtime,
            CycleOperation::Opds2Catalog(sources::opds_catalog::CatalogOperation::Record {
                scope,
                expected: index as u64,
                input: Opds2CatalogInput::new(
                    configuration,
                    super::SourceUri::from_owned(
                        "https://owned.example.test/genuine29-root/catalog.json".into(),
                    )?,
                    bytes,
                )?,
            }),
        )
        .await?;
        match result {
            CycleOutcome::Opds2Catalog(sources::opds_catalog::CatalogOutcome::Saved(v)) => {
                records.push(v.catalog.reference)
            }
            _ => return Err(AcquisitionError::Integrity),
        }
    }
    let old = match apply(
        c,
        &mut runtime,
        CycleOperation::Recurring(recurring_policy::RecurringOperation::Inspect {
            scope,
            cycle: existing_cycle,
        }),
    )
    .await?
    {
        CycleOutcome::Recurring(recurring_policy::RecurringOutcome::Record(Some(v))) => *v,
        _ => return Err(AcquisitionError::Integrity),
    };
    let cycle = open_cycle(
        c,
        scope,
        &DiscoveryCycleKey::parse("genuine29-opds-projection")?,
        old.explanation.policy.recurring_item_limit,
    )
    .await?
    .cycle
    .id;
    apply(
        c,
        &mut runtime,
        CycleOperation::Recurring(recurring_policy::RecurringOperation::Bind {
            scope,
            input: Box::new(RecurringCyclePolicyInput {
                cycle,
                interest: old.interest.interest.id,
                revision: old.interest.revision,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: old.context,
            }),
        }),
    )
    .await?;
    Ok((
        records
            .try_into()
            .map_err(|_| AcquisitionError::Integrity)?,
        cycle,
    ))
}

#[cfg(test)]
pub(in crate::persistence) use opds12_runs::{
    opds12_pending_item_fixture, opds12_review_fixture, opds12_run_37_fixture,
};

pub use opds12_runs::{
    Opds12RunMode, PendingOpds12Claim, PendingOpds12ClaimDecision, PendingOpds12ClaimLimits,
    PendingOpds12Drained, PendingOpds12Lease,
};
pub(crate) use opds12_runs::{PendingOpds12Command, PendingOpds12Reply};
