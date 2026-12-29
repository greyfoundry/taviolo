//! Configured OPDS2 run ownership through the existing acquisition owner.
#[cfg(test)]
mod fixtures;
mod leases;
mod planning;
#[cfg(test)]
pub(in crate::persistence) use fixtures::opds_run_31_fixture;
mod reconciliation;
#[cfg(test)]
mod transaction_tests;
use super::*;
use crate::persistence::recurring_interests::{RecurringInterestContext, RecurringInterestId};
pub use leases::{
    Opds2RunAttempt, Opds2RunClaim, Opds2RunClaimDecision, Opds2RunClaimLimits,
    Opds2RunDeferReason, Opds2RunLease, Opds2RunLeaseStatus,
};
use std::num::NonZeroU64;
use taviolo_core::jobs::JobState;
/// Actual compiled adapter contract selected for a run, separate from desired input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds2RunAdapter {
    Opds2V1,
}
impl Opds2RunAdapter {
    fn stored(self) -> i64 {
        match self {
            Self::Opds2V1 => 1,
        }
    }
    fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            1 => Ok(Self::Opds2V1),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}
/// Distinct installation-local handle; neither an acquisition ID nor a remote permit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds2RunId(i64);
impl RecurringOpds2RunId {
    /// # Errors
    /// Rejects zero and values outside the native signed handle domain.
    pub fn from_u64(value: u64) -> Result<Self, AcquisitionError> {
        i64::try_from(value)
            .ok()
            .filter(|v| *v > 0)
            .map(Self)
            .ok_or(AcquisitionError::InvalidOpds2Run)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
/// One stable interest owns one schedule identity. Revisions retain anchored history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds2ScheduleBinding {
    pub interest: RecurringInterestId,
    pub schedule: IntervalScheduleId,
    pub source: DiscoverySourceId,
    pub recorded_at: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds2ScheduleBound {
    pub binding: RecurringOpds2ScheduleBinding,
    pub replayed: bool,
}
/// Complete requested adoption for one exact anchored trigger. No URI is supplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds2RunInput {
    pub schedule: IntervalScheduleRef,
    pub previous: Option<IntervalSchedulePosition>,
    pub observed_at: i64,
    pub interest_revision: u64,
    pub configuration: Opds2SourceConfigurationRef,
    pub alias: Option<DiscoverySourceAliasRef>,
    pub context: RecurringInterestContext,
    pub adapter: Opds2RunAdapter,
    pub max_attempts: NonZeroU32,
}
/// Original plan and current native lifecycle metadata, never source completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringOpds2RunRecord {
    pub id: RecurringOpds2RunId,
    pub trigger: IntervalCycleReceipt,
    pub policy: RecurringCyclePolicySnapshot,
    pub configuration: Opds2SourceConfigurationRecord,
    pub adapter: Opds2RunAdapter,
    pub max_attempts: NonZeroU32,
    pub attempts: u32,
    pub state: JobState,
    pub recorded_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringOpds2RunPlanned {
    pub record: RecurringOpds2RunRecord,
    pub replayed: bool,
}

/// Explicit native retirement policy; this does not authorize HTTP dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds2RunFailureDisposition {
    Fail,
    RetryAt { not_before: i64 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2RunStoppedRecord {
    pub id: RecurringOpds2RunId,
    pub attempts: u32,
    pub max_attempts: NonZeroU32,
    pub state: JobState,
}
pub(in crate::persistence) enum Opds2RunOperation {
    Reconcile {
        scope: Scope,
        lease: Opds2RunLease,
        disposition: Opds2RunFailureDisposition,
    },
    Claim {
        scope: Scope,
        id: RecurringOpds2RunId,
        limits: Opds2RunClaimLimits,
    },
    Lease {
        scope: Scope,
        id: RecurringOpds2RunId,
    },
    Renew {
        scope: Scope,
        lease: Opds2RunLease,
        seconds: std::num::NonZeroU16,
    },
    Cancel {
        scope: Scope,
        id: RecurringOpds2RunId,
    },
    Uncertain {
        scope: Scope,
        lease: Opds2RunLease,
    },
    Recover {
        scope: Scope,
        limit: std::num::NonZeroU8,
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
        input: Box<RecurringOpds2RunInput>,
    },
    Inspect {
        scope: Scope,
        id: RecurringOpds2RunId,
    },
}
impl Opds2RunOperation {
    pub(in crate::persistence) fn scope(&self) -> Scope {
        match self {
            Self::Reconcile { scope, .. }
            | Self::Claim { scope, .. }
            | Self::Lease { scope, .. }
            | Self::Renew { scope, .. }
            | Self::Cancel { scope, .. }
            | Self::Uncertain { scope, .. }
            | Self::Recover { scope, .. }
            | Self::Bind { scope, .. }
            | Self::Binding { scope, .. }
            | Self::Plan { scope, .. }
            | Self::Inspect { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum Opds2RunOutcome {
    Stopped(Opds2RunStoppedRecord),
    Claimed(Opds2RunClaimDecision),
    Lease(Option<Box<Opds2RunLeaseStatus>>),
    Recovered(Vec<RecurringOpds2RunRecord>),
    Bound(RecurringOpds2ScheduleBound),
    Binding(Option<RecurringOpds2ScheduleBinding>),
    Planned(Option<Box<RecurringOpds2RunPlanned>>),
    Record(Option<Box<RecurringOpds2RunRecord>>),
}
impl StoreClient {
    async fn opds2_run(
        &self,
        op: Opds2RunOperation,
    ) -> Result<Opds2RunOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Opds2Run(op)))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds2Run(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Binds one unused native schedule to its scoped OPDS2 interest.
    /// # Errors
    /// Requires current grants and consistent unused scope; no timer or HTTP effect starts.
    pub async fn bind_recurring_opds2_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
        schedule: IntervalScheduleId,
    ) -> Result<RecurringOpds2ScheduleBound, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Bind {
                scope,
                interest,
                schedule,
            })
            .await?
        {
            Opds2RunOutcome::Bound(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Inspects the original association without private source access.
    /// # Errors
    /// Requires current scoped grants and complete immutable native metadata.
    pub async fn inspect_recurring_opds2_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
    ) -> Result<Option<RecurringOpds2ScheduleBinding>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Binding { scope, interest })
            .await?
        {
            Opds2RunOutcome::Binding(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Plans at most one exact anchored occurrence with its pinned typed configuration.
    /// # Errors
    /// New plans require enabled current intent/configuration and matching policy. Exact retries retain their original identity.
    pub async fn plan_next_recurring_opds2_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringOpds2RunInput,
    ) -> Result<Option<RecurringOpds2RunPlanned>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate(input).map_err(RequestError::Operation)?;
        match self
            .opds2_run(Opds2RunOperation::Plan {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            Opds2RunOutcome::Planned(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the original plan and current native lifecycle, not completion permission.
    /// # Errors
    /// Requires current scoped grants and consistent complete companions.
    pub async fn inspect_recurring_opds2_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
    ) -> Result<Option<RecurringOpds2RunRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Inspect { scope, id })
            .await?
        {
            Opds2RunOutcome::Record(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
fn validate(input: RecurringOpds2RunInput) -> Result<(), AcquisitionError> {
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
        return Err(AcquisitionError::InvalidOpds2Run);
    }
    Ok(())
}

pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds2RunOperation,
) -> Result<Opds2RunOutcome, AcquisitionError> {
    match op {
        Opds2RunOperation::Bind {
            scope,
            interest,
            schedule,
        } => planning::bind(c, scope, interest, schedule)
            .await
            .map(Opds2RunOutcome::Bound),
        Opds2RunOperation::Binding { scope, interest } => planning::binding(c, scope, interest)
            .await
            .map(Opds2RunOutcome::Binding),
        Opds2RunOperation::Plan { scope, input } => planning::plan(c, runtime, scope, *input)
            .await
            .map(|v| Opds2RunOutcome::Planned(v.map(Box::new))),
        Opds2RunOperation::Inspect { scope, id } => planning::read(c, runtime, scope, id)
            .await
            .map(|v| Opds2RunOutcome::Record(v.map(Box::new))),
        Opds2RunOperation::Reconcile {
            scope,
            lease,
            disposition,
        } => reconciliation::apply(c, runtime, scope, lease, disposition)
            .await
            .map(Opds2RunOutcome::Stopped),
        other => leases::apply(c, runtime, other).await,
    }
}

pub(super) async fn bound_schedule(
    c: &mut SqliteConnection,
    scope: Scope,
    schedule: IntervalScheduleId,
) -> Result<bool, AcquisitionError> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM recurring_opds2_schedule_bindings b JOIN interval_schedules s ON s.id=b.schedule_id WHERE b.schedule_id=? AND s.principal_id=? AND s.library_id=?)",
    )
    .bind(schedule.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64)
    .fetch_one(c)
    .await
    .map_err(Into::into)
}

pub(super) async fn require_unowned_cycle(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    let owned:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds2_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.cycle_id=? AND d.principal_id=? AND d.library_id=?)").bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_one(c).await?;
    if owned {
        Err(AcquisitionError::Opds2RunInterface)
    } else {
        Ok(())
    }
}
