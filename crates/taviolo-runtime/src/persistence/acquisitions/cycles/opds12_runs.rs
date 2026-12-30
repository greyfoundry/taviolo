//! Typed OPDS1.2 configured ownership through the existing acquisition owner.
mod ready;
pub use ready::{Opds12RunReadyCursor, Opds12RunReadyPage, Opds12RunReadyQuery};
mod cooldown;
mod execution;
mod host_cooldown;
mod observation;
mod pending;
mod projection;
pub(super) use cooldown::gate as source_specific_cooldown;
pub use cooldown::{Opds12RunCooldown, Opds12RunCooldownCleared};
pub(crate) use execution::Opds12RunDispatch;
pub(in crate::persistence) use host_cooldown::restriction as opds12_host_restriction;
pub use host_cooldown::{
    Opds12HostCooldownCleared, Opds12HostCooldownId, Opds12HostCooldownMetadata,
    Opds12HostCooldownPage,
};
pub use observation::Opds12RunObserved;
pub(in crate::persistence) use pending::active as active_pending_cycle;
pub use pending::{
    PendingOpds12Claim, PendingOpds12ClaimDecision, PendingOpds12ClaimLimits, PendingOpds12Drained,
    PendingOpds12Lease,
};
pub(crate) use pending::{PendingOpds12Command, PendingOpds12Reply};
mod leases;
mod model;
mod planning;
mod reconciliation;
use super::*;
use crate::persistence::recurring_interests::{RecurringInterestContext, RecurringInterestId};
pub use leases::{
    Opds12RunAttempt, Opds12RunClaim, Opds12RunClaimDecision, Opds12RunClaimLimits,
    Opds12RunDeferReason, Opds12RunLease, Opds12RunLeaseStatus,
};
pub use model::{
    Opds12RunAdapter, Opds12RunFailureDisposition, Opds12RunMode, Opds12RunStoppedRecord,
    RecurringOpds12RunId, RecurringOpds12RunInput, RecurringOpds12RunPlanned,
    RecurringOpds12RunRecord, RecurringOpds12ScheduleBinding, RecurringOpds12ScheduleBound,
};
use std::num::NonZeroU64;
use taviolo_core::jobs::JobState;
pub(in crate::persistence) enum Opds12RunOperation {
    Ready {
        scope: Scope,
        query: Opds12RunReadyQuery,
    },
    PlanPending {
        scope: Scope,
        input: Box<RecurringOpds12RunInput>,
    },
    ClaimPending {
        scope: Scope,
        id: RecurringOpds12RunId,
        limits: PendingOpds12ClaimLimits,
    },
    PendingResult {
        scope: Scope,
        id: RecurringOpds12RunId,
    },
    Pending {
        scope: Scope,
        command: Box<PendingOpds12Command>,
    },
    Project {
        scope: Scope,
        id: RecurringOpds12RunId,
        eligibility: Vec<DiscoveryEligibility>,
    },
    Feedback(Box<crate::sources::http::opds12::Opds12RunCooldownObservation>),
    Cooldown {
        scope: Scope,
        source: DiscoverySourceId,
    },
    ClearCooldown {
        scope: Scope,
        source: DiscoverySourceId,
        expected: NonZeroU64,
    },
    HostInspect {
        scope: Scope,
        id: Opds12HostCooldownId,
    },
    HostList {
        scope: Scope,
        after: Option<Opds12HostCooldownId>,
        limit: std::num::NonZeroU8,
    },
    HostClear {
        scope: Scope,
        id: Opds12HostCooldownId,
        expected: NonZeroU64,
    },
    KnownObservation {
        scope: Scope,
        input: crate::sources::http::opds12::Opds12RunExecutionInput,
    },
    Observation {
        scope: Scope,
        id: RecurringOpds12RunId,
    },
    Stopped(Box<crate::sources::http::opds12::StoppedOpds12Run>),
    Begin {
        scope: Scope,
        input: crate::sources::http::opds12::Opds12RunExecutionInput,
    },
    Current {
        scope: Scope,
        input: crate::sources::http::opds12::Opds12RunExecutionInput,
    },
    SourceGate {
        scope: Scope,
        input: crate::sources::http::opds12::Opds12RunExecutionInput,
        host: super::super::SourceHost,
    },
    Reconcile {
        scope: Scope,
        lease: Opds12RunLease,
        disposition: Opds12RunFailureDisposition,
    },
    Claim {
        scope: Scope,
        id: RecurringOpds12RunId,
        limits: Opds12RunClaimLimits,
    },
    Lease {
        scope: Scope,
        id: RecurringOpds12RunId,
    },
    Renew {
        scope: Scope,
        lease: Opds12RunLease,
        seconds: std::num::NonZeroU16,
    },
    Cancel {
        scope: Scope,
        id: RecurringOpds12RunId,
    },
    Uncertain {
        scope: Scope,
        lease: Opds12RunLease,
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
        input: Box<RecurringOpds12RunInput>,
    },
    Inspect {
        scope: Scope,
        id: RecurringOpds12RunId,
    },
}
impl Opds12RunOperation {
    pub(in crate::persistence) fn scope(&self) -> Scope {
        match self {
            Self::Ready { scope, .. } => *scope,
            Self::Feedback(proof) => {
                let input = proof.input();
                Scope {
                    principal: input.principal,
                    library: input.library,
                    permits: true,
                }
            }
            Self::Stopped(proof) => {
                let input = proof.input();
                Scope {
                    principal: input.principal,
                    library: input.library,
                    permits: true,
                }
            }
            Self::PlanPending { scope, .. }
            | Self::ClaimPending { scope, .. }
            | Self::PendingResult { scope, .. }
            | Self::Pending { scope, .. }
            | Self::Project { scope, .. }
            | Self::Cooldown { scope, .. }
            | Self::ClearCooldown { scope, .. }
            | Self::HostInspect { scope, .. }
            | Self::HostList { scope, .. }
            | Self::HostClear { scope, .. }
            | Self::KnownObservation { scope, .. }
            | Self::Observation { scope, .. }
            | Self::Begin { scope, .. }
            | Self::Current { scope, .. }
            | Self::SourceGate { scope, .. } => *scope,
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
impl Opds12RunOperation {
    pub(super) fn stopped_receipt(&self) -> bool {
        matches!(self, Self::Stopped(_) | Self::Feedback(_))
            || matches!(self, Self::Pending {command,..} if matches!(command.as_ref(),PendingOpds12Command::Stopped(_)))
    }
}
pub(in crate::persistence) enum Opds12RunOutcome {
    Ready(Opds12RunReadyPage),
    Pending(PendingOpds12Reply),
    PendingClaimed(PendingOpds12ClaimDecision),
    PendingResult(Option<Box<PendingOpds12Drained>>),
    Projected(Box<Opds12ProjectionSaved>),
    Observed(Option<Box<Opds12RunObserved>>),
    Dispatch(Box<Opds12RunDispatch>),
    SourceGate(Option<super::super::SourceCooldownDelay>),
    Cooldown(Option<Opds12RunCooldown>),
    CooldownCleared(Opds12RunCooldownCleared),
    Host(Option<Opds12HostCooldownMetadata>),
    HostPage(Opds12HostCooldownPage),
    HostCleared(Opds12HostCooldownCleared),
    Stopped(Opds12RunStoppedRecord),
    Claimed(Opds12RunClaimDecision),
    Lease(Option<Box<Opds12RunLeaseStatus>>),
    Recovered(Vec<RecurringOpds12RunRecord>),
    Bound(RecurringOpds12ScheduleBound),
    Binding(Option<RecurringOpds12ScheduleBinding>),
    Planned(Option<Box<RecurringOpds12RunPlanned>>),
    Record(Option<Box<RecurringOpds12RunRecord>>),
}
impl StoreClient {
    async fn opds12_run(
        &self,
        op: Opds12RunOperation,
    ) -> Result<Opds12RunOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Opds12Run(op)))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds12Run(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Binds one unused native schedule to its scoped OPDS 1.2 interest.
    /// # Errors
    /// Requires current grants and consistent unused scope; no timer or HTTP effect starts.
    pub async fn bind_recurring_opds12_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
        schedule: IntervalScheduleId,
    ) -> Result<RecurringOpds12ScheduleBound, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Bind {
                scope,
                interest,
                schedule,
            })
            .await?
        {
            Opds12RunOutcome::Bound(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Inspects the original association without private source access.
    /// # Errors
    /// Requires current scoped grants and complete immutable native metadata.
    pub async fn inspect_recurring_opds12_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
    ) -> Result<Option<RecurringOpds12ScheduleBinding>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Binding { scope, interest })
            .await?
        {
            Opds12RunOutcome::Binding(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Plans at most one exact anchored occurrence with its pinned typed configuration.
    /// # Errors
    /// New plans require enabled current intent/configuration and matching policy. Exact retries retain their original identity.
    pub async fn plan_next_recurring_opds12_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringOpds12RunInput,
    ) -> Result<Option<RecurringOpds12RunPlanned>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate(input).map_err(RequestError::Operation)?;
        match self
            .opds12_run(Opds12RunOperation::Plan {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            Opds12RunOutcome::Planned(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the original plan and current native lifecycle, not completion permission.
    /// # Errors
    /// Requires current scoped grants and consistent complete companions.
    pub async fn inspect_recurring_opds12_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
    ) -> Result<Option<RecurringOpds12RunRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Inspect { scope, id })
            .await?
        {
            Opds12RunOutcome::Record(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
fn validate(input: RecurringOpds12RunInput) -> Result<(), AcquisitionError> {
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
        return Err(AcquisitionError::InvalidOpds12Run);
    }
    Ok(())
}

pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds12RunOperation,
) -> Result<Opds12RunOutcome, AcquisitionError> {
    match op {
        Opds12RunOperation::Ready { scope, query } => ready::read(c, runtime, scope, query)
            .await
            .map(Opds12RunOutcome::Ready),
        Opds12RunOperation::PlanPending { scope, input } => {
            planning::plan_mode(c, runtime, scope, *input, Opds12RunMode::PendingDrain)
                .await
                .map(|v| Opds12RunOutcome::Planned(v.map(Box::new)))
        }
        Opds12RunOperation::ClaimPending { scope, id, limits } => {
            pending::claim(c, runtime, scope, id, limits)
                .await
                .map(Opds12RunOutcome::PendingClaimed)
        }
        Opds12RunOperation::PendingResult { scope, id } => {
            pending::read_result(c, runtime, scope, id)
                .await
                .map(|v| Opds12RunOutcome::PendingResult(v.map(Box::new)))
        }
        Opds12RunOperation::Pending { scope, command } => {
            pending::apply(c, runtime, scope, *command)
                .await
                .map(Opds12RunOutcome::Pending)
        }
        Opds12RunOperation::KnownObservation { scope, input } => {
            observation::known(c, runtime, scope, input)
                .await
                .map(|v| Opds12RunOutcome::Observed(v.map(Box::new)))
        }
        Opds12RunOperation::Project {
            scope,
            id,
            eligibility,
        } => projection::apply(c, runtime, scope, id, eligibility)
            .await
            .map(|v| Opds12RunOutcome::Projected(Box::new(v))),
        Opds12RunOperation::Observation { scope, id } => observation::read(c, runtime, scope, id)
            .await
            .map(|v| Opds12RunOutcome::Observed(v.map(Box::new))),
        Opds12RunOperation::Stopped(proof) => observation::stopped(c, runtime, *proof).await,
        op @ (Opds12RunOperation::Begin { .. }
        | Opds12RunOperation::Current { .. }
        | Opds12RunOperation::SourceGate { .. }) => execution::apply(c, runtime, op).await,
        op @ (Opds12RunOperation::Feedback(_)
        | Opds12RunOperation::Cooldown { .. }
        | Opds12RunOperation::ClearCooldown { .. }) => cooldown::apply(c, runtime, op).await,
        op @ (Opds12RunOperation::HostInspect { .. }
        | Opds12RunOperation::HostList { .. }
        | Opds12RunOperation::HostClear { .. }) => host_cooldown::apply(c, op).await,
        Opds12RunOperation::Bind {
            scope,
            interest,
            schedule,
        } => planning::bind(c, scope, interest, schedule)
            .await
            .map(Opds12RunOutcome::Bound),
        Opds12RunOperation::Binding { scope, interest } => planning::binding(c, scope, interest)
            .await
            .map(Opds12RunOutcome::Binding),
        Opds12RunOperation::Plan { scope, input } => planning::plan(c, runtime, scope, *input)
            .await
            .map(|v| Opds12RunOutcome::Planned(v.map(Box::new))),
        Opds12RunOperation::Inspect { scope, id } => planning::read(c, runtime, scope, id)
            .await
            .map(|v| Opds12RunOutcome::Record(v.map(Box::new))),
        Opds12RunOperation::Reconcile {
            scope,
            lease,
            disposition,
        } => reconciliation::apply(c, runtime, scope, lease, disposition)
            .await
            .map(Opds12RunOutcome::Stopped),
        other => leases::apply(c, runtime, other).await,
    }
}
/// Existing historical fixture helpers can use their published pre37 manifest.
/// Current37 operations always require the new family and retain startup schema validation.
pub(super) async fn installed(c: &mut SqliteConnection) -> Result<bool, AcquisitionError> {
    let version: i64 = sqlx::query_scalar("SELECT coalesce(max(version),0) FROM _sqlx_migrations")
        .fetch_one(c)
        .await?;
    Ok(version >= 37)
}
pub(super) async fn binding_used(
    c: &mut SqliteConnection,
    interest: RecurringInterestId,
    schedule: IntervalScheduleId,
) -> Result<bool, AcquisitionError> {
    if !installed(c).await? {
        return Ok(false);
    }
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings WHERE interest_id=? OR schedule_id=?)").bind(interest.get() as i64).bind(schedule.get() as i64).fetch_one(c).await.map_err(Into::into)
}
pub(super) async fn bound_schedule(
    c: &mut SqliteConnection,
    scope: Scope,
    schedule: IntervalScheduleId,
) -> Result<bool, AcquisitionError> {
    if !installed(c).await? {
        return Ok(false);
    }
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings b JOIN interval_schedules s ON s.id=b.schedule_id WHERE b.schedule_id=? AND s.principal_id=? AND s.library_id=?)",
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
    if !installed(c).await? {
        return Ok(());
    }
    let owned:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds12_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.cycle_id=? AND d.principal_id=? AND d.library_id=?)").bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_one(c).await?;
    if owned {
        Err(AcquisitionError::Opds12RunInterface)
    } else {
        Ok(())
    }
}

pub(super) async fn installed_transport(
    c: &mut SqliteConnection,
) -> Result<bool, AcquisitionError> {
    let version: i64 = sqlx::query_scalar("SELECT coalesce(max(version),0) FROM _sqlx_migrations")
        .fetch_one(c)
        .await?;
    Ok(version >= 38)
}

#[cfg(test)]
mod fixtures;
#[cfg(test)]
pub(in crate::persistence) use fixtures::{
    opds12_pending_item_fixture, opds12_review_fixture, opds12_run_37_fixture,
};
#[cfg(test)]
mod transaction_tests;

// Share the existing complete stopped-observation read with explicit identity review.
pub(in crate::persistence) async fn read_owned_opds12_observation(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds12RunId,
) -> Result<Option<Opds12RunObserved>, AcquisitionError> {
    observation::read(c, runtime, scope, id).await
}

pub(in crate::persistence) async fn pending_installed(
    c: &mut SqliteConnection,
) -> Result<bool, AcquisitionError> {
    planning::installed_pending(c).await
}
pub(in crate::persistence) async fn require_completed_pending_cycle(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    let id: Option<i64> = sqlx::query_scalar("SELECT r.id FROM recurring_opds12_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.cycle_id=? AND d.principal_id=? AND d.library_id=?").bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let id = RecurringOpds12RunId(id.ok_or(AcquisitionError::CycleConflict)?);
    let record = planning::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if record.mode != Opds12RunMode::PendingDrain {
        return Err(AcquisitionError::CycleConflict);
    }
    pending::read_result(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Opds12RunInterface)?;
    Ok(())
}
