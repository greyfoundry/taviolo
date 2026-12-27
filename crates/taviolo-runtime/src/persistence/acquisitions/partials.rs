//! Native-only stopped outcomes and conservative retained temporary-byte charges.

use super::{ContentOutcome, RootRecord, acquisition, check_root, clock, grant, stage};
use crate::content::{ContentError, NativeStoppedProof, PartialDisposition, PartialReconciliation};
use crate::persistence::acquisitions::{
    AcquisitionId, SourceRuntime,
    attempts::{AcquisitionLease, load_attempt},
    load_record,
};
use sqlx::SqliteConnection;
use std::num::NonZeroU8;
use taviolo_core::{
    jobs::{Job, JobState, StoppedOutcome},
    security::{Action, LibraryId, PrincipalId},
};

fn requested(disposition: PartialDisposition) -> Result<(i64, i64), ContentError> {
    match disposition {
        PartialDisposition::Fail => Ok((0, 0)),
        PartialDisposition::RetryAt { not_before } if not_before >= 0 => Ok((1, not_before)),
        _ => Err(ContentError::InvalidLimits),
    }
}

async fn replay(
    connection: &mut SqliteConnection,
    proof: &NativeStoppedProof,
) -> Result<Option<PartialReconciliation>, ContentError> {
    type Raw = (
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
    );
    let lease = proof.lease();
    let attempt = lease.attempt();
    let row:Option<Raw>=sqlx::query_as("SELECT CASE WHEN length(r.owner)=16 THEN r.owner END,CASE WHEN length(r.incarnation)=16 THEN r.incarnation END,r.storage_id,r.disposition,r.retry_at,r.result_phase,r.reservation_bytes,j.principal_id,j.library_id FROM native_stopped_attempts r JOIN acquisition_jobs j ON j.id=r.job_id WHERE r.job_id=? AND r.generation=?")
        .bind(attempt.job.get() as i64).bind(attempt.generation.get()).fetch_optional(&mut *connection).await?;
    let Some((owner, inc, root, kind, retry, phase, bytes, p, l)) = row else {
        return Ok(None);
    };
    if owner.as_deref() != Some(lease.owner.get().to_be_bytes().as_slice())
        || inc.as_deref() != Some(attempt.incarnation.get().to_be_bytes().as_slice())
        || root != proof.root().id
    {
        return Err(ContentError::StaleAttempt);
    }
    if (kind, retry) != requested(proof.disposition())? {
        return Err(ContentError::Conflict);
    }
    let mut record = load_record(
        connection,
        PrincipalId(p as u128),
        LibraryId(l as u128),
        AcquisitionId::from_u64(attempt.job.get() as u64).map_err(acquisition)?,
    )
    .await
    .map_err(acquisition)?
    .ok_or(ContentError::Integrity)?;
    if record.snapshot.incarnation != attempt.incarnation || bytes < 0 {
        return Err(ContentError::Integrity);
    }
    record.snapshot.attempts = attempt.generation.get();
    record.snapshot.state = match phase {
        0 => JobState::Ready { not_before: retry },
        5 => JobState::Cancelled,
        6 => JobState::Failed,
        _ => return Err(ContentError::Integrity),
    };
    Job::from_snapshot(record.snapshot).map_err(|_| ContentError::Integrity)?;
    Ok(Some(PartialReconciliation {
        record,
        retained_reservation_bytes: bytes as u64,
    }))
}

pub(super) async fn retire(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    proof: NativeStoppedProof,
) -> Result<ContentOutcome, ContentError> {
    if !proof.is_bound() {
        return Err(ContentError::Integrity);
    }
    let (kind, retry) = requested(proof.disposition())?;
    check_root(connection, proof.root()).await?;
    runtime
        .audit_leases(connection)
        .await
        .map_err(acquisition)?;
    if let Some(result) = replay(connection, &proof).await? {
        return Ok(ContentOutcome::Partial(result));
    }
    let lease = proof.lease();
    let attempt = lease.attempt();
    let (mut record, owner, _, _) = load_attempt(connection, attempt.job.get())
        .await
        .map_err(acquisition)?;
    let mut job = Job::from_snapshot(record.snapshot).map_err(|_| ContentError::Integrity)?;
    if owner != lease.owner || job.active_attempt() != Some(attempt) {
        return Err(ContentError::StaleAttempt);
    }
    let id: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT id FROM acquisition_stages WHERE job_id=? AND generation=? AND owner=?",
    )
    .bind(record.id.get() as i64)
    .bind(attempt.generation.get())
    .bind(owner.get().to_be_bytes().as_slice())
    .fetch_optional(&mut *connection)
    .await?;
    let retained = match &id {
        Some(id) => {
            let plan = stage(
                connection,
                id.as_slice()
                    .try_into()
                    .map_err(|_| ContentError::Integrity)?,
            )
            .await?;
            if plan.root != proof.root() || plan.lease != lease {
                return Err(ContentError::IdentityMismatch);
            }
            if plan.phase != 0 {
                return Err(ContentError::RecoveryRequired);
            }
            record.max_bytes
        }
        None => 0,
    };
    let cancelled = matches!(
        record.snapshot.state,
        JobState::Cancelling
            | JobState::Reconciling {
                cancel_requested: true
            }
    );
    let outcome = if cancelled {
        StoppedOutcome::Cancelled
    } else {
        match proof.disposition() {
            PartialDisposition::Fail => StoppedOutcome::Failed,
            PartialDisposition::RetryAt { not_before } => StoppedOutcome::RetrySafe { not_before },
        }
    };
    job.record_stopped(attempt, outcome)
        .map_err(|_| ContentError::Integrity)?;
    let phase = match job.snapshot().state {
        JobState::Ready { .. } => {
            grant(
                connection,
                record.principal,
                record.library,
                Action::CreateJob,
                true,
            )
            .await?;
            0
        }
        JobState::Cancelled => 5,
        JobState::Failed => 6,
        _ => return Err(ContentError::Integrity),
    };
    let inserted=sqlx::query("INSERT INTO native_stopped_attempts(job_id,generation,incarnation,owner,storage_id,stage_id,reservation_bytes,disposition,retry_at,result_phase,observed_at) VALUES(?,?,?,?,?,?,?,?,?,?,?)")
        .bind(record.id.get() as i64).bind(attempt.generation.get()).bind(attempt.incarnation.get().to_be_bytes().as_slice()).bind(owner.get().to_be_bytes().as_slice()).bind(proof.root().id).bind(id).bind(retained as i64).bind(kind).bind(retry).bind(phase).bind(clock()?).execute(&mut *connection).await?;
    if inserted.rows_affected() != 1 {
        return Err(ContentError::Integrity);
    }
    let removed =
        sqlx::query("DELETE FROM acquisition_attempts WHERE job_id=? AND generation=? AND owner=?")
            .bind(record.id.get() as i64)
            .bind(attempt.generation.get())
            .bind(owner.get().to_be_bytes().as_slice())
            .execute(&mut *connection)
            .await?;
    if removed.rows_affected() != 1 {
        return Err(ContentError::Integrity);
    }
    let changed=sqlx::query("UPDATE acquisition_jobs SET phase=?,cancel_requested=0,not_before=CASE WHEN ?=0 THEN ? ELSE not_before END WHERE id=? AND attempts=? AND phase IN(1,2,3)")
        .bind(phase).bind(phase).bind(retry).bind(record.id.get() as i64).bind(attempt.generation.get()).execute(connection).await?;
    if changed.rows_affected() != 1 {
        return Err(ContentError::Integrity);
    }
    record.snapshot = job.snapshot();
    Ok(ContentOutcome::Partial(PartialReconciliation {
        record,
        retained_reservation_bytes: retained,
    }))
}

pub(super) async fn interrupted(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    root: RootRecord,
    after: Option<AcquisitionId>,
    limit: NonZeroU8,
) -> Result<ContentOutcome, ContentError> {
    check_root(connection, root).await?;
    let owner = runtime.run().map_err(acquisition)?;
    let ids:Vec<i64>=sqlx::query_scalar("SELECT a.job_id FROM acquisition_attempts a LEFT JOIN acquisition_stages s ON s.job_id=a.job_id AND s.generation=a.generation AND s.owner=a.owner WHERE a.owner<>? AND a.job_id>? AND (s.id IS NULL OR (s.phase=0 AND s.storage_id=?)) ORDER BY a.job_id LIMIT ?")
        .bind(owner.get().to_be_bytes().as_slice()).bind(after.map_or(0,|id|id.get()) as i64).bind(root.id).bind(limit.get()).fetch_all(&mut *connection).await?;
    let mut leases = Vec::with_capacity(ids.len());
    for id in ids {
        let (record, owner, _, _) = load_attempt(connection, id as u128)
            .await
            .map_err(acquisition)?;
        let attempt = Job::from_snapshot(record.snapshot)
            .map_err(|_| ContentError::Integrity)?
            .active_attempt()
            .ok_or(ContentError::StaleAttempt)?;
        leases.push(AcquisitionLease { attempt, owner });
    }
    Ok(ContentOutcome::Leases(leases))
}
