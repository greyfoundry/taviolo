//! Held native ownership transitions using the existing pure job policy.
use super::*;
use taviolo_core::jobs::{Job, JobSnapshot};

pub(in crate::persistence) async fn incarnation(
    c: &mut SqliteConnection,
) -> Result<NonZeroU128, AcquisitionError> {
    let value:Option<Vec<u8>> = sqlx::query_scalar("SELECT CASE WHEN length(execution_incarnation)=16 THEN execution_incarnation END FROM acquisition_state WHERE id=1").fetch_one(c).await?;
    identity(value)
}
fn identity(value: Option<Vec<u8>>) -> Result<NonZeroU128, AcquisitionError> {
    let bytes: [u8; 16] = value
        .ok_or(AcquisitionError::Integrity)?
        .try_into()
        .map_err(|_| AcquisitionError::Integrity)?;
    NonZeroU128::new(u128::from_be_bytes(bytes)).ok_or(AcquisitionError::Integrity)
}
pub(in crate::persistence) fn job(
    record: &RecurringOpds12RunRecord,
    incarnation: NonZeroU128,
) -> Result<Job, AcquisitionError> {
    Job::from_snapshot(JobSnapshot {
        id: NonZeroU128::new(u128::from(record.id.get())).ok_or(AcquisitionError::Integrity)?,
        incarnation,
        attempts: record.attempts,
        max_attempts: record.max_attempts,
        state: record.state,
    })
    .map_err(|_| AcquisitionError::Integrity)
}
pub(in crate::persistence) fn state(
    phase: i64,
    cancel: bool,
    not_before: i64,
) -> Result<JobState, AcquisitionError> {
    match (phase, cancel) {
        (0, false) => Ok(JobState::Ready { not_before }),
        (1, false) => Ok(JobState::Running),
        (2, true) => Ok(JobState::Cancelling),
        (3, _) => Ok(JobState::Reconciling {
            cancel_requested: cancel,
        }),
        (4, false) => Ok(JobState::Completed),
        (5, true) => Ok(JobState::Cancelled),
        (6, false) => Ok(JobState::Failed),
        _ => Err(AcquisitionError::Integrity),
    }
}
pub(in crate::persistence) async fn enabled(
    c: &mut SqliteConnection,
    scope: Scope,
    record: &RecurringOpds12RunRecord,
) -> Result<(), AcquisitionError> {
    if !planning::current(c, scope, record.policy.interest.interest.id)
        .await?
        .enabled
    {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    Ok(())
}
pub(in crate::persistence) fn fits(a: Opds12Limits, b: Opds12Limits) -> bool {
    let a = a.bounds();
    let b = b.bounds();
    a.bytes <= b.bytes
        && a.entries <= b.entries
        && a.depth <= b.depth
        && a.text <= b.text
        && a.links <= b.links
        && a.events <= b.events
        && a.attributes <= b.attributes
        && a.namespaces <= b.namespaces
}
async fn status(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds12RunId,
) -> Result<Option<(Opds12RunLeaseStatus, i64)>, AcquisitionError> {
    let record = planning::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Opds12RunNotFound)?;
    let active = job(&record, incarnation(c).await?)?.active_attempt();
    type Row = (i64, Option<Vec<u8>>, Option<Vec<u8>>, i64, i64);
    let row:Option<Row>=sqlx::query_as("SELECT generation,CASE WHEN length(owner)=16 THEN owner END,CASE WHEN length(incarnation)=16 THEN incarnation END,observed_at,lease_until FROM recurring_opds12_attempts WHERE active_run_id=?")
        .bind(id.0).fetch_optional(&mut *c).await?;
    match (active, row) {
        (None, None) => Ok(None),
        (Some(attempt), Some((generation, owner, incarnation, observed, until)))
            if generation == i64::from(attempt.generation.get())
                && observed >= 0
                && until > observed =>
        {
            if identity(incarnation)? != attempt.incarnation {
                return Err(AcquisitionError::Integrity);
            }
            Ok(Some((
                Opds12RunLeaseStatus {
                    record,
                    lease: Opds12RunLease {
                        attempt: Opds12RunAttempt {
                            run: id,
                            incarnation: attempt.incarnation,
                            generation: attempt.generation,
                        },
                        owner: identity(owner)?,
                    },
                    lease_until: until,
                },
                observed,
            )))
        }
        _ => Err(AcquisitionError::Integrity),
    }
}
pub(in crate::persistence) async fn exact(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: Opds12RunLease,
) -> Result<(Opds12RunLeaseStatus, i64), AcquisitionError> {
    if runtime.run()? != lease.owner {
        return Err(AcquisitionError::StaleAttempt);
    }
    let (status, observed) = status(c, runtime, scope, lease.attempt.run)
        .await?
        .ok_or(AcquisitionError::StaleAttempt)?;
    if status.lease != lease {
        return Err(AcquisitionError::StaleAttempt);
    }
    Ok((status, observed))
}
async fn persist(
    c: &mut SqliteConnection,
    record: &RecurringOpds12RunRecord,
    state: JobState,
) -> Result<(), AcquisitionError> {
    let (phase, cancel) = match state {
        JobState::Cancelled => (5, true),
        JobState::Cancelling => (2, true),
        JobState::Reconciling { cancel_requested } => (3, cancel_requested),
        _ => return Err(AcquisitionError::Integrity),
    };
    let changed = sqlx::query(
        "UPDATE recurring_opds12_runs SET phase=?,cancel_requested=? WHERE id=? AND attempts=?",
    )
    .bind(phase)
    .bind(cancel)
    .bind(record.id.0)
    .bind(record.attempts)
    .execute(c)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(())
}
pub(in crate::persistence) async fn commit_claim(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    mut record: RecurringOpds12RunRecord,
    now: i64,
    until: i64,
) -> Result<Opds12RunLeaseStatus, AcquisitionError> {
    let id = record.id;
    let mut policy = job(&record, incarnation(c).await?)?;
    let attempt = policy.claim(now).map_err(|_| AcquisitionError::Integrity)?;
    let owner = runtime.run()?;
    let changed=sqlx::query("UPDATE recurring_opds12_runs SET phase=1,attempts=?,active_generation=? WHERE id=? AND phase=0 AND attempts=?")
                .bind(attempt.generation.get()).bind(attempt.generation.get()).bind(id.0).bind(record.attempts).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let inserted=sqlx::query("INSERT INTO recurring_opds12_attempts(run_id,generation,owner,incarnation,claimed_at,observed_at,lease_until) VALUES(?,?,?,?,?,?,?)")
                .bind(id.0).bind(attempt.generation.get()).bind(owner.get().to_be_bytes().as_slice()).bind(attempt.incarnation.get().to_be_bytes().as_slice()).bind(now).bind(now).bind(until).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    record.attempts = policy.snapshot().attempts;
    record.state = policy.snapshot().state;
    let lease = Opds12RunLease {
        attempt: Opds12RunAttempt {
            run: id,
            incarnation: attempt.incarnation,
            generation: attempt.generation,
        },
        owner,
    };
    let stored = status(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Integrity)?
        .0;
    if stored.record != record || stored.lease != lease || stored.lease_until != until {
        return Err(AcquisitionError::Integrity);
    }
    Ok(stored)
}

pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds12RunOperation,
) -> Result<Opds12RunOutcome, AcquisitionError> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    apply_at(c, runtime, op, now).await
}
async fn apply_at(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds12RunOperation,
    now: i64,
) -> Result<Opds12RunOutcome, AcquisitionError> {
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    match op {
        Opds12RunOperation::Recover { scope, limit } => {
            let owner = runtime.run()?;
            let ids:Vec<i64>=sqlx::query_scalar("SELECT r.id FROM recurring_opds12_runs r JOIN recurring_opds12_attempts a ON a.active_run_id=r.id JOIN discovery_cycles d ON d.id=r.cycle_id WHERE d.principal_id=? AND d.library_id=? AND r.phase IN (1,2) AND (a.owner<>? OR a.lease_until<=? OR a.observed_at>?) ORDER BY r.id LIMIT ?")
                .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(owner.get().to_be_bytes().as_slice()).bind(now).bind(now).bind(limit.get()).fetch_all(&mut *c).await?;
            let mut records = Vec::with_capacity(ids.len());
            for id in ids {
                let (value, _) = status(c, runtime, scope, RecurringOpds12RunId(id))
                    .await?
                    .ok_or(AcquisitionError::Integrity)?;
                let mut record = value.record;
                let mut policy = job(&record, value.lease.attempt.incarnation)?;
                policy
                    .require_reconciliation(
                        policy.active_attempt().ok_or(AcquisitionError::Integrity)?,
                    )
                    .map_err(|_| AcquisitionError::Integrity)?;
                persist(c, &record, policy.snapshot().state).await?;
                record.state = policy.snapshot().state;
                records.push(record);
            }
            Ok(Opds12RunOutcome::Recovered(records))
        }
        Opds12RunOperation::Claim { scope, id, limits } => {
            let record = planning::read(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::Opds12RunNotFound)?;
            if record.mode != Opds12RunMode::Observe {
                return Err(AcquisitionError::Opds12RunInterface);
            }
            let deferred = match record.state {
                JobState::Ready { not_before } if now < not_before => {
                    Some(Opds12RunDeferReason::NotDue)
                }
                JobState::Ready { .. } => None,
                JobState::Running | JobState::Cancelling | JobState::Reconciling { .. } => {
                    Some(Opds12RunDeferReason::AlreadyHeld)
                }
                _ => Some(Opds12RunDeferReason::Terminal),
            };
            if let Some(reason) = deferred {
                return Ok(Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Deferred(
                    reason,
                )));
            }
            enabled(c, scope, &record).await?;
            if let Some(delay) = super::super::super::source_restrictions::gate(
                c,
                scope,
                record.configuration.reference.source,
                now,
            )
            .await?
            {
                return Ok(Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Deferred(
                    Opds12RunDeferReason::SourceCooldown {
                        not_before: delay.not_before(),
                    },
                )));
            }
            if !fits(record.configuration.limits, limits.opds) {
                return Err(AcquisitionError::InvalidLimits);
            }
            let count = super::super::super::source_capacity::active(c).await?;
            if count >= i64::from(limits.max_active.get()) {
                return Ok(Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Deferred(
                    Opds12RunDeferReason::Capacity,
                )));
            }
            let until = now
                .checked_add(i64::from(limits.lease_seconds.get()))
                .ok_or(AcquisitionError::Clock)?;
            use super::super::super::sources::opds12_configuration::{
                self as configuration, Opds12Operation, Opds12Outcome,
            };
            let configuration = match configuration::apply(
                c,
                runtime,
                Opds12Operation::Resolve {
                    scope,
                    reference: record.configuration.reference,
                },
            )
            .await?
            {
                Opds12Outcome::Resolved(Some(v)) => v,
                _ => return Err(AcquisitionError::Integrity),
            };
            let host =
                crate::persistence::acquisitions::SourceHost::from_source(&configuration.document)?;
            if let Some(delay) = crate::persistence::acquisitions::cooldowns::host_eligibility(
                c,
                runtime,
                scope.principal,
                scope.library,
                &host,
                now,
            )
            .await?
            {
                return Ok(Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Deferred(
                    Opds12RunDeferReason::HostCooldown {
                        not_before: delay.not_before(),
                    },
                )));
            }
            let stored = commit_claim(c, runtime, scope, record, now, until).await?;
            Ok(Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Claimed(
                Box::new(Opds12RunClaim {
                    record: stored.record,
                    lease: stored.lease,
                    lease_until: stored.lease_until,
                    configuration,
                }),
            )))
        }
        Opds12RunOperation::Lease { scope, id } => Ok(Opds12RunOutcome::Lease(
            status(c, runtime, scope, id).await?.map(|v| Box::new(v.0)),
        )),
        Opds12RunOperation::Renew {
            scope,
            lease,
            seconds,
        } => {
            let (mut value, observed) = exact(c, runtime, scope, lease).await?;
            if value.record.state != JobState::Running || now < observed || now >= value.lease_until
            {
                return Err(AcquisitionError::StaleAttempt);
            }
            enabled(c, scope, &value.record).await?;
            let until = now
                .checked_add(i64::from(seconds.get()))
                .ok_or(AcquisitionError::Clock)?
                .max(value.lease_until);
            let changed=sqlx::query("UPDATE recurring_opds12_attempts SET observed_at=?,lease_until=? WHERE run_id=? AND generation=? AND owner=? AND stopped_at IS NULL")
                .bind(now).bind(until).bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).bind(lease.owner.get().to_be_bytes().as_slice()).execute(&mut *c).await?;
            if changed.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
            value.lease_until = until;
            let stored = status(c, runtime, scope, lease.attempt.run)
                .await?
                .ok_or(AcquisitionError::Integrity)?
                .0;
            if stored != value {
                return Err(AcquisitionError::Integrity);
            }
            Ok(Opds12RunOutcome::Lease(Some(Box::new(value))))
        }
        Opds12RunOperation::Cancel { scope, id } => {
            let mut record = planning::read(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::Opds12RunNotFound)?;
            let mut policy = job(&record, incarnation(c).await?)?;
            if policy.request_cancel() {
                persist(c, &record, policy.snapshot().state).await?;
                record.state = policy.snapshot().state;
            }
            Ok(Opds12RunOutcome::Record(Some(Box::new(record))))
        }
        Opds12RunOperation::Uncertain { scope, lease } => {
            let (value, _) = exact(c, runtime, scope, lease).await?;
            let mut record = value.record;
            let mut policy = job(&record, lease.attempt.incarnation)?;
            policy
                .require_reconciliation(
                    policy
                        .active_attempt()
                        .ok_or(AcquisitionError::StaleAttempt)?,
                )
                .map_err(|_| AcquisitionError::StaleAttempt)?;
            persist(c, &record, policy.snapshot().state).await?;
            record.state = policy.snapshot().state;
            Ok(Opds12RunOutcome::Record(Some(Box::new(record))))
        }
        _ => Err(AcquisitionError::Integrity),
    }
}

#[cfg(test)]
#[path = "clock_tests.rs"]
mod clock_tests;
