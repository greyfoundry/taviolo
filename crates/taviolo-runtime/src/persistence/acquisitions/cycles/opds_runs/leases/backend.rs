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
    record: &RecurringOpds2RunRecord,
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
    record: &RecurringOpds2RunRecord,
) -> Result<(), AcquisitionError> {
    if !planning::current(c, scope, record.policy.interest.interest.id)
        .await?
        .enabled
    {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    Ok(())
}
pub(in crate::persistence) fn fits(a: OpdsLimits, b: OpdsLimits) -> bool {
    a.max_bytes() <= b.max_bytes()
        && a.max_publications() <= b.max_publications()
        && a.max_depth() <= b.max_depth()
        && a.max_text_bytes() <= b.max_text_bytes()
        && a.max_links() <= b.max_links()
        && a.max_nodes() <= b.max_nodes()
}
async fn status(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds2RunId,
) -> Result<Option<(Opds2RunLeaseStatus, i64)>, AcquisitionError> {
    let record = planning::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Opds2RunNotFound)?;
    let active = job(&record, incarnation(c).await?)?.active_attempt();
    type Row = (i64, Option<Vec<u8>>, Option<Vec<u8>>, i64, i64);
    let row:Option<Row>=sqlx::query_as("SELECT generation,CASE WHEN length(owner)=16 THEN owner END,CASE WHEN length(incarnation)=16 THEN incarnation END,observed_at,lease_until FROM recurring_opds2_attempts WHERE active_run_id=?")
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
                Opds2RunLeaseStatus {
                    record,
                    lease: Opds2RunLease {
                        attempt: Opds2RunAttempt {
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
    lease: Opds2RunLease,
) -> Result<(Opds2RunLeaseStatus, i64), AcquisitionError> {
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
    record: &RecurringOpds2RunRecord,
    state: JobState,
) -> Result<(), AcquisitionError> {
    let (phase, cancel) = match state {
        JobState::Cancelled => (5, true),
        JobState::Cancelling => (2, true),
        JobState::Reconciling { cancel_requested } => (3, cancel_requested),
        _ => return Err(AcquisitionError::Integrity),
    };
    let changed = sqlx::query(
        "UPDATE recurring_opds2_runs SET phase=?,cancel_requested=? WHERE id=? AND attempts=?",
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
    mut record: RecurringOpds2RunRecord,
    now: i64,
    until: i64,
) -> Result<Opds2RunLeaseStatus, AcquisitionError> {
    let id = record.id;
    let mut policy = job(&record, incarnation(c).await?)?;
    let attempt = policy.claim(now).map_err(|_| AcquisitionError::Integrity)?;
    let owner = runtime.run()?;
    let changed=sqlx::query("UPDATE recurring_opds2_runs SET phase=1,attempts=?,active_generation=? WHERE id=? AND phase=0 AND attempts=?")
                .bind(attempt.generation.get()).bind(attempt.generation.get()).bind(id.0).bind(record.attempts).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let inserted=sqlx::query("INSERT INTO recurring_opds2_attempts(run_id,generation,owner,incarnation,claimed_at,observed_at,lease_until) VALUES(?,?,?,?,?,?,?)")
                .bind(id.0).bind(attempt.generation.get()).bind(owner.get().to_be_bytes().as_slice()).bind(attempt.incarnation.get().to_be_bytes().as_slice()).bind(now).bind(now).bind(until).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    record.attempts = policy.snapshot().attempts;
    record.state = policy.snapshot().state;
    let lease = Opds2RunLease {
        attempt: Opds2RunAttempt {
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
    op: Opds2RunOperation,
) -> Result<Opds2RunOutcome, AcquisitionError> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    apply_at(c, runtime, op, now).await
}
async fn apply_at(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds2RunOperation,
    now: i64,
) -> Result<Opds2RunOutcome, AcquisitionError> {
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    match op {
        Opds2RunOperation::Recover { scope, limit } => {
            let owner = runtime.run()?;
            let ids:Vec<i64>=sqlx::query_scalar("SELECT r.id FROM recurring_opds2_runs r JOIN recurring_opds2_attempts a ON a.active_run_id=r.id JOIN discovery_cycles d ON d.id=r.cycle_id WHERE d.principal_id=? AND d.library_id=? AND r.phase IN (1,2) AND (a.owner<>? OR a.lease_until<=? OR a.observed_at>?) ORDER BY r.id LIMIT ?")
                .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(owner.get().to_be_bytes().as_slice()).bind(now).bind(now).bind(limit.get()).fetch_all(&mut *c).await?;
            let mut records = Vec::with_capacity(ids.len());
            for id in ids {
                let (value, _) = status(c, runtime, scope, RecurringOpds2RunId(id))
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
            Ok(Opds2RunOutcome::Recovered(records))
        }
        Opds2RunOperation::Claim { scope, id, limits } => {
            let record = planning::read(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::Opds2RunNotFound)?;
            if record.mode != Opds2RunMode::Observe {
                return Err(AcquisitionError::Opds2RunInterface);
            }
            let deferred = match record.state {
                JobState::Ready { not_before } if now < not_before => {
                    Some(Opds2RunDeferReason::NotDue)
                }
                JobState::Ready { .. } => None,
                JobState::Running | JobState::Cancelling | JobState::Reconciling { .. } => {
                    Some(Opds2RunDeferReason::AlreadyHeld)
                }
                _ => Some(Opds2RunDeferReason::Terminal),
            };
            if let Some(reason) = deferred {
                return Ok(Opds2RunOutcome::Claimed(Opds2RunClaimDecision::Deferred(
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
                return Ok(Opds2RunOutcome::Claimed(Opds2RunClaimDecision::Deferred(
                    Opds2RunDeferReason::SourceCooldown {
                        not_before: delay.not_before(),
                    },
                )));
            }
            if !fits(record.configuration.limits, limits.opds) {
                return Err(AcquisitionError::InvalidLimits);
            }
            let count = super::super::super::source_capacity::active(c).await?;
            if count >= i64::from(limits.max_active.get()) {
                return Ok(Opds2RunOutcome::Claimed(Opds2RunClaimDecision::Deferred(
                    Opds2RunDeferReason::Capacity,
                )));
            }
            let until = now
                .checked_add(i64::from(limits.lease_seconds.get()))
                .ok_or(AcquisitionError::Clock)?;
            use super::super::super::sources::opds_configuration::{
                self as configuration, Opds2Operation, Opds2Outcome,
            };
            let configuration = match configuration::apply(
                c,
                runtime,
                Opds2Operation::Resolve {
                    scope,
                    reference: record.configuration.reference,
                },
            )
            .await?
            {
                Opds2Outcome::Resolved(Some(v)) => v,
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
                return Ok(Opds2RunOutcome::Claimed(Opds2RunClaimDecision::Deferred(
                    Opds2RunDeferReason::HostCooldown {
                        not_before: delay.not_before(),
                    },
                )));
            }
            let stored = commit_claim(c, runtime, scope, record, now, until).await?;
            Ok(Opds2RunOutcome::Claimed(Opds2RunClaimDecision::Claimed(
                Box::new(Opds2RunClaim {
                    record: stored.record,
                    lease: stored.lease,
                    lease_until: stored.lease_until,
                    configuration,
                }),
            )))
        }
        Opds2RunOperation::Lease { scope, id } => Ok(Opds2RunOutcome::Lease(
            status(c, runtime, scope, id).await?.map(|v| Box::new(v.0)),
        )),
        Opds2RunOperation::Renew {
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
            let changed=sqlx::query("UPDATE recurring_opds2_attempts SET observed_at=?,lease_until=? WHERE run_id=? AND generation=? AND owner=? AND stopped_at IS NULL")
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
            Ok(Opds2RunOutcome::Lease(Some(Box::new(value))))
        }
        Opds2RunOperation::Cancel { scope, id } => {
            let mut record = planning::read(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::Opds2RunNotFound)?;
            let mut policy = job(&record, incarnation(c).await?)?;
            if policy.request_cancel() {
                persist(c, &record, policy.snapshot().state).await?;
                record.state = policy.snapshot().state;
            }
            Ok(Opds2RunOutcome::Record(Some(Box::new(record))))
        }
        Opds2RunOperation::Uncertain { scope, lease } => {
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
            Ok(Opds2RunOutcome::Record(Some(Box::new(record))))
        }
        _ => Err(AcquisitionError::Integrity),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{StateAuthority, store::StoreOwner};
    use sqlx::{ConnectOptions, Connection};

    #[test]
    fn exact_expiry_and_clock_rollback_refuse_renewal_and_current_dispatched_work_keeps_capacity_through_recovery()
     {
        let (root, s, input) = super::super::super::fixtures::opds_run_31_fixture();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
            let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();
            let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();let mut runtime=SourceRuntime::new(guard.root());let scope=Scope::new(s.principal,s.library,true).unwrap();
            let run=planning::plan(&mut tx,&mut runtime,scope,input).await.unwrap().unwrap().record;
            let limits=Opds2RunClaimLimits{max_active:NonZeroU16::MIN,lease_seconds:NonZeroU16::new(60).unwrap(),opds:run.configuration.limits};let now=time::OffsetDateTime::now_utc().unix_timestamp();
            let Opds2RunOutcome::Claimed(Opds2RunClaimDecision::Claimed(claim))=apply_at(&mut tx,&mut runtime,Opds2RunOperation::Claim{scope,id:run.id,limits},now).await.unwrap() else {panic!("original held claim missing")};
            let lease=claim.lease;let until=claim.lease_until;
            super::super::super::execution::apply(&mut tx,&mut runtime,Opds2RunOperation::Begin{scope,input:crate::sources::http::opds2::Opds2RunExecutionInput{principal:s.principal,library:s.library,lease,limits,on_failure:Opds2RunFailureDisposition::Fail}}).await.unwrap();
            assert!(apply_at(&mut tx,&mut runtime,Opds2RunOperation::Renew{scope,lease,seconds:NonZeroU16::MIN},now-1).await.is_err());
            assert!(matches!(apply_at(&mut tx,&mut runtime,Opds2RunOperation::Renew{scope,lease,seconds:NonZeroU16::MIN},until-1).await.unwrap(),Opds2RunOutcome::Lease(Some(v)) if v.lease_until==until));
            assert!(apply_at(&mut tx,&mut runtime,Opds2RunOperation::Renew{scope,lease,seconds:NonZeroU16::MIN},until).await.is_err());
            assert!(status(&mut tx,&mut runtime,scope,run.id).await.unwrap().is_some());
            assert!(matches!(apply_at(&mut tx,&mut runtime,Opds2RunOperation::Recover{scope,limit:std::num::NonZeroU8::MIN},until).await.unwrap(),Opds2RunOutcome::Recovered(v) if v.len()==1 && v[0].state==JobState::Reconciling{cancel_requested:false}));
            assert!(super::super::super::reconciliation::apply(&mut tx,&mut runtime,scope,lease,Opds2RunFailureDisposition::Fail).await.is_err());
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM recurring_opds2_attempts WHERE active_run_id IS NOT NULL AND dispatched_at IS NOT NULL AND stopped_at IS NULL").fetch_one(&mut *tx).await.unwrap(),1);
            tx.rollback().await.unwrap();c.close().await.unwrap();
        });
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(owner.shutdown())
            .unwrap();
    }
}
