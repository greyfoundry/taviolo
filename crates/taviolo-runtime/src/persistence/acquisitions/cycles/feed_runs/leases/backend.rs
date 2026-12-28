//! Held native ownership transitions using the existing pure job policy.
use super::*;
use taviolo_core::jobs::{Job, JobSnapshot};

#[cfg(test)]
mod tests;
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
    record: &RecurringFeedRunRecord,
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
    record: &RecurringFeedRunRecord,
) -> Result<(), AcquisitionError> {
    if !planning::current(c, scope, record.policy.interest.interest.id)
        .await?
        .enabled
    {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    Ok(())
}
fn fits(a: FeedLimits, b: FeedLimits) -> bool {
    a.max_bytes() <= b.max_bytes()
        && a.max_entries() <= b.max_entries()
        && a.max_depth() <= b.max_depth()
        && a.max_text_bytes() <= b.max_text_bytes()
        && a.max_representations() <= b.max_representations()
}
async fn status(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringFeedRunId,
) -> Result<Option<(FeedRunLeaseStatus, i64)>, AcquisitionError> {
    let record = planning::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::FeedRunNotFound)?;
    let active = job(&record, incarnation(c).await?)?.active_attempt();
    type Row = (i64, Option<Vec<u8>>, Option<Vec<u8>>, i64, i64);
    let row:Option<Row>=sqlx::query_as("SELECT generation,CASE WHEN length(owner)=16 THEN owner END,CASE WHEN length(incarnation)=16 THEN incarnation END,observed_at,lease_until FROM recurring_feed_attempts WHERE active_run_id=?")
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
                FeedRunLeaseStatus {
                    record,
                    lease: FeedRunLease {
                        attempt: FeedRunAttempt {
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
    lease: FeedRunLease,
) -> Result<(FeedRunLeaseStatus, i64), AcquisitionError> {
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
    record: &RecurringFeedRunRecord,
    state: JobState,
) -> Result<(), AcquisitionError> {
    let (phase, cancel) = match state {
        JobState::Cancelled => (5, true),
        JobState::Cancelling => (2, true),
        JobState::Reconciling { cancel_requested } => (3, cancel_requested),
        _ => return Err(AcquisitionError::Integrity),
    };
    let changed = sqlx::query(
        "UPDATE recurring_feed_runs SET phase=?,cancel_requested=? WHERE id=? AND attempts=?",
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
    mut record: RecurringFeedRunRecord,
    now: i64,
    until: i64,
) -> Result<FeedRunLeaseStatus, AcquisitionError> {
    let id = record.id;
    let mut policy = job(&record, incarnation(c).await?)?;
    let attempt = policy.claim(now).map_err(|_| AcquisitionError::Integrity)?;
    let owner = runtime.run()?;
    let changed=sqlx::query("UPDATE recurring_feed_runs SET phase=1,attempts=?,active_generation=? WHERE id=? AND phase=0 AND attempts=?")
                .bind(attempt.generation.get()).bind(attempt.generation.get()).bind(id.0).bind(record.attempts).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let inserted=sqlx::query("INSERT INTO recurring_feed_attempts(run_id,generation,owner,incarnation,claimed_at,observed_at,lease_until) VALUES(?,?,?,?,?,?,?)")
                .bind(id.0).bind(attempt.generation.get()).bind(owner.get().to_be_bytes().as_slice()).bind(attempt.incarnation.get().to_be_bytes().as_slice()).bind(now).bind(now).bind(until).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    record.attempts = policy.snapshot().attempts;
    record.state = policy.snapshot().state;
    let lease = FeedRunLease {
        attempt: FeedRunAttempt {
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
    op: FeedRunOperation,
) -> Result<FeedRunOutcome, AcquisitionError> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    apply_at(c, runtime, op, now).await
}
async fn apply_at(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: FeedRunOperation,
    now: i64,
) -> Result<FeedRunOutcome, AcquisitionError> {
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    match op {
        operation @ (FeedRunOperation::Begin { .. } | FeedRunOperation::Current { .. }) => {
            let (scope, lease, limits, disposition) = match operation {
                FeedRunOperation::Begin {
                    scope,
                    lease,
                    limits,
                    on_failure,
                } => (scope, lease, limits, Some(on_failure)),
                FeedRunOperation::Current {
                    scope,
                    lease,
                    limits,
                } => (scope, lease, limits, None),
                _ => return Err(AcquisitionError::Integrity),
            };
            let begin = disposition.is_some();
            let (status, observed) = exact(c, runtime, scope, lease).await?;
            if status.record.mode != FeedRunMode::Observe {
                return Err(AcquisitionError::FeedRunModeMismatch);
            }
            if status.record.state != JobState::Running
                || now < observed
                || now >= status.lease_until
            {
                return Err(AcquisitionError::StaleAttempt);
            }
            enabled(c, scope, &status.record).await?;
            if begin
                && super::super::cooldown::gate(
                    c,
                    scope,
                    status.record.configuration.reference.source,
                    now,
                )
                .await?
                .is_some()
            {
                return Err(AcquisitionError::SourceCooling);
            }
            if !fits(status.record.configuration.limits, limits.feed) {
                return Err(AcquisitionError::InvalidLimits);
            }
            let dispatched: Option<i64> = sqlx::query_scalar(
                "SELECT dispatched_at FROM recurring_feed_attempts WHERE run_id=? AND generation=?",
            )
            .bind(lease.attempt.run.0)
            .bind(lease.attempt.generation.get())
            .fetch_one(&mut *c)
            .await?;
            if begin == dispatched.is_some() {
                return Err(AcquisitionError::StaleAttempt);
            }
            use super::super::super::sources::configuration::{self, FeedOperation, FeedOutcome};
            let configuration = match configuration::apply(
                c,
                runtime,
                FeedOperation::Resolve {
                    scope,
                    reference: status.record.configuration.reference,
                },
            )
            .await?
            {
                FeedOutcome::Resolved(Some(v)) => v,
                _ => return Err(AcquisitionError::Integrity),
            };
            if let Some(disposition) = disposition {
                let (failure, retry) = match disposition {
                    crate::sources::http::feed::FeedRunFailureDisposition::Fail => (0, None),
                    crate::sources::http::feed::FeedRunFailureDisposition::RetryAt {
                        not_before,
                    } if not_before >= 0 => (1, Some(not_before)),
                    _ => return Err(AcquisitionError::InvalidFeedRun),
                };
                let changed=sqlx::query("UPDATE recurring_feed_attempts SET dispatched_at=?,observed_at=?,dispatch_failure=?,dispatch_retry_at=? WHERE run_id=? AND generation=? AND dispatched_at IS NULL AND stopped_at IS NULL").bind(now).bind(now).bind(failure).bind(retry).bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).execute(&mut *c).await?;
                let recorded:Option<i64>=sqlx::query_scalar("SELECT dispatched_at FROM recurring_feed_attempts WHERE run_id=? AND generation=?").bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).fetch_one(&mut *c).await?;
                if changed.rows_affected() != 1 || recorded != Some(now) {
                    return Err(AcquisitionError::Integrity);
                }
            }
            let claim = FeedRunClaim {
                record: status.record,
                lease,
                lease_until: status.lease_until,
                configuration,
            };
            if begin {
                Ok(FeedRunOutcome::Dispatch(Box::new(FeedRunDispatch {
                    claim,
                })))
            } else {
                Ok(FeedRunOutcome::Claimed(FeedRunClaimDecision::Claimed(
                    Box::new(claim),
                )))
            }
        }
        FeedRunOperation::Recover { scope, limit } => {
            let owner = runtime.run()?;
            let ids:Vec<i64>=sqlx::query_scalar("SELECT r.id FROM recurring_feed_runs r JOIN recurring_feed_attempts a ON a.active_run_id=r.id JOIN discovery_cycles d ON d.id=r.cycle_id WHERE d.principal_id=? AND d.library_id=? AND r.phase IN (1,2) AND (a.owner<>? OR a.lease_until<=? OR a.observed_at>?) ORDER BY r.id LIMIT ?")
                .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(owner.get().to_be_bytes().as_slice()).bind(now).bind(now).bind(limit.get()).fetch_all(&mut *c).await?;
            let mut records = Vec::with_capacity(ids.len());
            for id in ids {
                let (value, _) = status(c, runtime, scope, RecurringFeedRunId(id))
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
            Ok(FeedRunOutcome::Recovered(records))
        }
        FeedRunOperation::Claim { scope, id, limits } => {
            let record = planning::read(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::FeedRunNotFound)?;
            if record.mode != FeedRunMode::Observe {
                return Err(AcquisitionError::FeedRunModeMismatch);
            }
            let deferred = match record.state {
                JobState::Ready { not_before } if now < not_before => {
                    Some(FeedRunDeferReason::NotDue)
                }
                JobState::Ready { .. } => None,
                JobState::Running | JobState::Cancelling | JobState::Reconciling { .. } => {
                    Some(FeedRunDeferReason::AlreadyHeld)
                }
                _ => Some(FeedRunDeferReason::Terminal),
            };
            if let Some(reason) = deferred {
                return Ok(FeedRunOutcome::Claimed(FeedRunClaimDecision::Deferred(
                    reason,
                )));
            }
            enabled(c, scope, &record).await?;
            if let Some(delay) =
                super::super::cooldown::gate(c, scope, record.configuration.reference.source, now)
                    .await?
            {
                return Ok(FeedRunOutcome::Claimed(FeedRunClaimDecision::Deferred(
                    FeedRunDeferReason::SourceCooldown {
                        not_before: delay.not_before(),
                    },
                )));
            }
            if !fits(record.configuration.limits, limits.feed) {
                return Err(AcquisitionError::InvalidLimits);
            }
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM recurring_feed_attempts WHERE active_run_id IS NOT NULL",
            )
            .fetch_one(&mut *c)
            .await?;
            if count >= i64::from(limits.max_active.get()) {
                return Ok(FeedRunOutcome::Claimed(FeedRunClaimDecision::Deferred(
                    FeedRunDeferReason::Capacity,
                )));
            }
            let until = now
                .checked_add(i64::from(limits.lease_seconds.get()))
                .ok_or(AcquisitionError::Clock)?;
            use super::super::sources::configuration::{self, FeedOperation, FeedOutcome};
            let configuration = match configuration::apply(
                c,
                runtime,
                FeedOperation::Resolve {
                    scope,
                    reference: record.configuration.reference,
                },
            )
            .await?
            {
                FeedOutcome::Resolved(Some(v)) => v,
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
                return Ok(FeedRunOutcome::Claimed(FeedRunClaimDecision::Deferred(
                    FeedRunDeferReason::HostCooldown {
                        not_before: delay.not_before(),
                    },
                )));
            }
            let stored = commit_claim(c, runtime, scope, record, now, until).await?;
            Ok(FeedRunOutcome::Claimed(FeedRunClaimDecision::Claimed(
                Box::new(FeedRunClaim {
                    record: stored.record,
                    lease: stored.lease,
                    lease_until: stored.lease_until,
                    configuration,
                }),
            )))
        }
        FeedRunOperation::Lease { scope, id } => Ok(FeedRunOutcome::Lease(
            status(c, runtime, scope, id).await?.map(|v| Box::new(v.0)),
        )),
        FeedRunOperation::Renew {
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
            let changed=sqlx::query("UPDATE recurring_feed_attempts SET observed_at=?,lease_until=? WHERE run_id=? AND generation=? AND owner=? AND stopped_at IS NULL")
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
            Ok(FeedRunOutcome::Lease(Some(Box::new(value))))
        }
        FeedRunOperation::Cancel { scope, id } => {
            let mut record = planning::read(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::FeedRunNotFound)?;
            let mut policy = job(&record, incarnation(c).await?)?;
            if policy.request_cancel() {
                persist(c, &record, policy.snapshot().state).await?;
                record.state = policy.snapshot().state;
            }
            Ok(FeedRunOutcome::Record(Some(Box::new(record))))
        }
        FeedRunOperation::Uncertain { scope, lease } => {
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
            Ok(FeedRunOutcome::Record(Some(Box::new(record))))
        }
        _ => Err(AcquisitionError::Integrity),
    }
}
