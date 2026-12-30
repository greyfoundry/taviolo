//! Typed native pending ownership uses the existing journal without initial feed resolution.
mod execution;
use super::*;
pub(in crate::persistence) use execution::active;
pub(super) use execution::apply;
pub(crate) use execution::{PendingOpds12Command, PendingOpds12Reply};
use std::num::NonZeroU16;

#[derive(Clone, Copy, Debug)]
pub struct PendingOpds12ClaimLimits {
    pub max_active: NonZeroU16,
    pub lease_seconds: NonZeroU16,
}
/// Native pending ownership, distinct from the HTTP consumer's lease type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingOpds12Lease(Opds12RunLease);
impl PendingOpds12Lease {
    #[must_use]
    pub fn attempt(self) -> Opds12RunAttempt {
        self.0.attempt()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingOpds12Claim {
    pub record: RecurringOpds12RunRecord,
    pub lease: PendingOpds12Lease,
    pub lease_until: i64,
}
#[derive(Debug)]
pub enum PendingOpds12ClaimDecision {
    Claimed(Box<PendingOpds12Claim>),
    Deferred(Opds12RunDeferReason),
}
/// Native saved-window completion, distinct from an HTTP document or media transfer receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingOpds12Drained {
    pub run: RecurringOpds12RunRecord,
    pub generation: NonZeroU32,
    pub recorded_at: i64,
}
impl StoreClient {
    /// Plans one exact anchored retained-window run without requesting the initial catalog.
    /// # Errors
    /// Requires the same scoped enabled intent, original typed configuration and matching policy.
    pub async fn plan_next_recurring_opds12_pending_drain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringOpds12RunInput,
    ) -> Result<Option<RecurringOpds12RunPlanned>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate(input).map_err(RequestError::Operation)?;
        match self
            .opds12_run(Opds12RunOperation::PlanPending {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            Opds12RunOutcome::Planned(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads committed native drain evidence after lost output, without opening source material.
    /// # Errors
    /// Requires current scoped grants, native pending mode and a complete stopped companion.
    pub async fn inspect_recurring_opds12_pending_result(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
    ) -> Result<Option<PendingOpds12Drained>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::PendingResult { scope, id })
            .await?
        {
            Opds12RunOutcome::PendingResult(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads original active native pending ownership without source-key access.
    /// # Errors
    /// Requires current scoped grants, pending mode and consistent native companions.
    pub async fn inspect_recurring_opds12_pending_lease(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
    ) -> Result<Option<PendingOpds12Claim>, RequestError<AcquisitionError>> {
        let Some(status) = self
            .inspect_recurring_opds12_run_lease(principal, library, operator_permits, id)
            .await?
        else {
            return Ok(None);
        };
        if status.record.mode != Opds12RunMode::PendingDrain {
            return Err(RequestError::Operation(
                AcquisitionError::Opds12RunInterface,
            ));
        }
        Ok(Some(PendingOpds12Claim {
            record: status.record,
            lease: PendingOpds12Lease(status.lease),
            lease_until: status.lease_until,
        }))
    }
    /// Claims bounded native pending work without resolving or requesting the initial feed.
    /// This is ownership metadata, not a stopped result, admission or completed download.
    /// # Errors
    /// Requires current scoped enabled intent, pending mode and valid native clock/fences.
    pub async fn claim_recurring_opds12_pending_drain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
        limits: PendingOpds12ClaimLimits,
    ) -> Result<PendingOpds12ClaimDecision, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::ClaimPending { scope, id, limits })
            .await?
        {
            Opds12RunOutcome::PendingClaimed(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn claim(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds12RunId,
    limits: PendingOpds12ClaimLimits,
) -> Result<PendingOpds12ClaimDecision, AcquisitionError> {
    let record = planning::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Opds12RunNotFound)?;
    if record.mode != Opds12RunMode::PendingDrain {
        return Err(AcquisitionError::Opds12RunInterface);
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let deferred = match record.state {
        JobState::Ready { not_before } if now < not_before => Some(Opds12RunDeferReason::NotDue),
        JobState::Ready { .. } => None,
        JobState::Running | JobState::Cancelling | JobState::Reconciling { .. } => {
            Some(Opds12RunDeferReason::AlreadyHeld)
        }
        _ => Some(Opds12RunDeferReason::Terminal),
    };
    if let Some(reason) = deferred {
        return Ok(PendingOpds12ClaimDecision::Deferred(reason));
    }
    leases::enabled(c, scope, &record).await?;
    let count = super::super::source_capacity::active(c).await?;
    if count >= i64::from(limits.max_active.get()) {
        return Ok(PendingOpds12ClaimDecision::Deferred(
            Opds12RunDeferReason::Capacity,
        ));
    }
    let until = now
        .checked_add(i64::from(limits.lease_seconds.get()))
        .ok_or(AcquisitionError::Clock)?;
    let stored = leases::commit_claim(c, runtime, scope, record, now, until).await?;
    Ok(PendingOpds12ClaimDecision::Claimed(Box::new(
        PendingOpds12Claim {
            record: stored.record,
            lease: PendingOpds12Lease(stored.lease),
            lease_until: stored.lease_until,
        },
    )))
}

pub(super) async fn read_result(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds12RunId,
) -> Result<Option<PendingOpds12Drained>, AcquisitionError> {
    let Some(run) = planning::read(c, runtime, scope, id).await? else {
        return Ok(None);
    };
    if run.mode != Opds12RunMode::PendingDrain {
        return Err(AcquisitionError::Opds12RunInterface);
    }
    if run.state != JobState::Completed {
        return Ok(None);
    }
    let (generation, recorded_at): (i64, i64) = sqlx::query_as(
        "SELECT generation,recorded_at FROM recurring_opds12_pending_results WHERE run_id=?",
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
    Ok(Some(PendingOpds12Drained {
        run,
        generation,
        recorded_at,
    }))
}
