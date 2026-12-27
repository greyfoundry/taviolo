//! Archived-stage cleanup; the current live stage loader deliberately remains fenced.

use super::{
    CleanupPlan, ContentOutcome, RetiredStagePlan, RootRecord, acquisition, check_root, clock,
};
use crate::content::{
    ContentError, NativeCleanupProof, NativeCleanupRequest, NativeCleanupState, PartialCleanup,
    RetiredPartial, RetiredPartialBatch, RetiredStageId,
};
use crate::persistence::acquisitions::{AcquisitionLease, SourceRuntime};
use sqlx::SqliteConnection;
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU128};
use taviolo_core::jobs::AttemptKey;

macro_rules! retired_stage_sql { () => { "SELECT r.job_id,r.generation,CASE WHEN length(r.incarnation)=16 THEN r.incarnation END,CASE WHEN length(r.owner)=16 THEN r.owner END,r.reservation_bytes,EXISTS(SELECT 1 FROM native_cleanup_intents i WHERE i.stage_id=r.stage_id),EXISTS(SELECT 1 FROM native_cleanup_confirmations c WHERE c.stage_id=r.stage_id) FROM native_stopped_attempts r WHERE r.stage_id=? AND r.storage_id=?" }; }
const RETIRED_STAGE: &str = retired_stage_sql!();
macro_rules! retired_ids_sql { () => { "SELECT CASE WHEN length(r.stage_id)=16 THEN r.stage_id END FROM native_stopped_attempts r WHERE r.storage_id=? AND r.stage_id IS NOT NULL AND (r.job_id,r.generation)>(?,?) ORDER BY r.job_id,r.generation LIMIT ?" }; }
const RETIRED_IDS: &str = retired_ids_sql!();

pub(super) async fn lookup(
    c: &mut SqliteConnection,
    root: RootRecord,
    id: RetiredStageId,
) -> Result<RetiredStagePlan, ContentError> {
    check_root(c, root).await?;
    type Raw = (i64, i64, Option<Vec<u8>>, Option<Vec<u8>>, i64, bool, bool);
    let row: Option<Raw> = sqlx::query_as(RETIRED_STAGE)
        .bind(id.as_bytes().as_slice())
        .bind(root.id)
        .fetch_optional(c)
        .await?;
    let (job, generation, inc, owner, bytes, pending, confirmed) =
        row.ok_or(ContentError::NotFound)?;
    let identity = |value: Option<Vec<u8>>| -> Result<NonZeroU128, ContentError> {
        NonZeroU128::new(u128::from_be_bytes(
            value
                .ok_or(ContentError::Integrity)?
                .try_into()
                .map_err(|_| ContentError::Integrity)?,
        ))
        .ok_or(ContentError::Integrity)
    };
    let job =
        super::AcquisitionId::from_u64(u64::try_from(job).map_err(|_| ContentError::Integrity)?)
            .map_err(|_| ContentError::Integrity)?;
    let generation = u16::try_from(generation)
        .ok()
        .and_then(NonZeroU16::new)
        .ok_or(ContentError::Integrity)?;
    if bytes <= 0 || (confirmed && !pending) {
        return Err(ContentError::Integrity);
    }
    Ok(RetiredStagePlan {
        lease: AcquisitionLease {
            attempt: AttemptKey {
                job: NonZeroU128::new(job.get() as u128).ok_or(ContentError::Integrity)?,
                generation: NonZeroU32::new(u32::from(generation.get()))
                    .ok_or(ContentError::Integrity)?,
                incarnation: identity(inc)?,
            },
            owner: identity(owner)?,
        },
        entry: RetiredPartial {
            id,
            job,
            generation,
            reservation_bytes: bytes as u64,
            retained_reservation_bytes: if confirmed { 0 } else { bytes as u64 },
            cleanup: if confirmed {
                NativeCleanupState::Confirmed
            } else if pending {
                NativeCleanupState::Pending
            } else {
                NativeCleanupState::Unrequested
            },
        },
    })
}

pub(super) async fn list(
    c: &mut SqliteConnection,
    root: RootRecord,
    after: Option<RetiredStageId>,
    limit: NonZeroU8,
) -> Result<ContentOutcome, ContentError> {
    check_root(c, root).await?;
    let (job, generation) = match after {
        Some(id) => {
            let cursor = lookup(c, root, id).await?;
            (
                cursor.entry.job.get() as i64,
                i64::from(cursor.entry.generation.get()),
            )
        }
        None => (0, 0),
    };
    let ids: Vec<Option<Vec<u8>>> = sqlx::query_scalar(RETIRED_IDS)
        .bind(root.id)
        .bind(job)
        .bind(generation)
        .bind(limit.get())
        .fetch_all(&mut *c)
        .await?;
    let mut batch = RetiredPartialBatch {
        entries: Vec::with_capacity(ids.len()),
        last_examined: None,
    };
    for id in ids {
        let id = RetiredStageId::from_bytes(
            id.ok_or(ContentError::Integrity)?
                .try_into()
                .map_err(|_| ContentError::Integrity)?,
        )
        .map_err(|_| ContentError::Integrity)?;
        let entry = lookup(c, root, id).await?.entry;
        batch.last_examined = Some(id);
        batch.entries.push(entry);
    }
    Ok(ContentOutcome::RetiredPartials(batch))
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{LocalContent, PartialDisposition};
    use crate::persistence::acquisitions::{
        AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
    };
    use crate::persistence::local_authority::{ProvisioningKey, provision_local_scope};
    use crate::persistence::{StateAuthority, store::StoreOwner};
    use sqlx::{ConnectOptions, Connection};
    use taviolo_core::security::Action;

    #[test]
    fn retired_stage_queries_use_real_unique_and_keyset_indexes_without_sorting() {
        let root = tempfile::tempdir().unwrap();
        let scope =
            provision_local_scope(root.path(), &ProvisioningKey::parse("query-plan").unwrap())
                .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let claim = runtime.block_on(async {
            let client = owner.client();
            client
                .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("query").unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/query".into()).unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(8).unwrap(),
                )
                .await
                .unwrap();
            client
                .claim_http_acquisition(
                    true,
                    AcquisitionCapacity::new(NonZeroU16::MIN, 100).unwrap(),
                    NonZeroU16::new(600).unwrap(),
                )
                .await
                .unwrap()
                .unwrap()
        });
        let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        writer.append(0, b"retained").unwrap();
        drop(writer);
        content
            .reconcile_partial(claim.lease, PartialDisposition::Fail)
            .unwrap();
        let id = content
            .retired_partials(None, NonZeroU8::MIN)
            .unwrap()
            .entries[0]
            .id;
        drop(content);
        runtime.block_on(owner.shutdown()).unwrap();
        let authority = StateAuthority::try_acquire(root.path()).unwrap();
        runtime.block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let storage: i64 =
                sqlx::query_scalar("SELECT id FROM storage_roots WHERE name='native-local'")
                    .fetch_one(&mut c)
                    .await
                    .unwrap();
            let lookup: Vec<(i64, i64, i64, String)> =
                sqlx::query_as(concat!("EXPLAIN QUERY PLAN ", retired_stage_sql!()))
                    .bind(id.as_bytes().as_slice())
                    .bind(storage)
                    .fetch_all(&mut c)
                    .await
                    .unwrap();
            let listing: Vec<(i64, i64, i64, String)> =
                sqlx::query_as(concat!("EXPLAIN QUERY PLAN ", retired_ids_sql!()))
                    .bind(storage)
                    .bind(0_i64)
                    .bind(0_i64)
                    .bind(1_i64)
                    .fetch_all(&mut c)
                    .await
                    .unwrap();
            assert!(
                lookup
                    .iter()
                    .any(|r| r.3.contains("SEARCH r USING INDEX") && r.3.contains("stage_id=?")),
                "{lookup:?}"
            );
            assert!(
                listing
                    .iter()
                    .any(|r| r.3.contains("SEARCH r USING INDEX") && r.3.contains("job_id")),
                "{listing:?}"
            );
            for row in lookup.iter().chain(&listing) {
                assert!(!row.3.contains("SCAN r"), "{row:?}");
                assert!(!row.3.contains("TEMP B-TREE"), "{row:?}");
                println!("{}", row.3);
            }
            c.close().await.unwrap();
        });
    }
}
