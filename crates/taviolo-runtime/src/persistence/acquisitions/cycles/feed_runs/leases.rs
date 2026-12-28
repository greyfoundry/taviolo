//! Native claims compose the existing pure job policy without starting an effect.
use super::*;
use crate::adapters::sources::feeds::FeedLimits;
use std::num::NonZeroU16;
mod backend;
pub(super) use backend::{apply, commit_claim, enabled, exact, incarnation, job, state};

/// Fresh operator ceilings, separate from the immutable declared input.
#[derive(Clone, Copy, Debug)]
pub struct FeedRunClaimLimits {
    pub max_active: NonZeroU16,
    pub lease_seconds: NonZeroU16,
    pub feed: FeedLimits,
}
/// Typed source-run fence; an acquisition handle cannot be substituted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedRunAttempt {
    pub run: RecurringFeedRunId,
    pub incarnation: NonZeroU128,
    pub generation: NonZeroU32,
}
/// Exact store-owner and attempt position, never a remote credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedRunLease {
    pub(super) attempt: FeedRunAttempt,
    pub(super) owner: NonZeroU128,
}
impl FeedRunLease {
    #[must_use]
    pub fn attempt(self) -> FeedRunAttempt {
        self.attempt
    }
}
/// A committed claim exposes only its original private configured input.
#[derive(Debug)]
pub struct FeedRunClaim {
    pub record: RecurringFeedRunRecord,
    pub lease: FeedRunLease,
    pub lease_until: i64,
    pub configuration: ResolvedFeedSourceConfiguration,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedRunDeferReason {
    AlreadyHeld,
    NotDue,
    Capacity,
    Terminal,
    SourceCooldown { not_before: Option<i64> },
    HostCooldown { not_before: Option<i64> },
}
#[derive(Debug)]
pub enum FeedRunClaimDecision {
    Claimed(Box<FeedRunClaim>),
    Deferred(FeedRunDeferReason),
}
/// Active ownership metadata is not stopped or completed evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedRunLeaseStatus {
    pub record: RecurringFeedRunRecord,
    pub lease: FeedRunLease,
    pub lease_until: i64,
}
/// Runtime-only single-dispatch input delivered after the native fence commits.
pub(crate) struct FeedRunDispatch {
    pub(crate) claim: FeedRunClaim,
}
impl StoreClient {
    pub(crate) fn begin_feed_run_blocking(
        &self,
        input: crate::sources::http::feed::FeedRunExecutionInput,
    ) -> Result<FeedRunDispatch, RequestError<AcquisitionError>> {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self.acquisition_blocking(AcquisitionOperation::Cycle(CycleOperation::FeedRun(
            FeedRunOperation::Begin {
                scope,
                lease: input.lease,
                limits: input.limits,
                on_failure: input.on_failure,
            },
        )))? {
            AcquisitionOutcome::Cycle(CycleOutcome::FeedRun(FeedRunOutcome::Dispatch(v))) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) async fn current_feed_run_claim(
        &self,
        input: crate::sources::http::feed::FeedRunExecutionInput,
    ) -> Result<FeedRunClaim, RequestError<AcquisitionError>> {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self
            .feed_run(FeedRunOperation::Current {
                scope,
                lease: input.lease,
                limits: input.limits,
            })
            .await?
        {
            FeedRunOutcome::Claimed(FeedRunClaimDecision::Claimed(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Marks a bounded scoped batch of prior-owner or expired attempts uncertain.
    /// This retains every original attempt, budget and capacity reservation.
    /// # Errors
    /// Requires current scoped grants and complete native ownership companions.
    pub async fn recover_recurring_feed_runs(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        limit: std::num::NonZeroU8,
    ) -> Result<Vec<RecurringFeedRunRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Recover { scope, limit })
            .await?
        {
            FeedRunOutcome::Recovered(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Claims one exact due run, with fresh enablement, grants and hard ceilings.
    /// # Errors
    /// Refuses inconsistent metadata or an unavailable original private input before consuming an attempt.
    pub async fn claim_recurring_feed_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringFeedRunId,
        limits: FeedRunClaimLimits,
    ) -> Result<FeedRunClaimDecision, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Claim { scope, id, limits })
            .await?
        {
            FeedRunOutcome::Claimed(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Renews exact live ownership without shortening its deadline.
    /// # Errors
    /// Requires the current owner, live running attempt, enabled intent and current grants.
    pub async fn renew_recurring_feed_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        lease: FeedRunLease,
        seconds: NonZeroU16,
    ) -> Result<FeedRunLeaseStatus, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Renew {
                scope,
                lease,
                seconds,
            })
            .await?
        {
            FeedRunOutcome::Lease(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Requests cancellation. Active work retains its generation and capacity.
    /// # Errors
    /// Requires current scoped grants and an original complete run.
    pub async fn cancel_recurring_feed_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringFeedRunId,
    ) -> Result<RecurringFeedRunRecord, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Cancel { scope, id })
            .await?
        {
            FeedRunOutcome::Record(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Records uncertainty without inferring that work stopped or is safe to repeat.
    /// # Errors
    /// Requires an exact current owner and active attempt under current scoped grants.
    pub async fn mark_recurring_feed_run_uncertain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        lease: FeedRunLease,
    ) -> Result<RecurringFeedRunRecord, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Uncertain { scope, lease })
            .await?
        {
            FeedRunOutcome::Record(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads active lease metadata without opening private source material.
    /// # Errors
    /// Requires current scoped grants and native companion consistency.
    pub async fn inspect_recurring_feed_run_lease(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringFeedRunId,
    ) -> Result<Option<FeedRunLeaseStatus>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self.feed_run(FeedRunOperation::Lease { scope, id }).await? {
            FeedRunOutcome::Lease(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
