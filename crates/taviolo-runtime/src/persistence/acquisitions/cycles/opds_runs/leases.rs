//! Native claims compose the existing pure job policy without starting an effect.
use super::*;
use crate::adapters::sources::opds::OpdsLimits;
use std::num::NonZeroU16;
mod backend;
pub(super) use backend::{apply, commit_claim, enabled, exact, fits, incarnation, job, state};

/// Fresh operator ceilings, separate from the immutable declared input.
#[derive(Clone, Copy, Debug)]
pub struct Opds2RunClaimLimits {
    pub max_active: NonZeroU16,
    pub lease_seconds: NonZeroU16,
    pub opds: OpdsLimits,
}
/// Typed source-run fence; an acquisition handle cannot be substituted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2RunAttempt {
    pub run: RecurringOpds2RunId,
    pub incarnation: NonZeroU128,
    pub generation: NonZeroU32,
}
/// Exact store-owner and attempt position, never a remote credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2RunLease {
    pub(super) attempt: Opds2RunAttempt,
    pub(super) owner: NonZeroU128,
}
impl Opds2RunLease {
    #[must_use]
    pub fn attempt(self) -> Opds2RunAttempt {
        self.attempt
    }
}
/// A committed claim exposes only its original private configured input.
#[derive(Debug)]
pub struct Opds2RunClaim {
    pub record: RecurringOpds2RunRecord,
    pub lease: Opds2RunLease,
    pub lease_until: i64,
    pub configuration: ResolvedOpds2SourceConfiguration,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds2RunDeferReason {
    AlreadyHeld,
    NotDue,
    Capacity,
    Terminal,
    SourceCooldown { not_before: Option<i64> },
    HostCooldown { not_before: Option<i64> },
}
#[derive(Debug)]
pub enum Opds2RunClaimDecision {
    Claimed(Box<Opds2RunClaim>),
    Deferred(Opds2RunDeferReason),
}
/// Active ownership metadata is not stopped or completed evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds2RunLeaseStatus {
    pub record: RecurringOpds2RunRecord,
    pub lease: Opds2RunLease,
    pub lease_until: i64,
}
impl StoreClient {
    /// Marks a bounded scoped batch of prior-owner or expired attempts uncertain.
    /// This retains every original attempt, budget and capacity reservation.
    /// # Errors
    /// Requires current scoped grants and complete native ownership companions.
    pub async fn recover_recurring_opds2_runs(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        limit: std::num::NonZeroU8,
    ) -> Result<Vec<RecurringOpds2RunRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Recover { scope, limit })
            .await?
        {
            Opds2RunOutcome::Recovered(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Claims one exact due run, with fresh enablement, grants and hard ceilings.
    /// # Errors
    /// Refuses inconsistent metadata or an unavailable original private input before consuming an attempt.
    pub async fn claim_recurring_opds2_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
        limits: Opds2RunClaimLimits,
    ) -> Result<Opds2RunClaimDecision, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Claim { scope, id, limits })
            .await?
        {
            Opds2RunOutcome::Claimed(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Renews exact live ownership without shortening its deadline.
    /// # Errors
    /// Requires the current owner, live running attempt, enabled intent and current grants.
    pub async fn renew_recurring_opds2_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        lease: Opds2RunLease,
        seconds: NonZeroU16,
    ) -> Result<Opds2RunLeaseStatus, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Renew {
                scope,
                lease,
                seconds,
            })
            .await?
        {
            Opds2RunOutcome::Lease(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Requests cancellation. Active work retains its generation and capacity.
    /// # Errors
    /// Requires current scoped grants and an original complete run.
    pub async fn cancel_recurring_opds2_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
    ) -> Result<RecurringOpds2RunRecord, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Cancel { scope, id })
            .await?
        {
            Opds2RunOutcome::Record(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Records uncertainty without inferring that work stopped or is safe to repeat.
    /// # Errors
    /// Requires an exact current owner and active attempt under current scoped grants.
    pub async fn mark_recurring_opds2_run_uncertain(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        lease: Opds2RunLease,
    ) -> Result<RecurringOpds2RunRecord, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Uncertain { scope, lease })
            .await?
        {
            Opds2RunOutcome::Record(Some(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads active lease metadata without opening private source material.
    /// # Errors
    /// Requires current scoped grants and native companion consistency.
    pub async fn inspect_recurring_opds2_run_lease(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
    ) -> Result<Option<Opds2RunLeaseStatus>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_run(Opds2RunOperation::Lease { scope, id })
            .await?
        {
            Opds2RunOutcome::Lease(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
