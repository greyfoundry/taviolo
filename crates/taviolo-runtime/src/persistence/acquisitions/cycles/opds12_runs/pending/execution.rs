//! Native single-dispatch admission and derived completion on the existing held connection.
use super::*;
use crate::execution::opds12_pending::StoppedPendingOpds12;
use taviolo_core::jobs::{Job, JobSnapshot, StoppedOutcome};

pub(crate) enum PendingOpds12Command {
    Begin {
        lease: PendingOpds12Lease,
        on_failure: Opds12RunFailureDisposition,
    },
    Admit {
        lease: PendingOpds12Lease,
        input: Box<RecurringOpds12HttpItem>,
        limits: RecurringAdmissionLimits,
    },
    Finish {
        lease: PendingOpds12Lease,
    },
    Renew {
        lease: PendingOpds12Lease,
        seconds: NonZeroU16,
    },
    Stopped(StoppedPendingOpds12),
    Reconcile {
        lease: PendingOpds12Lease,
        disposition: Opds12RunFailureDisposition,
    },
}
pub(crate) enum PendingOpds12Reply {
    Begun,
    Admitted(Box<RecurringOpds12ItemAdmission>),
    Finished(Option<Opds12RunStoppedRecord>),
    Renewed,
}
impl StoreClient {
    #[cfg(test)]
    pub(crate) async fn pending_opds12_for_test(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        command: PendingOpds12Command,
    ) -> Result<PendingOpds12Reply, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, true)?;
        match self
            .opds12_run(Opds12RunOperation::Pending {
                scope,
                command: Box::new(command),
            })
            .await?
        {
            Opds12RunOutcome::Pending(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) fn pending_opds12_blocking(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        command: PendingOpds12Command,
    ) -> Result<PendingOpds12Reply, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, true)?;
        match self.acquisition_blocking(AcquisitionOperation::Cycle(CycleOperation::Opds12Run(
            Opds12RunOperation::Pending {
                scope,
                command: Box::new(command),
            },
        )))? {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds12Run(Opds12RunOutcome::Pending(v))) => {
                Ok(v)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
fn now() -> Result<i64, AcquisitionError> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        Err(AcquisitionError::Clock)
    } else {
        Ok(now)
    }
}
async fn current(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: PendingOpds12Lease,
) -> Result<RecurringOpds12RunRecord, AcquisitionError> {
    let (status, observed) = leases::exact(c, runtime, scope, lease.0).await?;
    if status.record.mode != Opds12RunMode::PendingDrain {
        return Err(AcquisitionError::Opds12RunInterface);
    }
    let now = now()?;
    if status.record.state != JobState::Running || now < observed || now >= status.lease_until {
        return Err(AcquisitionError::StaleAttempt);
    }
    leases::enabled(c, scope, &status.record).await?;
    Ok(status.record)
}
pub(in crate::persistence) async fn active(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: PendingOpds12Lease,
) -> Result<RecurringOpds12RunRecord, AcquisitionError> {
    let record = current(c, runtime, scope, lease).await?;
    let dispatched: bool = sqlx::query_scalar("SELECT dispatched_at IS NOT NULL FROM recurring_opds12_attempts WHERE run_id=? AND generation=? AND stopped_at IS NULL")
        .bind(lease.0.attempt.run.0).bind(lease.0.attempt.generation.get()).fetch_optional(c).await?.ok_or(AcquisitionError::StaleAttempt)?;
    if !dispatched {
        return Err(AcquisitionError::StaleAttempt);
    }
    Ok(record)
}
pub(in crate::persistence::acquisitions::cycles::opds12_runs) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    command: PendingOpds12Command,
) -> Result<PendingOpds12Reply, AcquisitionError> {
    match command {
        PendingOpds12Command::Reconcile { lease, disposition } => {
            super::super::reconciliation::apply_mode(
                c,
                runtime,
                scope,
                lease.0,
                disposition,
                Opds12RunMode::PendingDrain,
            )
            .await
            .map(|v| PendingOpds12Reply::Finished(Some(v)))
        }
        PendingOpds12Command::Begin { lease, on_failure } => {
            let record = current(c, runtime, scope, lease).await?;
            let (failure, retry) = match on_failure {
                Opds12RunFailureDisposition::Fail => (0, None),
                Opds12RunFailureDisposition::RetryAt { not_before } if not_before >= 0 => {
                    (1, Some(not_before))
                }
                _ => return Err(AcquisitionError::InvalidOpds12Run),
            };
            super::super::super::pending::native_window(c, &record.policy).await?;
            let now = now()?;
            let inserted=sqlx::query("INSERT INTO recurring_opds12_dispatches(run_id,generation,began_at,failure,retry_at) VALUES(?,?,?,?,?)").bind(lease.0.attempt.run.0).bind(lease.0.attempt.generation.get()).bind(now).bind(failure).bind(retry).execute(&mut *c).await?;
            if inserted.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
            let changed = sqlx::query("UPDATE recurring_opds12_attempts SET dispatched_at=?,observed_at=?,dispatch_failure=?,dispatch_retry_at=? WHERE run_id=? AND generation=? AND dispatched_at IS NULL AND stopped_at IS NULL")
                .bind(now).bind(now).bind(failure).bind(retry).bind(lease.0.attempt.run.0).bind(lease.0.attempt.generation.get()).execute(&mut *c).await?;
            let actual: (Option<i64>,Option<i64>,Option<i64>) = sqlx::query_as("SELECT dispatched_at,dispatch_failure,dispatch_retry_at FROM recurring_opds12_attempts WHERE run_id=? AND generation=?")
                .bind(lease.0.attempt.run.0).bind(lease.0.attempt.generation.get()).fetch_one(c).await?;
            if changed.rows_affected() != 1 || actual != (Some(now), Some(failure), retry) {
                return Err(AcquisitionError::StaleAttempt);
            }
            Ok(PendingOpds12Reply::Begun)
        }
        PendingOpds12Command::Admit {
            lease,
            input,
            limits,
        } => {
            let record = active(c, runtime, scope, lease).await?;
            if input.cycle != record.trigger.cycle.id {
                return Err(AcquisitionError::CycleConflict);
            }
            super::super::super::pending::opds12::admit_from_pending(
                c, runtime, scope, lease, *input, limits,
            )
            .await
            .map(|v| PendingOpds12Reply::Admitted(Box::new(v)))
        }
        PendingOpds12Command::Renew { lease, seconds } => {
            active(c, runtime, scope, lease).await?;
            match leases::apply(
                c,
                runtime,
                Opds12RunOperation::Renew {
                    scope,
                    lease: lease.0,
                    seconds,
                },
            )
            .await?
            {
                Opds12RunOutcome::Lease(Some(_)) => Ok(PendingOpds12Reply::Renewed),
                _ => Err(AcquisitionError::Integrity),
            }
        }
        PendingOpds12Command::Finish { lease } => {
            let record = active(c, runtime, scope, lease).await?;
            let cycle = super::super::super::read(c, scope, record.trigger.cycle.id)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            if cycle.admitted < cycle.item_limit.get()
                && !super::super::super::pending::native_window_drained(c, &record.policy).await?
            {
                return Ok(PendingOpds12Reply::Finished(None));
            }
            let changed=sqlx::query("UPDATE discovery_cycles SET closed=1 WHERE id=? AND principal_id=? AND library_id=? AND closed=0")
                .bind(cycle.id.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).execute(&mut *c).await?;
            let actual = super::super::super::read(c, scope, cycle.id)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            if changed.rows_affected() != 1 || !actual.closed || actual.admitted != cycle.admitted {
                return Err(AcquisitionError::Integrity);
            }
            let inserted=sqlx::query("INSERT INTO recurring_opds12_pending_results(run_id,generation,cycle_id,admitted,recorded_at) VALUES(?,?,?,?,?)")
                .bind(record.id.0).bind(lease.0.attempt.generation.get()).bind(cycle.id.get() as i64).bind(cycle.admitted).bind(now()?).execute(&mut *c).await?;
            if inserted.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
            retire(c, runtime, scope, lease, Exit::Drained)
                .await
                .map(|v| PendingOpds12Reply::Finished(Some(v)))
        }
        PendingOpds12Command::Stopped(proof) => {
            retire(c, runtime, scope, proof.input().lease, Exit::Stopped)
                .await
                .map(|v| PendingOpds12Reply::Finished(Some(v)))
        }
    }
}
enum Exit {
    Drained,
    Stopped,
}
async fn retire(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: PendingOpds12Lease,
    exit: Exit,
) -> Result<Opds12RunStoppedRecord, AcquisitionError> {
    let lease = lease.0;
    if runtime.run()? != lease.owner || leases::incarnation(c).await? != lease.attempt.incarnation {
        return Err(AcquisitionError::StaleAttempt);
    }
    type Row = (i64, i64, i64, bool, i64, i64, Option<i64>);
    let row:Option<Row>=sqlx::query_as("SELECT r.attempts,r.max_attempts,r.phase,r.cancel_requested,r.not_before,a.dispatch_failure,a.dispatch_retry_at FROM recurring_opds12_runs r JOIN discovery_cycles d ON d.id=r.cycle_id JOIN recurring_opds12_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts WHERE r.id=? AND r.mode=1 AND d.principal_id=? AND d.library_id=? AND a.generation=? AND a.owner=? AND a.incarnation=? AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL")
        .bind(lease.attempt.run.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(lease.attempt.generation.get()).bind(lease.owner.get().to_be_bytes().as_slice()).bind(lease.attempt.incarnation.get().to_be_bytes().as_slice()).fetch_optional(&mut *c).await?;
    let (attempts, max, phase, cancel, due, failure, retry) =
        row.ok_or(AcquisitionError::StaleAttempt)?;
    let attempts = u32::try_from(attempts).map_err(|_| AcquisitionError::Integrity)?;
    let max_attempts = u32::try_from(max)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(AcquisitionError::Integrity)?;
    let mut job = Job::from_snapshot(JobSnapshot {
        id: NonZeroU128::new(u128::from(lease.attempt.run.get()))
            .ok_or(AcquisitionError::Integrity)?,
        incarnation: lease.attempt.incarnation,
        attempts,
        max_attempts,
        state: leases::state(phase, cancel, due)?,
    })
    .map_err(|_| AcquisitionError::Integrity)?;
    let outcome = if cancel {
        StoppedOutcome::Cancelled
    } else {
        match exit {
            Exit::Drained => StoppedOutcome::Completed,
            Exit::Stopped => match (failure, retry) {
                (0, None) => StoppedOutcome::Failed,
                (1, Some(not_before)) => StoppedOutcome::RetrySafe { not_before },
                _ => return Err(AcquisitionError::Integrity),
            },
        }
    };
    job.record_stopped(
        job.active_attempt().ok_or(AcquisitionError::StaleAttempt)?,
        outcome,
    )
    .map_err(|_| AcquisitionError::Integrity)?;
    let (phase, cancel, due) = match job.snapshot().state {
        JobState::Completed => (4, false, due),
        JobState::Cancelled => (5, true, due),
        JobState::Failed => (6, false, due),
        JobState::Ready { not_before } => (0, false, not_before),
        _ => return Err(AcquisitionError::Integrity),
    };
    let now = now()?;
    let changed=sqlx::query("UPDATE recurring_opds12_attempts SET stopped_at=?,result_phase=?,retry_at=? WHERE run_id=? AND generation=? AND owner=? AND stopped_at IS NULL AND dispatched_at IS NOT NULL")
        .bind(now).bind(phase).bind(due).bind(lease.attempt.run.0).bind(attempts).bind(lease.owner.get().to_be_bytes().as_slice()).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let changed=sqlx::query("UPDATE recurring_opds12_runs SET phase=?,cancel_requested=?,not_before=?,active_generation=NULL WHERE id=? AND attempts=?")
        .bind(phase).bind(cancel).bind(due).bind(lease.attempt.run.0).bind(attempts).execute(&mut *c).await?;
    let actual:(i64,bool,i64,Option<i64>,i64,i64)=sqlx::query_as("SELECT r.phase,r.cancel_requested,r.not_before,r.active_generation,a.result_phase,a.stopped_at FROM recurring_opds12_runs r JOIN recurring_opds12_attempts a ON a.run_id=r.id AND a.generation=r.attempts WHERE r.id=?")
        .bind(lease.attempt.run.0).fetch_one(c).await?;
    if changed.rows_affected() != 1 || actual != (phase, cancel, due, None, phase, now) {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Opds12RunStoppedRecord {
        id: lease.attempt.run,
        attempts,
        max_attempts,
        state: job.snapshot().state,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod admission_tests;
