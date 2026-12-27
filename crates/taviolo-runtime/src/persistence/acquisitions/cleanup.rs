//! Archived-stage cleanup; the current live stage loader deliberately remains fenced.

use super::{CleanupPlan, ContentOutcome, RootRecord, acquisition, check_root, clock};
use crate::content::{ContentError, NativeCleanupProof, NativeCleanupRequest, PartialCleanup};
use crate::persistence::acquisitions::{AcquisitionLease, SourceRuntime};
use sqlx::SqliteConnection;
use std::num::{NonZeroU8, NonZeroU32, NonZeroU128};
use taviolo_core::jobs::AttemptKey;

async fn archived(
    c: &mut SqliteConnection,
    request: &NativeCleanupRequest,
) -> Result<CleanupPlan, ContentError> {
    if !request.is_bound() {
        return Err(ContentError::Integrity);
    }
    check_root(c, request.root()).await?;
    let lease = request.lease();
    let a = lease.attempt();
    type Raw = (Option<Vec<u8>>, Vec<u8>, Vec<u8>, i64, i64, bool, bool);
    let row:Option<Raw>=sqlx::query_as("SELECT r.stage_id,r.incarnation,r.owner,r.storage_id,r.reservation_bytes,EXISTS(SELECT 1 FROM acquisition_stages s WHERE s.id=r.stage_id AND s.job_id=r.job_id AND s.generation=r.generation AND s.incarnation=r.incarnation AND s.owner=r.owner AND s.storage_id=r.storage_id AND s.phase=0 AND s.sha256 IS NULL AND s.byte_length IS NULL AND NOT EXISTS(SELECT 1 FROM acquisition_results WHERE stage_id=s.id)),EXISTS(SELECT 1 FROM native_cleanup_confirmations WHERE stage_id=r.stage_id) FROM native_stopped_attempts r WHERE r.job_id=? AND r.generation=?")
        .bind(a.job.get() as i64).bind(a.generation.get()).fetch_optional(c).await?;
    let (id, inc, owner, root, bytes, bound, confirmed) = row.ok_or(ContentError::NotFound)?;
    if inc.as_slice() != a.incarnation.get().to_be_bytes()
        || owner.as_slice() != lease.owner.get().to_be_bytes()
    {
        return Err(ContentError::StaleAttempt);
    }
    if root != request.root().id {
        return Err(ContentError::IdentityMismatch);
    }
    let Some(id) = id else {
        return Err(ContentError::NotFound);
    };
    if !bound || bytes <= 0 {
        return Err(ContentError::Integrity);
    }
    Ok(CleanupPlan {
        stage_id: id.try_into().map_err(|_| ContentError::Integrity)?,
        bytes: bytes as u64,
        confirmed,
    })
}

pub(super) async fn begin(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    request: NativeCleanupRequest,
) -> Result<ContentOutcome, ContentError> {
    runtime.audit_leases(c).await.map_err(acquisition)?;
    let plan = archived(c, &request).await?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM native_cleanup_intents WHERE stage_id=?)")
            .bind(plan.stage_id.as_slice())
            .fetch_one(&mut *c)
            .await?;
    if !exists {
        let inserted =
            sqlx::query("INSERT INTO native_cleanup_intents(stage_id,requested_at) VALUES(?,?)")
                .bind(plan.stage_id.as_slice())
                .bind(clock()?)
                .execute(c)
                .await?;
        if inserted.rows_affected() != 1 {
            return Err(ContentError::Integrity);
        }
    }
    Ok(ContentOutcome::CleanupPlan(plan))
}
pub(super) async fn confirm(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    proof: NativeCleanupProof,
) -> Result<ContentOutcome, ContentError> {
    runtime.audit_leases(c).await.map_err(acquisition)?;
    let plan = archived(c, proof.request()).await?;
    if plan.stage_id != proof.stage_id() {
        return Err(ContentError::Integrity);
    }
    if !plan.confirmed {
        let inserted = sqlx::query(
            "INSERT INTO native_cleanup_confirmations(stage_id,observed_at) VALUES(?,?)",
        )
        .bind(plan.stage_id.as_slice())
        .bind(clock()?)
        .execute(c)
        .await?;
        if inserted.rows_affected() != 1 {
            return Err(ContentError::Integrity);
        }
    }
    Ok(ContentOutcome::Cleanup(PartialCleanup {
        lease: proof.request().lease(),
        released_reservation_bytes: plan.bytes,
    }))
}
pub(super) async fn pending(
    c: &mut SqliteConnection,
    root: RootRecord,
    after: Option<AcquisitionLease>,
    limit: NonZeroU8,
) -> Result<ContentOutcome, ContentError> {
    check_root(c, root).await?;
    let (job, generation) = after.map_or((0, 0), |l| {
        (l.attempt().job.get() as i64, l.attempt().generation.get())
    });
    type Raw = (i64, i64, Vec<u8>, Vec<u8>);
    let rows:Vec<Raw>=sqlx::query_as("SELECT r.job_id,r.generation,r.incarnation,r.owner FROM native_cleanup_intents i JOIN native_stopped_attempts r ON r.stage_id=i.stage_id WHERE r.storage_id=? AND (r.job_id>? OR (r.job_id=? AND r.generation>?)) AND NOT EXISTS(SELECT 1 FROM native_cleanup_confirmations WHERE stage_id=i.stage_id) ORDER BY r.job_id,r.generation LIMIT ?")
        .bind(root.id).bind(job).bind(job).bind(generation).bind(limit.get()).fetch_all(c).await?;
    let mut leases = Vec::with_capacity(rows.len());
    for (job, generation, inc, owner) in rows {
        let identity = |v: Vec<u8>| -> Result<NonZeroU128, ContentError> {
            NonZeroU128::new(u128::from_be_bytes(
                v.try_into().map_err(|_| ContentError::Integrity)?,
            ))
            .ok_or(ContentError::Integrity)
        };
        leases.push(AcquisitionLease {
            attempt: AttemptKey {
                job: NonZeroU128::new(u128::try_from(job).map_err(|_| ContentError::Integrity)?)
                    .ok_or(ContentError::Integrity)?,
                incarnation: identity(inc)?,
                generation: u32::try_from(generation)
                    .ok()
                    .and_then(NonZeroU32::new)
                    .filter(|g| g.get() <= 65535)
                    .ok_or(ContentError::Integrity)?,
            },
            owner: identity(owner)?,
        });
    }
    Ok(ContentOutcome::Leases(leases))
}
