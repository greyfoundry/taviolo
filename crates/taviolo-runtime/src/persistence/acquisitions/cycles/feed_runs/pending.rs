//! Typed native pending ownership uses the existing journal without initial feed resolution.
mod execution;
use super::*;
pub(crate) use execution::{PendingFeedCommand, PendingFeedReply};
pub(super) use execution::{active, apply};
use std::num::NonZeroU16;

#[derive(Clone, Copy, Debug)]
pub struct PendingFeedClaimLimits {
    pub max_active: NonZeroU16,
    pub lease_seconds: NonZeroU16,
}
/// Native pending ownership, distinct from the HTTP consumer's lease type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingFeedLease(FeedRunLease);
impl PendingFeedLease {
    #[must_use]
    pub fn attempt(self) -> FeedRunAttempt {
        self.0.attempt()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingFeedClaim {
    pub record: RecurringFeedRunRecord,
    pub lease: PendingFeedLease,
    pub lease_until: i64,
}
#[derive(Debug)]
pub enum PendingFeedClaimDecision {
    Claimed(Box<PendingFeedClaim>),
    Deferred(FeedRunDeferReason),
}
/// Native saved-window completion, distinct from an HTTP document or media transfer receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingFeedDrained {
    pub run: RecurringFeedRunRecord,
    pub generation: NonZeroU32,
    pub recorded_at: i64,
}
impl StoreClient {
    /// Reads committed native drain evidence after lost output, without opening source material.
    /// # Errors
    /// Requires current scoped grants, native pending mode and a complete stopped companion.
    pub async fn inspect_recurring_feed_pending_result(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringFeedRunId,
    ) -> Result<Option<PendingFeedDrained>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::PendingResult { scope, id })
            .await?
        {
            FeedRunOutcome::PendingResult(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads original active native pending ownership without source-key access.
    /// # Errors
    /// Requires current scoped grants, pending mode and consistent native companions.
    pub async fn inspect_recurring_feed_pending_lease(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringFeedRunId,
    ) -> Result<Option<PendingFeedClaim>, RequestError<AcquisitionError>> {
        let Some(status) = self
            .inspect_recurring_feed_run_lease(principal, library, operator_permits, id)
            .await?
        else {
            return Ok(None);
        };
        if status.record.mode != FeedRunMode::PendingDrain {
            return Err(RequestError::Operation(
                AcquisitionError::FeedRunModeMismatch,
            ));
        }
        Ok(Some(PendingFeedClaim {
            record: status.record,
            lease: PendingFeedLease(status.lease),
            lease_until: status.lease_until,
        }))
    }
    /// Claims bounded native pending work without resolving or requesting the initial feed.
    /// This is ownership metadata, not a stopped result, admission or completed download.
    /// # Errors
    /// Requires current scoped enabled intent, pending mode and valid native clock/fences.
    pub async fn claim_recurring_feed_pending_drain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringFeedRunId,
        limits: PendingFeedClaimLimits,
    ) -> Result<PendingFeedClaimDecision, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::ClaimPending { scope, id, limits })
            .await?
        {
            FeedRunOutcome::PendingClaimed(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn claim(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringFeedRunId,
    limits: PendingFeedClaimLimits,
) -> Result<PendingFeedClaimDecision, AcquisitionError> {
    let record = planning::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::FeedRunNotFound)?;
    if record.mode != FeedRunMode::PendingDrain {
        return Err(AcquisitionError::FeedRunModeMismatch);
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let deferred = match record.state {
        JobState::Ready { not_before } if now < not_before => Some(FeedRunDeferReason::NotDue),
        JobState::Ready { .. } => None,
        JobState::Running | JobState::Cancelling | JobState::Reconciling { .. } => {
            Some(FeedRunDeferReason::AlreadyHeld)
        }
        _ => Some(FeedRunDeferReason::Terminal),
    };
    if let Some(reason) = deferred {
        return Ok(PendingFeedClaimDecision::Deferred(reason));
    }
    leases::enabled(c, scope, &record).await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM recurring_feed_attempts WHERE active_run_id IS NOT NULL",
    )
    .fetch_one(&mut *c)
    .await?;
    if count >= i64::from(limits.max_active.get()) {
        return Ok(PendingFeedClaimDecision::Deferred(
            FeedRunDeferReason::Capacity,
        ));
    }
    let until = now
        .checked_add(i64::from(limits.lease_seconds.get()))
        .ok_or(AcquisitionError::Clock)?;
    let stored = leases::commit_claim(c, runtime, scope, record, now, until).await?;
    Ok(PendingFeedClaimDecision::Claimed(Box::new(
        PendingFeedClaim {
            record: stored.record,
            lease: PendingFeedLease(stored.lease),
            lease_until: stored.lease_until,
        },
    )))
}

pub(super) async fn read_result(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringFeedRunId,
) -> Result<Option<PendingFeedDrained>, AcquisitionError> {
    let Some(run) = planning::read(c, runtime, scope, id).await? else {
        return Ok(None);
    };
    if run.mode != FeedRunMode::PendingDrain {
        return Err(AcquisitionError::FeedRunModeMismatch);
    }
    if run.state != JobState::Completed {
        return Ok(None);
    }
    let (generation, recorded_at): (i64, i64) = sqlx::query_as(
        "SELECT generation,recorded_at FROM recurring_feed_pending_results WHERE run_id=?",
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
    Ok(Some(PendingFeedDrained {
        run,
        generation,
        recorded_at,
    }))
}
