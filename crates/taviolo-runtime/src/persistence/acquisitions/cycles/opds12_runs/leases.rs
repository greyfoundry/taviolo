//! Native claims compose the existing pure job policy without starting an effect.
use super::*;
use crate::adapters::sources::opds::Opds12Limits;
use std::num::NonZeroU16;
mod backend;
pub(super) use backend::{apply, commit_claim, enabled, exact, fits, incarnation, job, state};

/// Fresh operator ceilings, separate from the immutable declared input.
#[derive(Clone, Copy, Debug)]
pub struct Opds12RunClaimLimits {
    pub max_active: NonZeroU16,
    pub lease_seconds: NonZeroU16,
    pub opds: Opds12Limits,
}
/// Typed source-run fence; an acquisition handle cannot be substituted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12RunAttempt {
    pub run: RecurringOpds12RunId,
    pub incarnation: NonZeroU128,
    pub generation: NonZeroU32,
}
/// Exact store-owner and attempt position, never a remote credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12RunLease {
    pub(super) attempt: Opds12RunAttempt,
    pub(super) owner: NonZeroU128,
}
impl Opds12RunLease {
    #[must_use]
    pub fn attempt(self) -> Opds12RunAttempt {
        self.attempt
    }
}
/// A committed claim exposes only its original private configured input.
#[derive(Debug)]
pub struct Opds12RunClaim {
    pub record: RecurringOpds12RunRecord,
    pub lease: Opds12RunLease,
    pub lease_until: i64,
    pub configuration: ResolvedOpds12SourceConfiguration,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12RunDeferReason {
    AlreadyHeld,
    NotDue,
    Capacity,
    Terminal,
    SourceCooldown { not_before: Option<i64> },
    HostCooldown { not_before: Option<i64> },
}
#[derive(Debug)]
pub enum Opds12RunClaimDecision {
    Claimed(Box<Opds12RunClaim>),
    Deferred(Opds12RunDeferReason),
}
/// Active ownership metadata is not stopped or completed evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12RunLeaseStatus {
    pub record: RecurringOpds12RunRecord,
    pub lease: Opds12RunLease,
    pub lease_until: i64,
}
impl StoreClient {
    /// Marks a bounded scoped batch of prior-owner or expired attempts uncertain.
    /// This retains every original attempt, budget and capacity reservation.
    /// # Errors
    /// Requires current scoped grants and complete native ownership companions.
    pub async fn recover_recurring_opds12_runs(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        limit: std::num::NonZeroU8,
    ) -> Result<Vec<RecurringOpds12RunRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Recover { scope, limit })
            .await?
        {
            Opds12RunOutcome::Recovered(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Claims one exact due run, with fresh enablement, grants and hard ceilings.
    /// # Errors
    /// Refuses inconsistent metadata or an unavailable original private input before consuming an attempt.
    pub async fn claim_recurring_opds12_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
        limits: Opds12RunClaimLimits,
    ) -> Result<Opds12RunClaimDecision, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Claim { scope, id, limits })
            .await?
        {
            Opds12RunOutcome::Claimed(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Renews exact live ownership without shortening its deadline.
    /// # Errors
    /// Requires the current owner, live running attempt, enabled intent and current grants.
    pub async fn renew_recurring_opds12_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        lease: Opds12RunLease,
        seconds: NonZeroU16,
    ) -> Result<Opds12RunLeaseStatus, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Renew {
                scope,
                lease,
                seconds,
            })
            .await?
        {
            Opds12RunOutcome::Lease(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Requests cancellation. Active work retains its generation and capacity.
    /// # Errors
    /// Requires current scoped grants and an original complete run.
    pub async fn cancel_recurring_opds12_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
    ) -> Result<RecurringOpds12RunRecord, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Cancel { scope, id })
            .await?
        {
            Opds12RunOutcome::Record(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Records uncertainty without inferring that work stopped or is safe to repeat.
    /// # Errors
    /// Requires an exact current owner and active attempt under current scoped grants.
    pub async fn mark_recurring_opds12_run_uncertain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        lease: Opds12RunLease,
    ) -> Result<RecurringOpds12RunRecord, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Uncertain { scope, lease })
            .await?
        {
            Opds12RunOutcome::Record(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads active lease metadata without opening private source material.
    /// # Errors
    /// Requires current scoped grants and native companion consistency.
    pub async fn inspect_recurring_opds12_run_lease(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
    ) -> Result<Option<Opds12RunLeaseStatus>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Lease { scope, id })
            .await?
        {
            Opds12RunOutcome::Lease(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
