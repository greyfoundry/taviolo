//! Configured feed runs bind exact due occurrences through the existing owner.
mod admission;
mod pending;
pub(in crate::persistence) use admission::ManagedFeedCycle;
pub use pending::{
    PendingFeedClaim, PendingFeedClaimDecision, PendingFeedClaimLimits, PendingFeedDrained,
    PendingFeedLease,
};
pub(crate) use pending::{PendingFeedCommand, PendingFeedReply};
mod ready;
pub use ready::{FeedRunReadyCursor, FeedRunReadyPage, FeedRunReadyQuery};
mod cooldown;
pub(super) use cooldown::gate as source_specific_cooldown;
mod host_cooldown;
pub(in crate::persistence) use host_cooldown::restriction as feed_host_restriction;
pub use host_cooldown::{
    FeedHostCooldownCleared, FeedHostCooldownId, FeedHostCooldownMetadata, FeedHostCooldownPage,
};
#[cfg(test)]
mod fixtures;
mod leases;
mod observation;
mod reconciliation;
pub use cooldown::{FeedRunCooldown, FeedRunCooldownCleared};
mod planning;
use super::*;
use crate::persistence::recurring_interests::{RecurringInterestContext, RecurringInterestId};
#[cfg(test)]
pub(in crate::persistence) use fixtures::feed_run_26_fixture;
#[cfg(test)]
pub(in crate::persistence) use fixtures::feed_run_26_upgrade_fixture_on_connection;
pub(crate) use leases::FeedRunDispatch;
pub use leases::{
    FeedRunAttempt, FeedRunClaim, FeedRunClaimDecision, FeedRunClaimLimits, FeedRunDeferReason,
    FeedRunLease, FeedRunLeaseStatus,
};
pub use observation::{FeedRunObserved, FeedRunStoppedRecord};
use std::num::NonZeroU64;
use taviolo_core::jobs::JobState;

/// Explicit native work kind, separate from adapter selection and HTTP completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedRunMode {
    Observe,
    PendingDrain,
}
impl FeedRunMode {
    fn stored(self) -> i64 {
        match self {
            Self::Observe => 0,
            Self::PendingDrain => 1,
        }
    }
    fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            0 => Ok(Self::Observe),
            1 => Ok(Self::PendingDrain),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}

/// Actual compiled adapter contract selected for a run, separate from desired input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedRunAdapter {
    RssAtomV1,
}
impl FeedRunAdapter {
    fn stored(self) -> i64 {
        match self {
            Self::RssAtomV1 => 1,
        }
    }
    fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            1 => Ok(Self::RssAtomV1),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}
/// Distinct installation-local handle; neither an acquisition ID nor a remote permit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringFeedRunId(i64);
impl RecurringFeedRunId {
    /// # Errors
    /// Rejects zero and values outside the native signed handle domain.
    pub fn from_u64(value: u64) -> Result<Self, AcquisitionError> {
        i64::try_from(value)
            .ok()
            .filter(|v| *v > 0)
            .map(Self)
            .ok_or(AcquisitionError::InvalidFeedRun)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
/// One stable interest owns one schedule identity. Revisions retain anchored history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringFeedScheduleBinding {
    pub interest: RecurringInterestId,
    pub schedule: IntervalScheduleId,
    pub source: DiscoverySourceId,
    pub recorded_at: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringFeedScheduleBound {
    pub binding: RecurringFeedScheduleBinding,
    pub replayed: bool,
}
/// Complete requested adoption for one exact anchored trigger. No URI is supplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringFeedRunInput {
    pub schedule: IntervalScheduleRef,
    pub previous: Option<IntervalSchedulePosition>,
    pub observed_at: i64,
    pub interest_revision: u64,
    pub configuration: FeedSourceConfigurationRef,
    pub alias: Option<DiscoverySourceAliasRef>,
    pub context: RecurringInterestContext,
    pub adapter: FeedRunAdapter,
    pub max_attempts: NonZeroU32,
}
/// Original plan and current native lifecycle metadata, never source completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringFeedRunRecord {
    pub id: RecurringFeedRunId,
    pub mode: FeedRunMode,
    pub trigger: IntervalCycleReceipt,
    pub policy: RecurringCyclePolicySnapshot,
    pub configuration: FeedSourceConfigurationRecord,
    pub adapter: FeedRunAdapter,
    pub max_attempts: NonZeroU32,
    pub attempts: u32,
    pub state: JobState,
    pub recorded_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringFeedRunPlanned {
    pub record: RecurringFeedRunRecord,
    pub replayed: bool,
}
pub(in crate::persistence) enum FeedRunOperation {
    Ready {
        scope: Scope,
        query: FeedRunReadyQuery,
    },
    Bind {
        scope: Scope,
        interest: RecurringInterestId,
        schedule: IntervalScheduleId,
    },
    Binding {
        scope: Scope,
        interest: RecurringInterestId,
    },
    Plan {
        scope: Scope,
        input: Box<RecurringFeedRunInput>,
    },
    PlanPending {
        scope: Scope,
        input: Box<RecurringFeedRunInput>,
    },
    Inspect {
        scope: Scope,
        id: RecurringFeedRunId,
    },
    Claim {
        scope: Scope,
        id: RecurringFeedRunId,
        limits: FeedRunClaimLimits,
    },
    Pending {
        scope: Scope,
        command: Box<PendingFeedCommand>,
    },
    PendingResult {
        scope: Scope,
        id: RecurringFeedRunId,
    },
    ClaimPending {
        scope: Scope,
        id: RecurringFeedRunId,
        limits: PendingFeedClaimLimits,
    },
    Renew {
        scope: Scope,
        lease: FeedRunLease,
        seconds: std::num::NonZeroU16,
    },
    Cancel {
        scope: Scope,
        id: RecurringFeedRunId,
    },
    Uncertain {
        scope: Scope,
        lease: FeedRunLease,
    },
    Lease {
        scope: Scope,
        id: RecurringFeedRunId,
    },
    Recover {
        scope: Scope,
        limit: std::num::NonZeroU8,
    },
    Begin {
        scope: Scope,
        lease: FeedRunLease,
        limits: FeedRunClaimLimits,
        on_failure: crate::sources::http::feed::FeedRunFailureDisposition,
    },
    Current {
        scope: Scope,
        lease: FeedRunLease,
        limits: FeedRunClaimLimits,
    },
    Stopped(Box<crate::sources::http::feed::StoppedFeedRun>),
    Observation {
        scope: Scope,
        id: RecurringFeedRunId,
    },
    Feedback(Box<crate::sources::http::feed::FeedRunCooldownObservation>),
    SourceGate {
        scope: Scope,
        lease: FeedRunLease,
        limits: FeedRunClaimLimits,
        host: super::super::SourceHost,
    },
    Cooldown {
        scope: Scope,
        source: DiscoverySourceId,
    },
    ClearCooldown {
        scope: Scope,
        source: DiscoverySourceId,
        expected: NonZeroU64,
    },
    Reconcile {
        scope: Scope,
        lease: FeedRunLease,
        disposition: crate::sources::http::feed::FeedRunFailureDisposition,
    },
    HostInspect {
        scope: Scope,
        id: FeedHostCooldownId,
    },
    HostList {
        scope: Scope,
        after: Option<FeedHostCooldownId>,
        limit: std::num::NonZeroU8,
    },
    HostClear {
        scope: Scope,
        id: FeedHostCooldownId,
        expected: NonZeroU64,
    },
    AdmitItem {
        scope: Scope,
        run: RecurringFeedRunId,
        input: Box<RecurringSourceHttpItem>,
        limits: RecurringAdmissionLimits,
    },
}
impl FeedRunOperation {
    pub(in crate::persistence) fn scope(&self) -> Scope {
        match self {
            Self::Ready { scope, .. } => *scope,
            Self::Bind { scope, .. }
            | Self::Binding { scope, .. }
            | Self::Plan { scope, .. }
            | Self::PlanPending { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Claim { scope, .. }
            | Self::ClaimPending { scope, .. }
            | Self::Pending { scope, .. }
            | Self::PendingResult { scope, .. }
            | Self::Renew { scope, .. }
            | Self::Cancel { scope, .. }
            | Self::Uncertain { scope, .. }
            | Self::Lease { scope, .. }
            | Self::Recover { scope, .. }
            | Self::Begin { scope, .. }
            | Self::Current { scope, .. }
            | Self::Observation { scope, .. }
            | Self::SourceGate { scope, .. }
            | Self::Cooldown { scope, .. }
            | Self::ClearCooldown { scope, .. }
            | Self::Reconcile { scope, .. }
            | Self::HostInspect { scope, .. }
            | Self::HostList { scope, .. }
            | Self::AdmitItem { scope, .. }
            | Self::HostClear { scope, .. } => *scope,
            Self::Stopped(proof) => Scope {
                principal: proof.input().principal,
                library: proof.input().library,
                permits: true,
            },
            Self::Feedback(proof) => {
                let input = proof.input();
                Scope {
                    principal: input.principal,
                    library: input.library,
                    permits: true,
                }
            }
        }
    }
    pub(super) fn stopped_receipt(&self) -> bool {
        matches!(self, Self::Stopped(_) | Self::Feedback(_))
            || matches!(self, Self::Pending { command, .. } if matches!(**command, PendingFeedCommand::Stopped(_)))
    }
}
pub(in crate::persistence) enum FeedRunOutcome {
    Ready(FeedRunReadyPage),
    Bound(RecurringFeedScheduleBound),
    Binding(Option<RecurringFeedScheduleBinding>),
    Planned(Option<Box<RecurringFeedRunPlanned>>),
    Record(Option<Box<RecurringFeedRunRecord>>),
    Claimed(FeedRunClaimDecision),
    PendingClaimed(PendingFeedClaimDecision),
    Pending(PendingFeedReply),
    PendingResult(Option<Box<PendingFeedDrained>>),
    Lease(Option<Box<FeedRunLeaseStatus>>),
    Recovered(Vec<RecurringFeedRunRecord>),
    Stopped(FeedRunStoppedRecord),
    Dispatch(Box<FeedRunDispatch>),
    Observed(Option<Box<FeedRunObserved>>),
    Cooldown(Option<FeedRunCooldown>),
    CooldownCleared(FeedRunCooldownCleared),
    SourceGate(Option<super::super::SourceCooldownDelay>),
    Host(Option<FeedHostCooldownMetadata>),
    HostPage(FeedHostCooldownPage),
    HostCleared(FeedHostCooldownCleared),
    Admitted(RecurringSourceItemAdmission),
}
impl StoreClient {
    async fn feed_run(
        &self,
        op: FeedRunOperation,
    ) -> Result<FeedRunOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::FeedRun(op)))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::FeedRun(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Binds an unused schedule to its one stable interest without planning or fetching.
    /// # Errors
    /// Requires current scope/grants and a compatible unused schedule; no implicit reassignment.
    pub async fn bind_recurring_feed_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
        schedule: IntervalScheduleId,
    ) -> Result<RecurringFeedScheduleBound, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Bind {
                scope,
                interest,
                schedule,
            })
            .await?
        {
            FeedRunOutcome::Bound(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the original interest/schedule association without key access or a timer.
    /// # Errors
    /// Requires current scope/grants and consistent native metadata.
    pub async fn inspect_recurring_feed_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
    ) -> Result<Option<RecurringFeedScheduleBinding>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Binding { scope, interest })
            .await?
        {
            FeedRunOutcome::Binding(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Commits at most one exact due occurrence, policy, configured input reference and run.
    /// # Errors
    /// New plans require current enabled intent/configuration and matching cadence/budget.
    /// Original complete retries recover their original plan before newer heads.
    pub async fn plan_next_recurring_feed_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringFeedRunInput,
    ) -> Result<Option<RecurringFeedRunPlanned>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate(input).map_err(RequestError::Operation)?;
        match self
            .feed_run(FeedRunOperation::Plan {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            FeedRunOutcome::Planned(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Pins one anchored pending-only occurrence without resolving or fetching its feed address.
    /// Mode is part of the original adoption; retries cannot reinterpret an observe run.
    /// # Errors
    /// Requires current scoped enabled intent and the same bounded policy/configuration context.
    pub async fn plan_next_recurring_feed_pending_drain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringFeedRunInput,
    ) -> Result<Option<RecurringFeedRunPlanned>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate(input).map_err(RequestError::Operation)?;
        match self
            .feed_run(FeedRunOperation::PlanPending {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            FeedRunOutcome::Planned(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads an original run through its native scope without opening private configuration.
    /// # Errors
    /// Requires current scope/grants and complete compatible native companions.
    pub async fn inspect_recurring_feed_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringFeedRunId,
    ) -> Result<Option<RecurringFeedRunRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Inspect { scope, id })
            .await?
        {
            FeedRunOutcome::Record(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
fn validate(input: RecurringFeedRunInput) -> Result<(), AcquisitionError> {
    if input.observed_at < 0 {
        return Err(AcquisitionError::Clock);
    }
    if input.interest_revision == 0
        || input.interest_revision > i64::MAX as u64
        || input.configuration.revision.get() > i64::MAX as u64
        || input.schedule.revision.get() > i64::MAX as u64
        || input
            .previous
            .is_some_and(|p| p.reference != input.schedule || p.tick > i64::MAX as u64)
        || input
            .alias
            .is_some_and(|a| a.revision.get() > i64::MAX as u64)
    {
        return Err(AcquisitionError::InvalidFeedRun);
    }
    Ok(())
}
pub(super) async fn bound_schedule(
    c: &mut SqliteConnection,
    schedule: IntervalScheduleId,
) -> Result<bool, AcquisitionError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM recurring_feed_schedule_bindings WHERE schedule_id=?)",
    )
    .bind(schedule.get() as i64)
    .fetch_one(c)
    .await?)
}
pub(super) async fn require_unowned_cycle(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    let owned: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_feed_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.cycle_id=? AND d.principal_id=? AND d.library_id=?)")
        .bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_one(&mut *c).await?;
    if owned {
        return Err(AcquisitionError::FeedRunInterface);
    }
    super::opds_runs::require_unowned_cycle(c, scope, cycle).await?;
    super::opds12_runs::require_unowned_cycle(c, scope, cycle).await
}
pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: FeedRunOperation,
) -> Result<FeedRunOutcome, AcquisitionError> {
    match op {
        FeedRunOperation::Ready { scope, query } => ready::read(c, runtime, scope, query)
            .await
            .map(FeedRunOutcome::Ready),
        FeedRunOperation::Bind {
            scope,
            interest,
            schedule,
        } => planning::bind(c, scope, interest, schedule)
            .await
            .map(FeedRunOutcome::Bound),
        FeedRunOperation::Binding { scope, interest } => planning::binding(c, scope, interest)
            .await
            .map(FeedRunOutcome::Binding),
        FeedRunOperation::Plan { scope, input } => planning::plan(c, runtime, scope, *input)
            .await
            .map(|v| FeedRunOutcome::Planned(v.map(Box::new))),
        FeedRunOperation::PlanPending { scope, input } => {
            planning::plan_mode(c, runtime, scope, *input, FeedRunMode::PendingDrain)
                .await
                .map(|v| FeedRunOutcome::Planned(v.map(Box::new)))
        }
        FeedRunOperation::Pending { scope, command } => pending::apply(c, runtime, scope, *command)
            .await
            .map(FeedRunOutcome::Pending),
        FeedRunOperation::PendingResult { scope, id } => {
            pending::read_result(c, runtime, scope, id)
                .await
                .map(|v| FeedRunOutcome::PendingResult(v.map(Box::new)))
        }
        FeedRunOperation::ClaimPending { scope, id, limits } => {
            pending::claim(c, runtime, scope, id, limits)
                .await
                .map(FeedRunOutcome::PendingClaimed)
        }
        FeedRunOperation::Inspect { scope, id } => planning::read(c, runtime, scope, id)
            .await
            .map(|v| FeedRunOutcome::Record(v.map(Box::new))),
        FeedRunOperation::Stopped(proof) => observation::stopped(c, runtime, *proof).await,
        FeedRunOperation::Observation { scope, id } => observation::read(c, runtime, scope, id)
            .await
            .map(|v| FeedRunOutcome::Observed(v.map(Box::new))),
        FeedRunOperation::AdmitItem {
            scope,
            run,
            input,
            limits,
        } => admission::admit(c, runtime, scope, run, *input, limits)
            .await
            .map(FeedRunOutcome::Admitted),
        op @ (FeedRunOperation::Feedback(_)
        | FeedRunOperation::SourceGate { .. }
        | FeedRunOperation::Cooldown { .. }
        | FeedRunOperation::ClearCooldown { .. }) => cooldown::apply(c, runtime, op).await,
        FeedRunOperation::Reconcile {
            scope,
            lease,
            disposition,
        } => reconciliation::apply(c, runtime, scope, lease, disposition)
            .await
            .map(FeedRunOutcome::Stopped),
        op @ (FeedRunOperation::HostInspect { .. }
        | FeedRunOperation::HostList { .. }
        | FeedRunOperation::HostClear { .. }) => host_cooldown::apply(c, op).await,
        other => leases::apply(c, runtime, other).await,
    }
}
