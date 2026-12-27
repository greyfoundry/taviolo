//! Typed native-storage metadata transactions on the existing store connection.

use super::attempts::{AcquisitionLease, load_attempt};
use super::local_authority::{self, AuthorityOperation, AuthorityOutcome};
use super::{
    AcquisitionError, AcquisitionId, AcquisitionRecord, SourceRuntime, load_record, random_identity,
};
use crate::content::{ContentError, NativeProof, StoredAsset, StoredAssetId};
use sqlx::{Connection, SqliteConnection};
use std::num::{NonZeroU8, NonZeroU32, NonZeroU128};
use taviolo_core::jobs::{AttemptKey, Job, JobState, StoppedOutcome};
use taviolo_core::security::{Action, LibraryId, PrincipalId};

#[path = "cleanup.rs"]
mod cleanup;
#[path = "partials.rs"]
mod partials;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CleanupPlan {
    pub stage_id: [u8; 16],
    pub bytes: u64,
    pub confirmed: bool,
}
pub(crate) struct RetiredStagePlan {
    pub lease: AcquisitionLease,
    pub entry: crate::content::RetiredPartial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RootRecord {
    pub id: i64,
    pub identity: [u8; 16],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StagePlan {
    pub id: [u8; 16],
    pub lease: AcquisitionLease,
    pub root: RootRecord,
    pub record: AcquisitionRecord,
    pub phase: u8,
    pub digest: Option<[u8; 32]>,
    pub byte_length: Option<u64>,
}
pub(crate) enum ContentOperation {
    RetiredStage {
        root: RootRecord,
        id: crate::content::RetiredStageId,
    },
    RetiredPartials {
        root: RootRecord,
        after: Option<crate::content::RetiredStageId>,
        limit: NonZeroU8,
    },
    BeginCleanup(crate::content::NativeCleanupRequest),
    ConfirmCleanup(crate::content::NativeCleanupProof),
    PendingCleanups {
        root: RootRecord,
        after: Option<AcquisitionLease>,
        limit: NonZeroU8,
    },
    RetirePartial(crate::content::NativeStoppedProof),
    InterruptedPartials {
        root: RootRecord,
        after: Option<AcquisitionId>,
        limit: NonZeroU8,
    },
    Root,
    BindRoot([u8; 16]),
    Begin(AcquisitionLease, RootRecord),
    CheckWrite([u8; 16], AcquisitionLease),
    Prepare([u8; 16], AcquisitionLease, [u8; 32], u64),
    Complete(NativeProof),
    Asset {
        principal: PrincipalId,
        library: LibraryId,
        id: StoredAssetId,
        root: RootRecord,
        permits: bool,
    },
    Result {
        principal: PrincipalId,
        library: LibraryId,
        job: AcquisitionId,
        root: RootRecord,
        permits: bool,
    },
    Recover {
        root: RootRecord,
        after: Option<AcquisitionId>,
        limit: NonZeroU8,
    },
}
pub(crate) enum ContentOutcome {
    RetiredStage(RetiredStagePlan),
    RetiredPartials(crate::content::RetiredPartialBatch),
    CleanupPlan(CleanupPlan),
    Cleanup(crate::content::PartialCleanup),
    Partial(crate::content::PartialReconciliation),
    Leases(Vec<AcquisitionLease>),
    Root(Option<RootRecord>),
    Stage(StagePlan),
    Asset(Option<StoredAsset>),
    Plans(Vec<StagePlan>),
}

pub(in crate::persistence) async fn apply(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: ContentOperation,
) -> Result<ContentOutcome, ContentError> {
    // Admission can outlive its waiter. Keep exact native exclusion through the
    // final commit/rollback, including when reply delivery is abandoned.
    let _activity = match &operation {
        ContentOperation::RetirePartial(proof) => Some(proof.hold()),
        ContentOperation::BeginCleanup(request) => Some(request.hold()),
        ContentOperation::ConfirmCleanup(proof) => Some(proof.request().hold()),
        _ => None,
    };
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    let outcome = apply_in(&mut transaction, runtime, operation).await;
    match outcome {
        Ok(value) => {
            transaction
                .commit()
                .await
                .map_err(|_| ContentError::OutcomeUnknown)?;
            Ok(value)
        }
        Err(error) => {
            transaction
                .rollback()
                .await
                .map_err(|_| ContentError::OutcomeUnknown)?;
            Err(error)
        }
    }
}
fn acquisition(error: AcquisitionError) -> ContentError {
    match error {
        AcquisitionError::Denied => ContentError::Denied,
        AcquisitionError::StaleAttempt => ContentError::StaleAttempt,
        AcquisitionError::Integrity => ContentError::Integrity,
        AcquisitionError::Clock => ContentError::Clock,
        _ => ContentError::Storage,
    }
}
fn clock() -> Result<i64, ContentError> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        Err(ContentError::Clock)
    } else {
        Ok(now)
    }
}
async fn grant(
    connection: &mut SqliteConnection,
    p: PrincipalId,
    l: LibraryId,
    action: Action,
    permits: bool,
) -> Result<(), ContentError> {
    let op = AuthorityOperation::check(p, l, action, permits).ok_or(ContentError::Denied)?;
    match local_authority::apply(connection, op)
        .await
        .map_err(|_| ContentError::Storage)?
    {
        AuthorityOutcome::Allowed(true) => Ok(()),
        _ => Err(ContentError::Denied),
    }
}
async fn root(connection: &mut SqliteConnection) -> Result<Option<RootRecord>, ContentError> {
    let row:Option<(i64,Option<Vec<u8>>,i64)>=sqlx::query_as("SELECT id,CASE WHEN length(identity)=16 THEN identity END,kind FROM storage_roots WHERE name='native-local'")
        .fetch_optional(connection).await?;
    row.map(|(id, bytes, kind)| {
        let identity = bytes
            .ok_or(ContentError::IdentityMismatch)?
            .try_into()
            .map_err(|_| ContentError::IdentityMismatch)?;
        if id <= 0 || kind != 1 || identity == [0; 16] {
            return Err(ContentError::IdentityMismatch);
        }
        Ok(RootRecord { id, identity })
    })
    .transpose()
}
async fn check_root(
    connection: &mut SqliteConnection,
    expected: RootRecord,
) -> Result<(), ContentError> {
    if root(connection).await? != Some(expected) {
        return Err(ContentError::IdentityMismatch);
    }
    Ok(())
}
async fn current(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    lease: AcquisitionLease,
    ingest: bool,
) -> Result<AcquisitionRecord, ContentError> {
    if runtime.run().map_err(acquisition)? != lease.owner {
        return Err(ContentError::StaleAttempt);
    }
    let (record, owner, observed, until) = load_attempt(connection, lease.attempt.job.get())
        .await
        .map_err(acquisition)?;
    let job = Job::from_snapshot(record.snapshot).map_err(|_| ContentError::Integrity)?;
    if owner != lease.owner || job.active_attempt() != Some(lease.attempt) {
        return Err(ContentError::StaleAttempt);
    }
    if ingest {
        grant(
            connection,
            record.principal,
            record.library,
            Action::CreateJob,
            true,
        )
        .await?;
        match record.snapshot.state {
            JobState::Cancelling | JobState::Cancelled => return Err(ContentError::Cancelled),
            JobState::Running => {}
            _ => return Err(ContentError::RecoveryRequired),
        }
        let now = clock()?;
        if now < observed || now >= until {
            return Err(ContentError::RecoveryRequired);
        }
    }
    Ok(record)
}
async fn stage(connection: &mut SqliteConnection, id: [u8; 16]) -> Result<StagePlan, ContentError> {
    type Raw = (
        i64,
        i64,
        i64,
        Option<Vec<u8>>,
        i64,
        Option<Vec<u8>>,
        i64,
        Option<Vec<u8>>,
        i64,
        Option<Vec<u8>>,
        Option<i64>,
    );
    let row:Option<Raw>=sqlx::query_as("SELECT s.job_id,j.principal_id,j.library_id,CASE WHEN length(s.incarnation)=16 THEN s.incarnation END,s.generation,CASE WHEN length(s.owner)=16 THEN s.owner END,s.storage_id,CASE WHEN length(r.identity)=16 THEN r.identity END,s.phase,CASE WHEN length(s.sha256)=32 THEN s.sha256 END,s.byte_length FROM acquisition_stages s JOIN acquisition_jobs j ON j.id=s.job_id JOIN storage_roots r ON r.id=s.storage_id WHERE s.id=?")
        .bind(id.as_slice()).fetch_optional(&mut *connection).await?;
    let (job, p, l, inc, g, owner, root, identity, phase, digest, length) =
        row.ok_or(ContentError::NotFound)?;
    let inc: [u8; 16] = inc
        .ok_or(ContentError::Integrity)?
        .try_into()
        .map_err(|_| ContentError::Integrity)?;
    let owner: [u8; 16] = owner
        .ok_or(ContentError::Integrity)?
        .try_into()
        .map_err(|_| ContentError::Integrity)?;
    let identity: [u8; 16] = identity
        .ok_or(ContentError::IdentityMismatch)?
        .try_into()
        .map_err(|_| ContentError::IdentityMismatch)?;
    let id_job = AcquisitionId::from_u64(u64::try_from(job).map_err(|_| ContentError::Integrity)?)
        .map_err(acquisition)?;
    let record = load_record(
        connection,
        PrincipalId(p as u128),
        LibraryId(l as u128),
        id_job,
    )
    .await
    .map_err(acquisition)?
    .ok_or(ContentError::Integrity)?;
    let lease = AcquisitionLease {
        attempt: AttemptKey {
            job: NonZeroU128::new(job as u128).ok_or(ContentError::Integrity)?,
            incarnation: NonZeroU128::new(u128::from_be_bytes(inc))
                .ok_or(ContentError::Integrity)?,
            generation: u32::try_from(g)
                .ok()
                .and_then(NonZeroU32::new)
                .filter(|g| g.get() <= 65535)
                .ok_or(ContentError::Integrity)?,
        },
        owner: NonZeroU128::new(u128::from_be_bytes(owner)).ok_or(ContentError::Integrity)?,
    };
    if record.snapshot.incarnation != lease.attempt.incarnation
        || record.snapshot.attempts != lease.attempt.generation.get()
    {
        return Err(ContentError::StaleAttempt);
    }
    let digest: Option<[u8; 32]> = digest
        .map(|bytes| bytes.try_into().map_err(|_| ContentError::Integrity))
        .transpose()?;
    let byte_length = length
        .map(|value| u64::try_from(value).map_err(|_| ContentError::Integrity))
        .transpose()?;
    if root <= 0
        || identity == [0; 16]
        || !(0..=2).contains(&phase)
        || (phase == 0 && (digest.is_some() || byte_length.is_some()))
        || (phase > 0
            && (digest.is_none() || byte_length.is_none_or(|size| size > record.max_bytes)))
    {
        return Err(ContentError::Integrity);
    }
    Ok(StagePlan {
        id,
        lease,
        root: RootRecord { id: root, identity },
        record,
        phase: phase as u8,
        digest,
        byte_length,
    })
}

async fn asset(
    connection: &mut SqliteConnection,
    id: StoredAssetId,
    library: LibraryId,
    root: RootRecord,
) -> Result<Option<StoredAsset>, ContentError> {
    type Raw = (i64, i64, i64, i64, Option<Vec<u8>>, i64);
    let row:Option<Raw>=sqlx::query_as("SELECT a.id,a.library_id,a.created_by,b.byte_length,CASE WHEN length(b.sha256)=32 THEN b.sha256 END,a.verified_at FROM assets a JOIN content_blobs b ON b.id=a.blob_id JOIN content_locations l ON l.blob_id=b.id WHERE a.id=? AND a.library_id=? AND l.storage_id=?")
        .bind(id.get() as i64).bind(library.0 as i64).bind(root.id).fetch_optional(connection).await?;
    row.map(|(id, l, p, size, digest, at)| {
        if id <= 0 || l <= 0 || p <= 0 || size < 0 || at < 0 {
            return Err(ContentError::Integrity);
        }
        Ok(StoredAsset {
            id: StoredAssetId::from_u64(id as u64)?,
            library: LibraryId(l as u128),
            created_by: PrincipalId(p as u128),
            byte_length: size as u64,
            sha256: digest
                .ok_or(ContentError::Integrity)?
                .try_into()
                .map_err(|_| ContentError::Integrity)?,
            verified_at: at,
        })
    })
    .transpose()
}

async fn apply_in(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: ContentOperation,
) -> Result<ContentOutcome, ContentError> {
    match operation {
        ContentOperation::RetiredStage { root, id } => cleanup::lookup(connection, root, id)
            .await
            .map(ContentOutcome::RetiredStage),
        ContentOperation::RetiredPartials { root, after, limit } => {
            cleanup::list(connection, root, after, limit).await
        }
        ContentOperation::BeginCleanup(request) => {
            cleanup::begin(connection, runtime, request).await
        }
        ContentOperation::ConfirmCleanup(proof) => {
            cleanup::confirm(connection, runtime, proof).await
        }
        ContentOperation::PendingCleanups { root, after, limit } => {
            cleanup::pending(connection, root, after, limit).await
        }
        ContentOperation::RetirePartial(proof) => {
            partials::retire(connection, runtime, proof).await
        }
        ContentOperation::InterruptedPartials { root, after, limit } => {
            partials::interrupted(connection, runtime, root, after, limit).await
        }
        ContentOperation::Root => Ok(ContentOutcome::Root(root(connection).await?)),
        ContentOperation::BindRoot(identity) => {
            if identity == [0; 16] {
                return Err(ContentError::IdentityMismatch);
            }
            let result=sqlx::query("INSERT INTO storage_roots(name,identity,kind) VALUES('native-local',?,1) ON CONFLICT(name) DO NOTHING").bind(identity.as_slice()).execute(&mut *connection).await?;
            if result.rows_affected() > 1 {
                return Err(ContentError::Integrity);
            }
            let record = root(connection).await?.ok_or(ContentError::Integrity)?;
            if record.identity != identity {
                return Err(ContentError::IdentityMismatch);
            }
            Ok(ContentOutcome::Root(Some(record)))
        }
        ContentOperation::Begin(lease, storage) => {
            let record = current(connection, runtime, lease, true).await?;
            check_root(connection, storage).await?;
            let existing:Option<Vec<u8>>=sqlx::query_scalar("SELECT CASE WHEN length(id)=16 THEN id END FROM acquisition_stages WHERE job_id=? AND generation=? AND owner=?")
                .bind(record.id.0).bind(lease.attempt.generation.get()).bind(lease.owner.get().to_be_bytes().as_slice()).fetch_optional(&mut *connection).await?;
            if let Some(id) = existing {
                let plan = stage(
                    connection,
                    id.try_into().map_err(|_| ContentError::Integrity)?,
                )
                .await?;
                if plan.root != storage || plan.phase != 0 {
                    return Err(ContentError::RecoveryRequired);
                }
                return Ok(ContentOutcome::Stage(plan));
            }
            let id = random_identity().map_err(acquisition)?;
            let result=sqlx::query("INSERT INTO acquisition_stages(id,job_id,incarnation,generation,owner,storage_id,phase) VALUES(?,?,?,?,?,?,0)")
                .bind(id.as_slice()).bind(record.id.0).bind(lease.attempt.incarnation.get().to_be_bytes().as_slice()).bind(lease.attempt.generation.get()).bind(lease.owner.get().to_be_bytes().as_slice()).bind(storage.id).execute(&mut *connection).await?;
            if result.rows_affected() != 1 {
                return Err(ContentError::Integrity);
            }
            Ok(ContentOutcome::Stage(stage(connection, id).await?))
        }
        ContentOperation::CheckWrite(id, lease) => {
            current(connection, runtime, lease, true).await?;
            let plan = stage(connection, id).await?;
            if plan.lease != lease {
                return Err(ContentError::StaleAttempt);
            }
            if plan.phase != 0 {
                return Err(ContentError::RecoveryRequired);
            }
            Ok(ContentOutcome::Stage(plan))
        }
        ContentOperation::Prepare(id, lease, digest, size) => {
            let plan = stage(connection, id).await?;
            if plan.lease != lease {
                return Err(ContentError::StaleAttempt);
            }
            if runtime.run().map_err(acquisition)? != lease.owner {
                return Err(ContentError::StaleAttempt);
            }
            if size > plan.record.max_bytes {
                return Err(ContentError::TooLarge);
            }
            if plan.phase > 0 {
                if plan.digest != Some(digest) || plan.byte_length != Some(size) {
                    return Err(ContentError::Integrity);
                }
                return Ok(ContentOutcome::Stage(plan));
            }
            current(connection, runtime, lease, false).await?;
            let changed=sqlx::query("UPDATE acquisition_stages SET phase=1,sha256=?,byte_length=? WHERE id=? AND phase=0")
                .bind(digest.as_slice()).bind(size as i64).bind(id.as_slice()).execute(&mut *connection).await?;
            if changed.rows_affected() != 1 {
                return Err(ContentError::Integrity);
            }
            Ok(ContentOutcome::Stage(stage(connection, id).await?))
        }
        ContentOperation::Complete(proof) => complete(connection, runtime, proof).await,
        ContentOperation::Asset {
            principal,
            library,
            id,
            root,
            permits,
        } => {
            grant(
                connection,
                principal,
                library,
                Action::ReadCatalogue,
                permits,
            )
            .await?;
            check_root(connection, root).await?;
            Ok(ContentOutcome::Asset(
                asset(connection, id, library, root).await?,
            ))
        }
        ContentOperation::Result {
            principal,
            library,
            job,
            root,
            permits,
        } => {
            grant(
                connection,
                principal,
                library,
                Action::ReadCatalogue,
                permits,
            )
            .await?;
            check_root(connection, root).await?;
            let id:Option<i64>=sqlx::query_scalar("SELECT r.asset_id FROM acquisition_results r JOIN acquisition_jobs j ON j.id=r.job_id WHERE j.id=? AND j.principal_id=? AND j.library_id=?")
                .bind(job.0).bind(principal.0 as i64).bind(library.0 as i64).fetch_optional(&mut *connection).await?;
            let value = if let Some(id) = id {
                asset(
                    connection,
                    StoredAssetId::from_u64(id as u64)?,
                    library,
                    root,
                )
                .await?
            } else {
                None
            };
            Ok(ContentOutcome::Asset(value))
        }
        ContentOperation::Recover { root, after, limit } => {
            check_root(connection, root).await?;
            let ids:Vec<Option<Vec<u8>>>=sqlx::query_scalar("SELECT CASE WHEN length(s.id)=16 THEN s.id END FROM acquisition_stages s JOIN acquisition_attempts a ON a.job_id=s.job_id AND a.generation=s.generation AND a.owner=s.owner WHERE s.storage_id=? AND s.phase=1 AND s.job_id>? ORDER BY s.job_id LIMIT ?")
                .bind(root.id).bind(after.map_or(0,|id|id.0)).bind(limit.get()).fetch_all(&mut *connection).await?;
            let mut plans = Vec::with_capacity(ids.len());
            for id in ids {
                plans.push(
                    stage(
                        connection,
                        id.ok_or(ContentError::Integrity)?
                            .try_into()
                            .map_err(|_| ContentError::Integrity)?,
                    )
                    .await?,
                );
            }
            Ok(ContentOutcome::Plans(plans))
        }
    }
}

async fn complete(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    proof: NativeProof,
) -> Result<ContentOutcome, ContentError> {
    let expected = proof.plan();
    let plan = stage(connection, expected.id).await?;
    if plan.lease != expected.lease
        || plan.root != expected.root
        || plan.digest != expected.digest
        || plan.byte_length != expected.byte_length
        || plan.phase == 0
    {
        return Err(ContentError::Integrity);
    }
    check_root(connection, plan.root).await?;
    if !proof.recovery() && runtime.run().map_err(acquisition)? != plan.lease.owner {
        return Err(ContentError::StaleAttempt);
    }
    if plan.phase == 2 {
        let id: i64 = sqlx::query_scalar(
            "SELECT asset_id FROM acquisition_results WHERE job_id=? AND stage_id=?",
        )
        .bind(plan.record.id.0)
        .bind(plan.id.as_slice())
        .fetch_one(&mut *connection)
        .await?;
        let result = asset(
            connection,
            StoredAssetId::from_u64(id as u64)?,
            plan.record.library,
            plan.root,
        )
        .await?
        .ok_or(ContentError::Integrity)?;
        return Ok(ContentOutcome::Asset(Some(result)));
    }
    let (record, owner, _, _) = load_attempt(connection, plan.lease.attempt.job.get())
        .await
        .map_err(acquisition)?;
    let mut job = Job::from_snapshot(record.snapshot).map_err(|_| ContentError::Integrity)?;
    if owner != plan.lease.owner || job.active_attempt() != Some(plan.lease.attempt) {
        return Err(ContentError::StaleAttempt);
    }
    let digest = plan.digest.ok_or(ContentError::Integrity)?;
    let size = plan.byte_length.ok_or(ContentError::Integrity)?;
    let now = clock()?;
    sqlx::query(
        "INSERT INTO content_blobs(sha256,byte_length) VALUES(?,?) ON CONFLICT(sha256) DO NOTHING",
    )
    .bind(digest.as_slice())
    .bind(size as i64)
    .execute(&mut *connection)
    .await?;
    let (blob, length): (i64, i64) =
        sqlx::query_as("SELECT id,byte_length FROM content_blobs WHERE sha256=?")
            .bind(digest.as_slice())
            .fetch_one(&mut *connection)
            .await?;
    if blob <= 0 || length != size as i64 {
        return Err(ContentError::Integrity);
    }
    sqlx::query("INSERT INTO content_locations(blob_id,storage_id,verified_at) VALUES(?,?,?) ON CONFLICT(blob_id,storage_id) DO NOTHING").bind(blob).bind(plan.root.id).bind(now).execute(&mut *connection).await?;
    let present: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM content_locations WHERE blob_id=? AND storage_id=?)",
    )
    .bind(blob)
    .bind(plan.root.id)
    .fetch_one(&mut *connection)
    .await?;
    if !present {
        return Err(ContentError::Integrity);
    }
    let id:i64=sqlx::query_scalar("INSERT INTO assets(library_id,created_by,blob_id,verified_at) VALUES(?,?,?,?) RETURNING id").bind(record.library.0 as i64).bind(record.principal.0 as i64).bind(blob).bind(now).fetch_one(&mut *connection).await?;
    let inserted =
        sqlx::query("INSERT INTO acquisition_results(job_id,stage_id,asset_id) VALUES(?,?,?)")
            .bind(record.id.0)
            .bind(plan.id.as_slice())
            .bind(id)
            .execute(&mut *connection)
            .await?;
    if inserted.rows_affected() != 1 {
        return Err(ContentError::Integrity);
    }
    let changed = sqlx::query("UPDATE acquisition_stages SET phase=2 WHERE id=? AND phase=1")
        .bind(plan.id.as_slice())
        .execute(&mut *connection)
        .await?;
    if changed.rows_affected() != 1 {
        return Err(ContentError::Integrity);
    }
    let removed =
        sqlx::query("DELETE FROM acquisition_attempts WHERE job_id=? AND generation=? AND owner=?")
            .bind(record.id.0)
            .bind(plan.lease.attempt.generation.get())
            .bind(owner.get().to_be_bytes().as_slice())
            .execute(&mut *connection)
            .await?;
    if removed.rows_affected() != 1 {
        return Err(ContentError::Integrity);
    }
    job.record_stopped(plan.lease.attempt, StoppedOutcome::Completed)
        .map_err(|_| ContentError::Integrity)?;
    let changed=sqlx::query("UPDATE acquisition_jobs SET phase=4,cancel_requested=0 WHERE id=? AND attempts=? AND phase IN(1,2,3)").bind(record.id.0).bind(plan.lease.attempt.generation.get()).execute(&mut *connection).await?;
    if changed.rows_affected() != 1 {
        return Err(ContentError::Integrity);
    }
    Ok(ContentOutcome::Asset(Some(
        asset(
            connection,
            StoredAssetId::from_u64(id as u64)?,
            record.library,
            plan.root,
        )
        .await?
        .ok_or(ContentError::Integrity)?,
    )))
}
