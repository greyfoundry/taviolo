//! Typed native pending ownership uses the existing journal without initial feed resolution.
mod execution;
use super::*;
pub(in crate::persistence) use execution::active;
pub(super) use execution::apply;
pub(crate) use execution::{PendingOpds2Command, PendingOpds2Reply};
use std::num::NonZeroU16;

#[derive(Clone, Copy, Debug)]
pub struct PendingOpds2ClaimLimits {
    pub max_active: NonZeroU16,
    pub lease_seconds: NonZeroU16,
}
/// Native pending ownership, distinct from the HTTP consumer's lease type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingOpds2Lease(Opds2RunLease);
impl PendingOpds2Lease {
    #[must_use]
    pub fn attempt(self) -> Opds2RunAttempt {
        self.0.attempt()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingOpds2Claim {
    pub record: RecurringOpds2RunRecord,
    pub lease: PendingOpds2Lease,
    pub lease_until: i64,
}
#[derive(Debug)]
pub enum PendingOpds2ClaimDecision {
    Claimed(Box<PendingOpds2Claim>),
    Deferred(Opds2RunDeferReason),
}
/// Native saved-window completion, distinct from an HTTP document or media transfer receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingOpds2Drained {
    pub run: RecurringOpds2RunRecord,
    pub generation: NonZeroU32,
    pub recorded_at: i64,
}
impl StoreClient {
    /// Plans one exact anchored retained-window run without requesting the initial catalog.
    /// # Errors
    /// Requires the same scoped enabled intent, original typed configuration and matching policy.
    pub async fn plan_next_recurring_opds2_pending_drain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringOpds2RunInput,
    ) -> Result<Option<RecurringOpds2RunPlanned>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate(input).map_err(RequestError::Operation)?;
        match self
            .opds2_run(Opds2RunOperation::PlanPending {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            Opds2RunOutcome::Planned(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads committed native drain evidence after lost output, without opening source material.
    /// # Errors
    /// Requires current scoped grants, native pending mode and a complete stopped companion.
    pub async fn inspect_recurring_opds2_pending_result(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
    ) -> Result<Option<PendingOpds2Drained>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::PendingResult { scope, id })
            .await?
        {
            Opds2RunOutcome::PendingResult(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads original active native pending ownership without source-key access.
    /// # Errors
    /// Requires current scoped grants, pending mode and consistent native companions.
    pub async fn inspect_recurring_opds2_pending_lease(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
    ) -> Result<Option<PendingOpds2Claim>, RequestError<AcquisitionError>> {
        let Some(status) = self
            .inspect_recurring_opds2_run_lease(principal, library, operator_permits, id)
            .await?
        else {
            return Ok(None);
        };
        if status.record.mode != Opds2RunMode::PendingDrain {
            return Err(RequestError::Operation(AcquisitionError::Opds2RunInterface));
        }
        Ok(Some(PendingOpds2Claim {
            record: status.record,
            lease: PendingOpds2Lease(status.lease),
            lease_until: status.lease_until,
        }))
    }
    /// Claims bounded native pending work without resolving or requesting the initial feed.
    /// This is ownership metadata, not a stopped result, admission or completed download.
    /// # Errors
    /// Requires current scoped enabled intent, pending mode and valid native clock/fences.
    pub async fn claim_recurring_opds2_pending_drain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
        limits: PendingOpds2ClaimLimits,
    ) -> Result<PendingOpds2ClaimDecision, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::ClaimPending { scope, id, limits })
            .await?
        {
            Opds2RunOutcome::PendingClaimed(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn claim(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds2RunId,
    limits: PendingOpds2ClaimLimits,
) -> Result<PendingOpds2ClaimDecision, AcquisitionError> {
    let record = planning::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Opds2RunNotFound)?;
    if record.mode != Opds2RunMode::PendingDrain {
        return Err(AcquisitionError::Opds2RunInterface);
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let deferred = match record.state {
        JobState::Ready { not_before } if now < not_before => Some(Opds2RunDeferReason::NotDue),
        JobState::Ready { .. } => None,
        JobState::Running | JobState::Cancelling | JobState::Reconciling { .. } => {
            Some(Opds2RunDeferReason::AlreadyHeld)
        }
        _ => Some(Opds2RunDeferReason::Terminal),
    };
    if let Some(reason) = deferred {
        return Ok(PendingOpds2ClaimDecision::Deferred(reason));
    }
    leases::enabled(c, scope, &record).await?;
    let count = super::super::source_capacity::active(c).await?;
    if count >= i64::from(limits.max_active.get()) {
        return Ok(PendingOpds2ClaimDecision::Deferred(
            Opds2RunDeferReason::Capacity,
        ));
    }
    let until = now
        .checked_add(i64::from(limits.lease_seconds.get()))
        .ok_or(AcquisitionError::Clock)?;
    let stored = leases::commit_claim(c, runtime, scope, record, now, until).await?;
    Ok(PendingOpds2ClaimDecision::Claimed(Box::new(
        PendingOpds2Claim {
            record: stored.record,
            lease: PendingOpds2Lease(stored.lease),
            lease_until: stored.lease_until,
        },
    )))
}

pub(super) async fn read_result(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds2RunId,
) -> Result<Option<PendingOpds2Drained>, AcquisitionError> {
    let Some(run) = planning::read(c, runtime, scope, id).await? else {
        return Ok(None);
    };
    if run.mode != Opds2RunMode::PendingDrain {
        return Err(AcquisitionError::Opds2RunInterface);
    }
    if run.state != JobState::Completed {
        return Ok(None);
    }
    let (generation, recorded_at): (i64, i64) = sqlx::query_as(
        "SELECT generation,recorded_at FROM recurring_opds2_pending_results WHERE run_id=?",
    )
    .bind(id.0)
    .fetch_one(c)
    .await?;
    let generation = u32::try_from(generation)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(AcquisitionError::Integrity)?;
    if generation.get() != run.attempts || recorded_at < 0 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(PendingOpds2Drained {
        run,
        generation,
        recorded_at,
    }))
}
