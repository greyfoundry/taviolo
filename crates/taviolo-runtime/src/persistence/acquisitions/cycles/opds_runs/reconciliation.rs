//! Explicit retirement of known undispatched or recovered prior-owner OPDS2 work.
use super::*;
use taviolo_core::jobs::{Job, JobSnapshot, StoppedOutcome};
impl StoreClient {
    /// Retires an exact undispatched claim or a prior owner already marked for reconciliation.
    /// Exact retries retain their original disposition and cannot retire a later generation.
    /// # Errors
    /// Requires current scoped grants and original lease identity. Expiry alone is not stopped evidence.
    pub async fn reconcile_recurring_opds2_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        lease: Opds2RunLease,
        disposition: Opds2RunFailureDisposition,
    ) -> Result<Opds2RunStoppedRecord, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        policy(disposition).map_err(RequestError::Operation)?;
        match self
            .opds2_run(Opds2RunOperation::Reconcile {
                scope,
                lease,
                disposition,
            })
            .await?
        {
            Opds2RunOutcome::Stopped(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: Opds2RunLease,
    disposition: Opds2RunFailureDisposition,
) -> Result<Opds2RunStoppedRecord, AcquisitionError> {
    apply_mode(c, runtime, scope, lease, disposition, Opds2RunMode::Observe).await
}
pub(super) async fn apply_mode(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: Opds2RunLease,
    disposition: Opds2RunFailureDisposition,
    expected: Opds2RunMode,
) -> Result<Opds2RunStoppedRecord, AcquisitionError> {
    let id = lease.attempt.run;
    let mode:Option<i64>=sqlx::query_scalar("SELECT r.mode FROM recurring_opds2_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.id=? AND d.principal_id=? AND d.library_id=?").bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    if Opds2RunMode::load(mode.ok_or(AcquisitionError::StaleAttempt)?)? != expected {
        return Err(AcquisitionError::Opds2RunInterface);
    }
    let (failure, retry) = policy(disposition)?;
    type Original = (
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        Option<i64>,
        Option<Vec<u8>>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        i64,
    );
    let original:Option<Original>=sqlx::query_as("SELECT CASE WHEN length(a.owner)=16 THEN a.owner END,CASE WHEN length(a.incarnation)=16 THEN a.incarnation END,a.stopped_at,CASE WHEN length(a.recovery_owner)=16 THEN a.recovery_owner END,a.recovery_failure,a.recovery_retry_at,a.result_phase,a.retry_at,r.max_attempts FROM recurring_opds2_attempts a JOIN recurring_opds2_runs r ON r.id=a.run_id JOIN discovery_cycles d ON d.id=r.cycle_id WHERE a.run_id=? AND a.generation=? AND d.principal_id=? AND d.library_id=?")
        .bind(id.0).bind(lease.attempt.generation.get()).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let (owner, incarnation, stopped, recovery, recorded_failure, recorded_retry, result, due, max) =
        original.ok_or(AcquisitionError::StaleAttempt)?;
    if owner.as_deref() != Some(lease.owner.get().to_be_bytes().as_slice())
        || incarnation.as_deref() != Some(lease.attempt.incarnation.get().to_be_bytes().as_slice())
        || leases::incarnation(c).await? != lease.attempt.incarnation
    {
        return Err(AcquisitionError::StaleAttempt);
    }
    if stopped.is_some() {
        if recovery.is_none() {
            return Err(AcquisitionError::StaleAttempt);
        }
        if recorded_failure != Some(failure) || recorded_retry != retry {
            return Err(AcquisitionError::Opds2RunConflict);
        }
        let result = result.ok_or(AcquisitionError::Integrity)?;
        if !matches!(result, 0 | 5 | 6) {
            return Err(AcquisitionError::Integrity);
        }
        let max_attempts = u32::try_from(max)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or(AcquisitionError::Integrity)?;
        let state = leases::state(result, result == 5, due.ok_or(AcquisitionError::Integrity)?)?;
        Job::from_snapshot(JobSnapshot {
            id: NonZeroU128::new(u128::from(id.get())).ok_or(AcquisitionError::Integrity)?,
            incarnation: lease.attempt.incarnation,
            attempts: lease.attempt.generation.get(),
            max_attempts,
            state,
        })
        .map_err(|_| AcquisitionError::Integrity)?;
        return Ok(Opds2RunStoppedRecord {
            id,
            attempts: lease.attempt.generation.get(),
            max_attempts,
            state,
        });
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let current_owner = runtime.run()?;
    type Row = (
        i64,
        i64,
        i64,
        bool,
        i64,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        Option<i64>,
    );
    let row:Option<Row>=sqlx::query_as("SELECT r.attempts,r.max_attempts,r.phase,r.cancel_requested,r.not_before,CASE WHEN length(a.owner)=16 THEN a.owner END,CASE WHEN length(a.incarnation)=16 THEN a.incarnation END,a.dispatched_at FROM recurring_opds2_runs r JOIN discovery_cycles d ON d.id=r.cycle_id JOIN recurring_opds2_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts WHERE r.id=? AND d.principal_id=? AND d.library_id=? AND a.stopped_at IS NULL AND a.generation=?")
        .bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(lease.attempt.generation.get()).fetch_optional(&mut *c).await?;
    let (attempts, max, phase, cancel, prior_due, owner, incarnation, dispatched) =
        row.ok_or(AcquisitionError::StaleAttempt)?;
    let owner = owner.ok_or(AcquisitionError::Integrity)?;
    let same_owner = owner.as_slice() == current_owner.get().to_be_bytes().as_slice();
    // Expiry is never stopped evidence for a dispatched current-owner context.
    // A prior owner must first be explicitly marked uncertain by bounded recovery.
    if same_owner && dispatched.is_some() || !same_owner && phase != 3 {
        return Err(AcquisitionError::StaleAttempt);
    }
    let incarnation = incarnation.ok_or(AcquisitionError::Integrity)?;
    let expected = leases::incarnation(c).await?;
    if incarnation.as_slice() != expected.get().to_be_bytes().as_slice() {
        return Err(AcquisitionError::Integrity);
    }
    let max_attempts = u32::try_from(max)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(AcquisitionError::Integrity)?;
    let attempts = u32::try_from(attempts).map_err(|_| AcquisitionError::Integrity)?;
    let state = leases::state(phase, cancel, prior_due)?;
    let mut job = Job::from_snapshot(JobSnapshot {
        id: NonZeroU128::new(u128::from(id.get())).ok_or(AcquisitionError::Integrity)?,
        incarnation: expected,
        attempts,
        max_attempts,
        state,
    })
    .map_err(|_| AcquisitionError::Integrity)?;
    let outcome = if cancel {
        StoppedOutcome::Cancelled
    } else {
        match disposition {
            Opds2RunFailureDisposition::Fail => StoppedOutcome::Failed,
            Opds2RunFailureDisposition::RetryAt { not_before } if not_before >= 0 => {
                StoppedOutcome::RetrySafe { not_before }
            }
            _ => return Err(AcquisitionError::InvalidOpds2Run),
        }
    };
    job.record_stopped(
        job.active_attempt().ok_or(AcquisitionError::StaleAttempt)?,
        outcome,
    )
    .map_err(|_| AcquisitionError::Integrity)?;
    let (phase, cancel, due) = match job.snapshot().state {
        JobState::Ready { not_before } => (0, false, not_before),
        JobState::Cancelled => (5, true, prior_due),
        JobState::Failed => (6, false, prior_due),
        _ => return Err(AcquisitionError::Integrity),
    };
    let changed=sqlx::query("UPDATE recurring_opds2_attempts SET stopped_at=?,result_phase=?,retry_at=?,recovery_owner=?,recovery_failure=?,recovery_retry_at=? WHERE run_id=? AND generation=? AND owner=? AND stopped_at IS NULL")
        .bind(now).bind(phase).bind(due).bind(current_owner.get().to_be_bytes().as_slice()).bind(failure).bind(retry).bind(id.0).bind(attempts).bind(owner).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let changed=sqlx::query("UPDATE recurring_opds2_runs SET phase=?,cancel_requested=?,not_before=?,active_generation=NULL WHERE id=? AND attempts=?")
        .bind(phase).bind(cancel).bind(due).bind(id.0).bind(attempts).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let recorded:(i64,bool,i64,Option<i64>,i64,Option<Vec<u8>>)=sqlx::query_as("SELECT r.phase,r.cancel_requested,r.not_before,r.active_generation,a.result_phase,a.recovery_owner FROM recurring_opds2_runs r JOIN recurring_opds2_attempts a ON a.run_id=r.id AND a.generation=r.attempts WHERE r.id=?").bind(id.0).fetch_one(c).await?;
    if recorded
        != (
            phase,
            cancel,
            due,
            None,
            phase,
            Some(current_owner.get().to_be_bytes().to_vec()),
        )
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Opds2RunStoppedRecord {
        id,
        attempts,
        max_attempts,
        state: job.snapshot().state,
    })
}

fn policy(disposition: Opds2RunFailureDisposition) -> Result<(i64, Option<i64>), AcquisitionError> {
    match disposition {
        Opds2RunFailureDisposition::Fail => Ok((0, None)),
        Opds2RunFailureDisposition::RetryAt { not_before } if not_before >= 0 => {
            Ok((1, Some(not_before)))
        }
        _ => Err(AcquisitionError::InvalidOpds2Run),
    }
}
