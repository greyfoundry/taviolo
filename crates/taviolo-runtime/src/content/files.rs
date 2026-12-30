use super::{
    AssetChunk, AssetVerification, ContentError, MAX_CHUNK, NativeCleanupProof,
    NativeCleanupRequest, NativeProof, NativeStoppedProof, PartialCleanup, PartialCleanupBatch,
    PartialCleanupFailure, PartialDisposition, PartialReconciliation, PartialRecoveryBatch,
    RecoveryBatch, RecoveryFailure, StoredAsset, StoredAssetId,
};
use crate::persistence::acquisitions::storage::{
    ContentOperation, ContentOutcome, RootRecord, StagePlan,
};
use crate::persistence::acquisitions::{AcquisitionId, AcquisitionLease};
use crate::persistence::store::StoreOwner;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::num::{NonZeroU8, NonZeroU16};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::Ordering};
use taviolo_core::security::{LibraryId, PrincipalId};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const MAGIC: &[u8] = b"TAVIOLO-CONTENT-V1\n";
const BUFFER: usize = 65536;

pub(crate) struct NativeActivity {
    entries: Arc<Mutex<Vec<AcquisitionLease>>>,
    lease: AcquisitionLease,
    root: RootRecord,
    _permit: OwnedSemaphorePermit,
}
impl NativeActivity {
    pub(super) fn matches(&self, lease: AcquisitionLease, root: RootRecord) -> bool {
        self.lease == lease && self.root == root
    }
}
impl Drop for NativeActivity {
    fn drop(&mut self) {
        if let Ok(mut entries) = self.entries.lock()
            && let Some(index) = entries.iter().position(|lease| *lease == self.lease)
        {
            entries.swap_remove(index);
        }
    }
}

struct Registration<'a>(&'a StoreOwner);
impl Drop for Registration<'_> {
    fn drop(&mut self) {
        self.0
            .content_registration()
            .store(false, Ordering::Release);
    }
}

/// Blocking local file adapter. Native guards borrow the installation owner.
///
/// Use an owned/scoped blocking context for file work; no native task is spawned.
/// Paths, mutable files and arbitrary producer callbacks are never exposed.
///
/// ```compile_fail
/// use std::num::NonZeroU16;
/// use taviolo_runtime::content::LocalContent;
/// use taviolo_runtime::persistence::{store::StoreOwner, acquisitions::AcquisitionLease};
/// async fn premature(owner: StoreOwner, lease: AcquisitionLease) {
///     let content=LocalContent::open(&owner,NonZeroU16::new(1).unwrap(),NonZeroU16::new(1).unwrap()).unwrap();
///     let mut writer=content.begin(lease).unwrap();
///     owner.shutdown().await.unwrap();
///     writer.append(0,b"late write").unwrap();
/// }
/// ```
pub struct LocalContent<'owner> {
    disk: DiskRoot,
    root: RootRecord,
    owner: &'owner StoreOwner,
    writers: Arc<Semaphore>,
    writer_capacity: NonZeroU16,
    activities: Arc<Mutex<Vec<AcquisitionLease>>>,
    readers: Arc<Semaphore>,
    _registration: Registration<'owner>,
}
impl<'owner> LocalContent<'owner> {
    pub(crate) fn writer_capacity(&self) -> u16 {
        self.writer_capacity.get()
    }
    pub(crate) fn store_client(&self) -> crate::persistence::store::StoreClient {
        self.owner.client()
    }
    /// Opens the explicit native capability under current installation ownership.
    ///
    /// # Errors
    /// Bounds, duplicate context, identity, filesystem and database failures are fixed categories.
    pub fn open(
        owner: &'owner StoreOwner,
        max_writers: NonZeroU16,
        max_readers: NonZeroU16,
    ) -> Result<Self, ContentError> {
        if max_writers.get() > 256 || max_readers.get() > 256 {
            return Err(ContentError::InvalidLimits);
        }
        owner
            .content_registration()
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| ContentError::Busy)?;
        let registration = Registration(owner);
        let ContentOutcome::Root(existing) =
            owner.client().content_blocking(ContentOperation::Root)?
        else {
            return Err(ContentError::Integrity);
        };
        let disk = DiskRoot::open(owner.content_root(), existing)?;
        let ContentOutcome::Root(Some(root)) = owner
            .client()
            .content_blocking(ContentOperation::BindRoot(disk.identity))?
        else {
            return Err(ContentError::Integrity);
        };
        Ok(Self {
            disk,
            root,
            owner,
            writers: Arc::new(Semaphore::new(max_writers.get() as usize)),
            writer_capacity: max_writers,
            activities: Arc::new(Mutex::new(Vec::new())),
            readers: Arc::new(Semaphore::new(max_readers.get() as usize)),
            _registration: registration,
        })
    }
    fn request(&self, operation: ContentOperation) -> Result<ContentOutcome, ContentError> {
        self.owner.client().content_blocking(operation)
    }
    /// Lists bounded immutable retirement metadata; no file presence is implied.
    ///
    /// # Errors
    /// Foreign/unknown cursors, corrupt records and changed roots are refused.
    pub fn retired_partials(
        &self,
        after: Option<super::RetiredStageId>,
        limit: NonZeroU8,
    ) -> Result<super::RetiredPartialBatch, ContentError> {
        self.disk.validate()?;
        match self.request(ContentOperation::RetiredPartials {
            root: self.root,
            after,
            limit,
        })? {
            ContentOutcome::RetiredPartials(batch) => Ok(batch),
            _ => Err(ContentError::Integrity),
        }
    }
    /// Cleans one explicitly selected retired stage through the existing native proof.
    /// A parsed selector is not permission; the archive and root are revalidated.
    ///
    /// # Errors
    /// Unknown/foreign IDs and unsafe, active, prepared or completed targets are refused.
    pub fn cleanup_retired_partial(
        &self,
        id: super::RetiredStageId,
    ) -> Result<PartialCleanup, ContentError> {
        self.disk.validate()?;
        let ContentOutcome::RetiredStage(plan) = self.request(ContentOperation::RetiredStage {
            root: self.root,
            id,
        })?
        else {
            return Err(ContentError::Integrity);
        };
        self.cleanup_partial(plan.lease)
    }
    /// Explicitly discards the archived streaming stage of a retired attempt.
    ///
    /// This trusted installation-owner capability needs no source key or user grant.
    /// Intent is committed before deletion; failures retain the charge for recovery.
    /// A replay never removes a file that reappeared after confirmation.
    ///
    /// # Errors
    /// Active/prepared/unretired attempts, unsafe entries, root changes and uncertain
    /// effects are not released. This observes namespace removal, not free disk space.
    pub fn cleanup_partial(&self, lease: AcquisitionLease) -> Result<PartialCleanup, ContentError> {
        self.cleanup_with_sync(lease, sync_directory)
    }
    fn cleanup_with_sync(
        &self,
        lease: AcquisitionLease,
        sync: impl FnOnce(&Path) -> Result<(), ContentError>,
    ) -> Result<PartialCleanup, ContentError> {
        let activity = self.activity(lease)?;
        self.disk.validate()?;
        let request = NativeCleanupRequest {
            lease,
            root: self.root,
            activity: Arc::clone(&activity),
        };
        let ContentOutcome::CleanupPlan(plan) =
            self.request(ContentOperation::BeginCleanup(request))?
        else {
            return Err(ContentError::Integrity);
        };
        self.remove_partial(plan.stage_id, plan.confirmed, sync)?;
        let proof = NativeCleanupProof {
            request: NativeCleanupRequest {
                lease,
                root: self.root,
                activity,
            },
            stage_id: plan.stage_id,
        };
        match self.request(ContentOperation::ConfirmCleanup(proof))? {
            ContentOutcome::Cleanup(value) => Ok(value),
            _ => Err(ContentError::Integrity),
        }
    }
    /// Resumes only previously committed explicit cleanup intents in a bounded batch.
    ///
    /// # Errors
    /// Root/store errors stop enumeration; individual failures retain charges and advance
    /// the exact (job, generation) cursor. Unrequested retained stages are untouched.
    pub fn recover_cleanups(
        &self,
        after: Option<AcquisitionLease>,
        limit: NonZeroU8,
    ) -> Result<PartialCleanupBatch, ContentError> {
        self.disk.validate()?;
        let ContentOutcome::Leases(leases) = self.request(ContentOperation::PendingCleanups {
            root: self.root,
            after,
            limit,
        })?
        else {
            return Err(ContentError::Integrity);
        };
        let mut batch = PartialCleanupBatch {
            cleaned: Vec::new(),
            blocked: Vec::new(),
            last_examined: None,
        };
        for lease in leases {
            batch.last_examined = Some(lease);
            match self.cleanup_partial(lease) {
                Ok(value) => batch.cleaned.push(value),
                Err(error) => batch.blocked.push(PartialCleanupFailure { lease, error }),
            }
        }
        Ok(batch)
    }
    fn remove_partial(
        &self,
        id: [u8; 16],
        confirmed: bool,
        sync: impl FnOnce(&Path) -> Result<(), ContentError>,
    ) -> Result<(), ContentError> {
        self.disk.validate()?;
        let path = self.disk.stage(id);
        match fs::symlink_metadata(&path) {
            Ok(_) if confirmed => return Err(ContentError::Integrity),
            Ok(metadata) => {
                if !metadata.is_file()
                    || metadata.file_type().is_symlink()
                    || metadata.permissions().readonly()
                {
                    return Err(ContentError::Integrity);
                }
                let file = open_regular(&path)?;
                regular(&file, true)?;
                named_file(&file, &path)?;
                // Windows handles deny delete sharing. Close our validated handle before
                // unlink; exclusive native activity and a protected root exclude internal
                // replacement. This is not a sandbox against hostile external root writers.
                drop(file);
                self.disk.validate()?;
                fs::remove_file(&path).map_err(ContentError::io)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(ContentError::io(error)),
        }
        sync(&self.disk.staging)?;
        self.disk.validate()?;
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(ContentError::io(error)),
            Ok(_) => Err(ContentError::Integrity),
        }
    }
    fn activity(&self, lease: AcquisitionLease) -> Result<Arc<NativeActivity>, ContentError> {
        let permit = Arc::clone(&self.writers)
            .try_acquire_owned()
            .map_err(|_| ContentError::Busy)?;
        let mut entries = self
            .activities
            .lock()
            .map_err(|_| ContentError::Unavailable)?;
        if entries.contains(&lease) {
            return Err(ContentError::Busy);
        }
        entries.push(lease);
        Ok(Arc::new(NativeActivity {
            entries: Arc::clone(&self.activities),
            lease,
            root: self.root,
            _permit: permit,
        }))
    }
    /// Retires one stopped native attempt while preserving and charging its streaming partial.
    ///
    /// Call after the owned acquisition has returned/joined. An active writer, sealed
    /// publication or same-attempt reconciliation excludes this operation. Other jobs continue.
    /// No file is removed, no range resume is attempted and no successful asset is invented.
    ///
    /// # Errors
    /// Prepared work, stale/conflicting requests, revoked retry permission or uncertain
    /// transactions remain retained. An exact replay returns the historical result.
    pub fn reconcile_partial(
        &self,
        lease: AcquisitionLease,
        disposition: PartialDisposition,
    ) -> Result<PartialReconciliation, ContentError> {
        if matches!(disposition,PartialDisposition::RetryAt{not_before} if not_before<0) {
            return Err(ContentError::InvalidLimits);
        }
        let activity = self.activity(lease)?;
        self.disk.validate()?;
        let proof = NativeStoppedProof {
            lease,
            root: self.root,
            disposition,
            activity,
        };
        match self.request(ContentOperation::RetirePartial(proof))? {
            ContentOutcome::Partial(value) => Ok(value),
            _ => Err(ContentError::Integrity),
        }
    }
    /// Reconciles a bounded cursor batch from prior store runs, preserving partials.
    ///
    /// # Errors
    /// Root/store failures stop enumeration; per-attempt failures are returned with a cursor.
    /// Current-run work and prepared results require their respective explicit paths.
    pub fn recover_partials(
        &self,
        after: Option<AcquisitionId>,
        limit: NonZeroU8,
        disposition: PartialDisposition,
    ) -> Result<PartialRecoveryBatch, ContentError> {
        if matches!(disposition,PartialDisposition::RetryAt{not_before} if not_before<0) {
            return Err(ContentError::InvalidLimits);
        }
        self.disk.validate()?;
        let ContentOutcome::Leases(leases) =
            self.request(ContentOperation::InterruptedPartials {
                root: self.root,
                after,
                limit,
            })?
        else {
            return Err(ContentError::Integrity);
        };
        let mut batch = PartialRecoveryBatch {
            reconciled: Vec::new(),
            blocked: Vec::new(),
            last_examined: None,
        };
        for lease in leases {
            let job = AcquisitionId::from_u64(lease.attempt().job.get() as u64)
                .map_err(|_| ContentError::Integrity)?;
            batch.last_examined = Some(job);
            match self.reconcile_partial(lease, disposition) {
                Ok(value) => batch.reconciled.push(value),
                Err(error) => batch.blocked.push(RecoveryFailure { job, error }),
            }
        }
        Ok(batch)
    }
    fn stage_outcome(&self, operation: ContentOperation) -> Result<StagePlan, ContentError> {
        let ContentOutcome::Stage(plan) = self.request(operation)? else {
            return Err(ContentError::Integrity);
        };
        if plan.root != self.root {
            return Err(ContentError::IdentityMismatch);
        }
        Ok(plan)
    }
    /// Commits a stage plan before creating a new private file for a current claim.
    ///
    /// # Errors
    /// No permit, stale/cancelled scope, existing partial file or failed I/O never truncates data.
    pub fn begin(&self, lease: AcquisitionLease) -> Result<StageWriter<'_, 'owner>, ContentError> {
        let permit = self.activity(lease)?;
        self.disk.validate()?;
        let plan = self.stage_outcome(ContentOperation::Begin(lease, self.root))?;
        let path = self.disk.stage(plan.id);
        let file = match file_options(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(ContentError::RecoveryRequired);
            }
            Err(error) => return Err(ContentError::io(error)),
        };
        regular(&file, false)?;
        sync_directory(&self.disk.staging)?;
        Ok(StageWriter {
            file: Some(file),
            local: self,
            plan,
            offset: 0,
            hasher: Sha256::new(),
            faulted: false,
            _permit: permit,
        })
    }
    /// Opens an immutable asset under current scoped catalogue authority.
    ///
    /// # Errors
    /// Missing/foreign data, denied grants, unsafe files and reader limits fail closed.
    pub fn open_asset(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        id: StoredAssetId,
        operator_permits: bool,
    ) -> Result<AssetReader<'_, 'owner>, ContentError> {
        let permit = Arc::clone(&self.readers)
            .try_acquire_owned()
            .map_err(|_| ContentError::Busy)?;
        self.disk.validate()?;
        let ContentOutcome::Asset(Some(asset)) = self.request(ContentOperation::Asset {
            principal,
            library,
            id,
            root: self.root,
            permits: operator_permits,
        })?
        else {
            return Err(ContentError::NotFound);
        };
        let file = open_regular(&self.disk.blob(asset.sha256))?;
        if file.metadata().map_err(ContentError::io)?.len() != asset.byte_length {
            return Err(ContentError::Integrity);
        }
        Ok(AssetReader {
            file,
            local: self,
            asset,
            principal,
            library,
            offset: 0,
            hasher: Sha256::new(),
            finished: false,
            faulted: false,
            _permit: permit,
        })
    }
    /// Reads and verifies actual stored bytes with fixed buffers, without network access.
    ///
    /// # Errors
    /// Reports current scope, file, size and checksum failures rather than claiming success.
    pub fn verify_asset(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        id: StoredAssetId,
        operator_permits: bool,
    ) -> Result<AssetVerification, ContentError> {
        let mut reader = self.open_asset(principal, library, id, operator_permits)?;
        let mut verified = false;
        while let Some(chunk) = reader.next_chunk()? {
            verified |= chunk.verified();
        }
        if !verified {
            return Err(ContentError::Integrity);
        }
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        if now < 0 {
            return Err(ContentError::Clock);
        }
        Ok(AssetVerification {
            asset: reader.asset,
            observed_at: now,
        })
    }
    /// Observes an original own-scope job's committed result after uncertain output.
    ///
    /// # Errors
    /// Requires current catalogue scope and consistent native metadata.
    pub fn acquisition_result(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        job: AcquisitionId,
        operator_permits: bool,
    ) -> Result<Option<StoredAsset>, ContentError> {
        let ContentOutcome::Asset(value) = self.request(ContentOperation::Result {
            principal,
            library,
            job,
            root: self.root,
            permits: operator_permits,
        })?
        else {
            return Err(ContentError::Integrity);
        };
        Ok(value)
    }
    /// Rechecks bounded prepared files before completing or replaying native results.
    ///
    /// Streaming partials are not resumed. Continue using `last_examined` past blocked rows.
    ///
    /// # Errors
    /// Root/database errors stop the batch; per-file failures remain explicit bounded records.
    pub fn recover_prepared(
        &self,
        after: Option<AcquisitionId>,
        limit: NonZeroU8,
    ) -> Result<RecoveryBatch, ContentError> {
        self.disk.validate()?;
        let ContentOutcome::Plans(plans) = self.request(ContentOperation::Recover {
            root: self.root,
            after,
            limit,
        })?
        else {
            return Err(ContentError::Integrity);
        };
        let mut batch = RecoveryBatch {
            completed: Vec::new(),
            blocked: Vec::new(),
            last_examined: None,
        };
        for plan in plans {
            batch.last_examined = Some(plan.record.id);
            let result = self.recover_one(plan);
            match result {
                Ok(asset) => batch.completed.push(asset),
                Err(error) => batch.blocked.push(RecoveryFailure {
                    job: plan.record.id,
                    error,
                }),
            }
        }
        Ok(batch)
    }
    fn recover_one(&self, plan: StagePlan) -> Result<StoredAsset, ContentError> {
        if plan.root != self.root || plan.phase != 1 {
            return Err(ContentError::Integrity);
        }
        let permit = self.activity(plan.lease)?;
        let digest = plan.digest.ok_or(ContentError::Integrity)?;
        let size = plan.byte_length.ok_or(ContentError::Integrity)?;
        let final_path = self.disk.blob(digest);
        let published = match fs::symlink_metadata(&final_path) {
            Ok(_) => {
                let mut file = open_regular(&final_path)?;
                verify_file(&mut file, digest, size)?;
                sync_directory(&self.disk.objects)?;
                PublishedStage {
                    file: Some(file),
                    local: self,
                    plan,
                    recovery: true,
                    _permit: permit,
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut file = open_regular(&self.disk.stage(plan.id))?;
                verify_file(&mut file, digest, size)?;
                SealedStage {
                    file,
                    local: self,
                    plan,
                    recovery: true,
                    _permit: permit,
                }
                .publish()?
            }
            Err(error) => return Err(ContentError::io(error)),
        };
        published.commit()
    }
}

/// One native writer. Its file closes before its physical permit is released.
pub struct StageWriter<'storage, 'owner> {
    file: Option<File>,
    local: &'storage LocalContent<'owner>,
    plan: StagePlan,
    offset: u64,
    hasher: Sha256,
    faulted: bool,
    _permit: Arc<NativeActivity>,
}
impl<'storage, 'owner> StageWriter<'storage, 'owner> {
    /// Appends a bounded chunk or checks an already-written exact byte replay.
    ///
    /// # Errors
    /// Invalid offsets/limits do not write. Partial I/O faults preserve the file and disable sealing.
    pub fn append(&mut self, expected_offset: u64, bytes: &[u8]) -> Result<u64, ContentError> {
        self.append_with(expected_offset, bytes, |file, bytes| file.write_all(bytes))
    }
    fn append_with(
        &mut self,
        expected_offset: u64,
        bytes: &[u8],
        write: impl FnOnce(&mut File, &[u8]) -> std::io::Result<()>,
    ) -> Result<u64, ContentError> {
        if self.faulted {
            return Err(ContentError::RecoveryRequired);
        }
        if bytes.is_empty() || bytes.len() > MAX_CHUNK {
            return Err(ContentError::InvalidChunk);
        }
        let end = expected_offset
            .checked_add(bytes.len() as u64)
            .ok_or(ContentError::TooLarge)?;
        if end > self.plan.record.max_bytes {
            return Err(ContentError::TooLarge);
        }
        self.local.disk.validate()?;
        if let Err(error) = self
            .local
            .stage_outcome(ContentOperation::CheckWrite(self.plan.id, self.plan.lease))
        {
            self.faulted = true;
            return Err(error);
        }
        let file = self.file.as_mut().ok_or(ContentError::RecoveryRequired)?;
        named_file(file, &self.local.disk.stage(self.plan.id))?;
        if file.metadata().map_err(ContentError::io)?.len() != self.offset {
            self.faulted = true;
            return Err(ContentError::Integrity);
        }
        if expected_offset < self.offset {
            if end > self.offset {
                return Err(ContentError::OffsetConflict);
            }
            let mut actual = vec![0; bytes.len()];
            let replay = (|| -> std::io::Result<()> {
                file.seek(SeekFrom::Start(expected_offset))?;
                file.read_exact(&mut actual)?;
                file.seek(SeekFrom::Start(self.offset))?;
                Ok(())
            })();
            if let Err(error) = replay {
                self.faulted = true;
                return Err(ContentError::io(error));
            }
            if actual != bytes {
                return Err(ContentError::OffsetConflict);
            }
            return Ok(end);
        }
        if expected_offset != self.offset {
            return Err(ContentError::OffsetConflict);
        }
        if let Err(error) = write(file, bytes) {
            self.faulted = true;
            return Err(ContentError::io(error));
        }
        self.hasher.update(bytes);
        self.offset = end;
        Ok(end)
    }
    /// Stops ingestion, syncs and verifies actual file bytes, then commits a finalization witness.
    ///
    /// # Errors
    /// Faulted/changed files or uncertain metadata never become successful assets.
    pub fn seal(self) -> Result<SealedStage<'storage, 'owner>, ContentError> {
        self.seal_with(File::sync_all)
    }
    fn seal_with(
        mut self,
        sync: impl FnOnce(&File) -> std::io::Result<()>,
    ) -> Result<SealedStage<'storage, 'owner>, ContentError> {
        if self.faulted {
            return Err(ContentError::RecoveryRequired);
        }
        self.local.disk.validate()?;
        sync(self.file.as_ref().ok_or(ContentError::RecoveryRequired)?)
            .map_err(ContentError::io)?;
        let digest: [u8; 32] = self.hasher.clone().finalize().into();
        drop(self.file.take());
        let mut file = open_regular(&self.local.disk.stage(self.plan.id))?;
        verify_file(&mut file, digest, self.offset)?;
        let plan = self.local.stage_outcome(ContentOperation::Prepare(
            self.plan.id,
            self.plan.lease,
            digest,
            self.offset,
        ))?;
        Ok(SealedStage {
            file,
            local: self.local,
            plan,
            recovery: false,
            _permit: self._permit,
        })
    }
}
/// Stopped, readback-verified stage with an acknowledged durable finalization plan.
pub struct SealedStage<'storage, 'owner> {
    file: File,
    local: &'storage LocalContent<'owner>,
    plan: StagePlan,
    recovery: bool,
    _permit: Arc<NativeActivity>,
}
impl<'storage, 'owner> SealedStage<'storage, 'owner> {
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        self.plan.digest.expect("sealed stage digest")
    }
    /// Publishes new-only or verifies an existing equal blob; never overwrites it.
    ///
    /// # Errors
    /// Unsafe, changed, incompatible or unsupported filesystem state remains recoverable.
    pub fn publish(self) -> Result<PublishedStage<'storage, 'owner>, ContentError> {
        self.local.disk.validate()?;
        let digest = self.plan.digest.ok_or(ContentError::Integrity)?;
        let size = self.plan.byte_length.ok_or(ContentError::Integrity)?;
        let stage = self.local.disk.stage(self.plan.id);
        let final_path = self.local.disk.blob(digest);
        named_file(&self.file, &stage)?;
        let created = match fs::hard_link(&stage, &final_path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(error) => return Err(ContentError::io(error)),
        };
        let mut file = open_regular(&final_path)?;
        if created {
            same_file(&self.file, &file)?;
        } else {
            verify_file(&mut file, digest, size)?;
        }
        if file.metadata().map_err(ContentError::io)?.len() != size {
            return Err(ContentError::Integrity);
        }
        sync_directory(&self.local.disk.objects)?;
        Ok(PublishedStage {
            file: Some(file),
            local: self.local,
            plan: self.plan,
            recovery: self.recovery,
            _permit: self._permit,
        })
    }
}
/// Published immutable bytes held through the result transaction acknowledgement.
pub struct PublishedStage<'storage, 'owner> {
    file: Option<File>,
    local: &'storage LocalContent<'owner>,
    plan: StagePlan,
    recovery: bool,
    _permit: Arc<NativeActivity>,
}
impl PublishedStage<'_, '_> {
    /// Commits a verified result once and retires the exact durable reservation.
    ///
    /// # Errors
    /// Unknown output can follow commit; inspect the original job or recover prepared state.
    pub fn commit(mut self) -> Result<StoredAsset, ContentError> {
        self.local.disk.validate()?;
        let path = self
            .local
            .disk
            .blob(self.plan.digest.ok_or(ContentError::Integrity)?);
        named_file(self.file.as_ref().ok_or(ContentError::Integrity)?, &path)?;
        let proof = NativeProof {
            plan: self.plan,
            recovery: self.recovery,
        };
        let ContentOutcome::Asset(Some(asset)) =
            self.local.request(ContentOperation::Complete(proof))?
        else {
            return Err(ContentError::Integrity);
        };
        drop(self.file.take());
        // Only this plan's private alias, after known commit. A failed cleanup
        // leaves an alias; it never removes the published original.
        let _ = fs::remove_file(self.local.disk.stage(self.plan.id));
        Ok(asset)
    }
}

/// Read-only scoped native stream. Final verification applies to bytes actually read.
pub struct AssetReader<'storage, 'owner> {
    file: File,
    local: &'storage LocalContent<'owner>,
    asset: StoredAsset,
    principal: PrincipalId,
    library: LibraryId,
    offset: u64,
    hasher: Sha256,
    finished: bool,
    faulted: bool,
    _permit: OwnedSemaphorePermit,
}
impl AssetReader<'_, '_> {
    /// Reads at most256KiB. Earlier chunks remain unverified until the final one.
    ///
    /// # Errors
    /// Rechecks current grant, file identity, length and final digest; corruption is never success.
    pub fn next_chunk(&mut self) -> Result<Option<AssetChunk>, ContentError> {
        if self.faulted {
            return Err(ContentError::Integrity);
        }
        if self.finished {
            return Ok(None);
        }
        self.local.disk.validate()?;
        let ContentOutcome::Asset(Some(current)) = self.local.request(ContentOperation::Asset {
            principal: self.principal,
            library: self.library,
            id: self.asset.id,
            root: self.local.root,
            permits: true,
        })?
        else {
            return Err(ContentError::NotFound);
        };
        if current != self.asset {
            return Err(ContentError::Integrity);
        }
        named_file(&self.file, &self.local.disk.blob(self.asset.sha256))?;
        if self.file.metadata().map_err(ContentError::io)?.len() != self.asset.byte_length {
            self.faulted = true;
            return Err(ContentError::Integrity);
        }
        let remaining = self
            .asset
            .byte_length
            .checked_sub(self.offset)
            .ok_or(ContentError::Integrity)?;
        let length = remaining.min(MAX_CHUNK as u64) as usize;
        let mut bytes = vec![0; length];
        let offset = self.offset;
        if self.file.read_exact(&mut bytes).is_err() {
            self.faulted = true;
            return Err(ContentError::Integrity);
        }
        self.hasher.update(&bytes);
        self.offset += length as u64;
        if self.offset == self.asset.byte_length {
            let mut extra = [0];
            let digest: [u8; 32] = self.hasher.clone().finalize().into();
            if self.file.read(&mut extra).map_err(ContentError::io)? != 0
                || digest != self.asset.sha256
            {
                self.faulted = true;
                return Err(ContentError::Integrity);
            }
            self.finished = true;
        }
        Ok(Some(AssetChunk {
            bytes,
            offset,
            verified: self.finished,
        }))
    }
}

struct DiskRoot {
    marker: File,
    directory: PathBuf,
    staging: PathBuf,
    objects: PathBuf,
    identity: [u8; 16],
}
impl DiskRoot {
    fn open(state: &Path, registered: Option<RootRecord>) -> Result<Self, ContentError> {
        Self::open_with_sync(state, registered, File::sync_all)
    }
    fn open_with_sync(
        state: &Path,
        registered: Option<RootRecord>,
        sync: impl Fn(&File) -> std::io::Result<()>,
    ) -> Result<Self, ContentError> {
        let directory = state.join("content-v1");
        if registered.is_some() {
            check_directory(&directory)?;
        } else {
            create_directory(&directory)?;
            sync_directory(state)?;
        }
        let staging = directory.join("staging");
        let objects = directory.join("objects");
        if registered.is_some() {
            check_directory(&staging)?;
            check_directory(&objects)?;
        } else {
            create_directory(&staging)?;
            create_directory(&objects)?;
        }
        let path = directory.join("identity");
        if registered.is_none() {
            if fs::read_dir(&staging)
                .map_err(ContentError::io)?
                .next()
                .is_some()
                || fs::read_dir(&objects)
                    .map_err(ContentError::io)?
                    .next()
                    .is_some()
            {
                return Err(ContentError::IdentityMismatch);
            }
            match file_options(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    regular(&file, true)?;
                    let mut identity = [0; 16];
                    orion::util::secure_rand_bytes(&mut identity)
                        .map_err(|_| ContentError::Filesystem)?;
                    if identity == [0; 16] {
                        return Err(ContentError::IdentityMismatch);
                    }
                    file.write_all(MAGIC).map_err(ContentError::io)?;
                    file.write_all(&identity).map_err(ContentError::io)?;
                    sync(&file).map_err(ContentError::io)?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let mut file = file_options(true).open(&path).map_err(ContentError::io)?;
                    read_identity(&mut file)?;
                    sync(&file).map_err(ContentError::io)?;
                }
                Err(error) => return Err(ContentError::io(error)),
            }
            sync_directory(&directory)?;
        }
        let mut marker = open_regular(&path).map_err(|_| ContentError::IdentityMismatch)?;
        let identity = read_identity(&mut marker)?;
        if registered.is_some_and(|record| record.identity != identity) {
            return Err(ContentError::IdentityMismatch);
        }
        Ok(Self {
            marker,
            directory,
            staging,
            objects,
            identity,
        })
    }
    fn validate(&self) -> Result<(), ContentError> {
        check_directory(&self.directory)?;
        check_directory(&self.staging)?;
        check_directory(&self.objects)?;
        let path = self.directory.join("identity");
        let mut marker = open_regular(&path).map_err(|_| ContentError::IdentityMismatch)?;
        same_file(&self.marker, &marker)?;
        if read_identity(&mut marker)? != self.identity {
            return Err(ContentError::IdentityMismatch);
        }
        Ok(())
    }
    fn stage(&self, id: [u8; 16]) -> PathBuf {
        self.staging.join(format!("{}.part", hex(&id)))
    }
    fn blob(&self, digest: [u8; 32]) -> PathBuf {
        self.objects.join(hex(&digest))
    }
}
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}
fn file_options(write: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(write);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x0020_0000);
    }
    options
}
fn regular(file: &File, identity: bool) -> Result<(), ContentError> {
    let metadata = file.metadata().map_err(ContentError::io)?;
    if !metadata.is_file() {
        return Err(ContentError::Integrity);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.permissions().mode() & 0o077 != 0 || (identity && metadata.nlink() != 1) {
            return Err(ContentError::Integrity);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(ContentError::Integrity);
        }
        let _ = identity;
    }
    Ok(())
}
fn open_regular(path: &Path) -> Result<File, ContentError> {
    let file = file_options(false).open(path).map_err(ContentError::io)?;
    regular(&file, false)?;
    Ok(file)
}
fn same_file(a: &File, b: &File) -> Result<(), ContentError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let a = a.metadata().map_err(ContentError::io)?;
        let b = b.metadata().map_err(ContentError::io)?;
        if a.dev() != b.dev() || a.ino() != b.ino() {
            return Err(ContentError::Integrity);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
    }
    Ok(())
}
fn named_file(file: &File, path: &Path) -> Result<(), ContentError> {
    regular(file, false)?;
    let metadata = fs::symlink_metadata(path).map_err(ContentError::io)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(ContentError::Integrity);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(ContentError::Integrity);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let held = file.metadata().map_err(ContentError::io)?;
        if held.dev() != metadata.dev() || held.ino() != metadata.ino() {
            return Err(ContentError::Integrity);
        }
    }
    Ok(())
}
fn read_identity(file: &mut File) -> Result<[u8; 16], ContentError> {
    regular(file, true)?;
    if file.metadata().map_err(ContentError::io)?.len() != (MAGIC.len() + 16) as u64 {
        return Err(ContentError::IdentityMismatch);
    }
    file.seek(SeekFrom::Start(0)).map_err(ContentError::io)?;
    let mut bytes = vec![0; MAGIC.len() + 16];
    file.read_exact(&mut bytes).map_err(ContentError::io)?;
    if &bytes[..MAGIC.len()] != MAGIC {
        return Err(ContentError::IdentityMismatch);
    }
    let identity: [u8; 16] = bytes[MAGIC.len()..]
        .try_into()
        .map_err(|_| ContentError::IdentityMismatch)?;
    if identity == [0; 16] {
        return Err(ContentError::IdentityMismatch);
    }
    Ok(identity)
}
fn create_directory(path: &Path) -> Result<(), ContentError> {
    #[cfg(unix)]
    let mut builder = fs::DirBuilder::new();
    #[cfg(not(unix))]
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(ContentError::io(error)),
    }
    check_directory(path)
}
fn check_directory(path: &Path) -> Result<(), ContentError> {
    let metadata = fs::symlink_metadata(path).map_err(ContentError::io)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(ContentError::IdentityMismatch);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(ContentError::IdentityMismatch);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(ContentError::IdentityMismatch);
        }
    }
    Ok(())
}
fn sync_directory(path: &Path) -> Result<(), ContentError> {
    #[cfg(unix)]
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(ContentError::io)?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
fn verify_file(file: &mut File, digest: [u8; 32], size: u64) -> Result<(), ContentError> {
    regular(file, false)?;
    if file.metadata().map_err(ContentError::io)?.len() != size {
        return Err(ContentError::Integrity);
    }
    file.seek(SeekFrom::Start(0)).map_err(ContentError::io)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; BUFFER];
    let mut remaining = size;
    while remaining > 0 {
        let length = remaining.min(BUFFER as u64) as usize;
        file.read_exact(&mut buffer[..length])
            .map_err(|_| ContentError::Integrity)?;
        hasher.update(&buffer[..length]);
        remaining -= length as u64;
    }
    let mut extra = [0];
    let actual: [u8; 32] = hasher.finalize().into();
    if file.read(&mut extra).map_err(ContentError::io)? != 0 || actual != digest {
        return Err(ContentError::Integrity);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{
        StateAuthority,
        acquisitions::{AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest, SourceUri},
        local_authority::{ProvisioningKey, provision_local_scope},
    };
    use std::num::NonZeroU32;
    use taviolo_core::security::Action;

    fn cleanup_request(
        content: &LocalContent<'_>,
        lease: AcquisitionLease,
        activity: Arc<NativeActivity>,
    ) -> NativeCleanupRequest {
        NativeCleanupRequest {
            lease,
            root: content.root,
            activity,
        }
    }
    #[test]
    fn native_cleanup_proof_binds_exact_activity_root_and_archived_stage() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(2).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        drop(content.begin(claim.lease).unwrap());
        content
            .reconcile_partial(claim.lease, PartialDisposition::Fail)
            .unwrap();
        let activity = content.activity(claim.lease).unwrap();
        let mut request = cleanup_request(&content, claim.lease, Arc::clone(&activity));
        request.root.identity[0] ^= 1;
        assert!(matches!(
            content.request(ContentOperation::BeginCleanup(request)),
            Err(ContentError::Integrity)
        ));
        let ContentOutcome::CleanupPlan(plan) = content
            .request(ContentOperation::BeginCleanup(cleanup_request(
                &content,
                claim.lease,
                Arc::clone(&activity),
            )))
            .unwrap()
        else {
            panic!()
        };
        let mut wrong = plan.stage_id;
        wrong[0] ^= 1;
        assert!(matches!(
            content.request(ContentOperation::ConfirmCleanup(NativeCleanupProof {
                request: cleanup_request(&content, claim.lease, Arc::clone(&activity)),
                stage_id: wrong
            })),
            Err(ContentError::Integrity)
        ));
        assert!(content.disk.stage(plan.stage_id).exists());
        assert!(matches!(
            content.cleanup_partial(claim.lease),
            Err(ContentError::Busy)
        ));
        drop(activity);
        content.cleanup_partial(claim.lease).unwrap();
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
    #[test]
    fn abandoned_cleanup_confirmation_drains_before_shutdown_and_releases_once() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        drop(content.begin(claim.lease).unwrap());
        content
            .reconcile_partial(claim.lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap();
        let activity = content.activity(claim.lease).unwrap();
        let ContentOutcome::CleanupPlan(plan) = content
            .request(ContentOperation::BeginCleanup(cleanup_request(
                &content,
                claim.lease,
                Arc::clone(&activity),
            )))
            .unwrap()
        else {
            panic!()
        };
        content
            .remove_partial(plan.stage_id, false, sync_directory)
            .unwrap();
        owner
            .client()
            .content_without_reply(ContentOperation::ConfirmCleanup(NativeCleanupProof {
                request: cleanup_request(&content, claim.lease, activity),
                stage_id: plan.stage_id,
            }))
            .unwrap();
        drop(content);
        block_on(owner.shutdown()).unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        assert_eq!(
            content
                .cleanup_partial(claim.lease)
                .unwrap()
                .released_reservation_bytes,
            100
        );
        assert!(
            content
                .recover_cleanups(None, NonZeroU8::new(1).unwrap())
                .unwrap()
                .last_examined
                .is_none()
        );
        let next = block_on(owner.client().claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
            NonZeroU16::new(600).unwrap(),
        ))
        .unwrap()
        .unwrap();
        assert_eq!(next.record.snapshot.attempts, 2);
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
    #[test]
    fn failed_cleanup_directory_sync_retains_the_charge_until_recovery() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        drop(content.begin(claim.lease).unwrap());
        content
            .reconcile_partial(claim.lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap();
        assert_eq!(
            content.cleanup_with_sync(claim.lease, |_| Err(ContentError::StorageFull)),
            Err(ContentError::StorageFull)
        );
        assert_eq!(
            fs::read_dir(root.path().join("content-v1/staging"))
                .unwrap()
                .count(),
            0
        );
        let capacity = AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap();
        let duration = NonZeroU16::new(600).unwrap();
        assert!(
            block_on(
                owner
                    .client()
                    .claim_http_acquisition(true, capacity, duration)
            )
            .unwrap()
            .is_none()
        );
        assert_eq!(
            content
                .recover_cleanups(None, NonZeroU8::new(1).unwrap())
                .unwrap()
                .cleaned
                .len(),
            1
        );
        assert!(
            block_on(
                owner
                    .client()
                    .claim_http_acquisition(true, capacity, duration)
            )
            .unwrap()
            .is_some()
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
    fn publish_cleanup_checkpoint(root: &Path, phase: &str, after_open: impl FnOnce()) {
        use std::io::Write;
        // This marker is fixture IPC, after the native durable checkpoint.
        // Publish its name only after the complete phase bytes are closed.
        let pending = root.join("checkpoint.pending");
        let mut checkpoint = fs::File::create(&pending).unwrap();
        after_open();
        checkpoint.write_all(phase.as_bytes()).unwrap();
        drop(checkpoint);
        fs::rename(pending, root.join("checkpoint")).unwrap();
    }
    #[test]
    fn cleanup_checkpoint_is_published_only_after_complete_phase_bytes_are_closed() {
        let root = tempfile::tempdir().unwrap();
        publish_cleanup_checkpoint(root.path(), "intent", || {
            assert!(
                !root.path().join("checkpoint").exists(),
                "the parent must not observe a checkpoint before its phase is complete"
            );
        });
        assert_eq!(
            fs::read_to_string(root.path().join("checkpoint")).unwrap(),
            "intent"
        );
        assert!(!root.path().join("checkpoint.pending").exists());
    }
    #[test]
    fn cleanup_child_checkpoint() {
        let Some(root) = std::env::var_os("TAVIOLO_CLEANUP_TEST_ROOT") else {
            return;
        };
        let root = PathBuf::from(root);
        let phase = std::env::var("TAVIOLO_CLEANUP_TEST_PHASE").unwrap();
        let (owner, claim) = setup(&root);
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        writer.append(0, b"kill checkpoint").unwrap();
        drop(writer);
        content
            .reconcile_partial(claim.lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap();
        if phase != "retired" {
            let activity = content.activity(claim.lease).unwrap();
            let ContentOutcome::CleanupPlan(plan) = content
                .request(ContentOperation::BeginCleanup(cleanup_request(
                    &content,
                    claim.lease,
                    Arc::clone(&activity),
                )))
                .unwrap()
            else {
                panic!()
            };
            if phase != "intent" {
                content
                    .remove_partial(plan.stage_id, false, sync_directory)
                    .unwrap();
            }
            if phase == "confirmed" {
                content
                    .request(ContentOperation::ConfirmCleanup(NativeCleanupProof {
                        request: cleanup_request(&content, claim.lease, activity),
                        stage_id: plan.stage_id,
                    }))
                    .unwrap();
            }
        }
        publish_cleanup_checkpoint(&root, &phase, || {});
        loop {
            std::thread::park();
        }
    }
    #[test]
    fn actual_process_kill_recovers_cleanup_at_each_durable_boundary() {
        use std::process::{Child, Command, Stdio};
        use std::time::{Duration, Instant};
        use wait_timeout::ChildExt;
        struct OwnedChild(Child);
        impl Drop for OwnedChild {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        for phase in ["retired", "intent", "removed", "confirmed"] {
            let root = tempfile::tempdir().unwrap();
            let mut child = OwnedChild(
                Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "content::files::tests::cleanup_child_checkpoint",
                        "--nocapture",
                    ])
                    .env("TAVIOLO_CLEANUP_TEST_ROOT", root.path())
                    .env("TAVIOLO_CLEANUP_TEST_PHASE", phase)
                    .stdout(Stdio::null())
                    .stderr(Stdio::inherit())
                    .spawn()
                    .unwrap(),
            );
            // Native checkpoint setup exceeded 30s on Windows CI while the child remained alive.
            // This bounds fixture preparation; kill acknowledgement and recovery checks stay fixed.
            let checkpoint_seconds = if cfg!(windows) { 60 } else { 30 };
            let deadline = Instant::now() + Duration::from_secs(checkpoint_seconds);
            while !root.path().join("checkpoint").exists() {
                assert!(
                    Instant::now() < deadline,
                    "cleanup child checkpoint timed out: {phase}"
                );
                assert!(
                    child.0.try_wait().unwrap().is_none(),
                    "cleanup child exited before checkpoint"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(
                fs::read_to_string(root.path().join("checkpoint")).unwrap(),
                phase
            );
            child.0.kill().unwrap();
            assert!(
                child
                    .0
                    .wait_timeout(Duration::from_secs(30))
                    .unwrap()
                    .is_some()
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            let content = LocalContent::open(
                &owner,
                NonZeroU16::new(1).unwrap(),
                NonZeroU16::new(1).unwrap(),
            )
            .unwrap();
            let batch = content
                .recover_cleanups(None, NonZeroU8::new(1).unwrap())
                .unwrap();
            assert!(batch.blocked.is_empty());
            assert_eq!(
                batch.cleaned.len(),
                usize::from(phase == "intent" || phase == "removed")
            );
            let present = fs::read_dir(root.path().join("content-v1/staging"))
                .unwrap()
                .count();
            assert_eq!(present, usize::from(phase == "retired"));
            let next = block_on(owner.client().claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
                NonZeroU16::new(600).unwrap(),
            ))
            .unwrap();
            assert_eq!(next.is_some(), phase != "retired");
            drop(content);
            block_on(owner.shutdown()).unwrap();
        }
    }
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }
    fn setup(
        root: &Path,
    ) -> (
        StoreOwner,
        crate::persistence::acquisitions::AcquisitionClaim,
    ) {
        let scope =
            provision_local_scope(root, &ProvisioningKey::parse("native-fault").unwrap()).unwrap();
        let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
        let claim = block_on(async {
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
                    &AcquisitionKey::parse("native-fault").unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/native-fault".into())
                            .unwrap(),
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
                    AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
                    NonZeroU16::new(600).unwrap(),
                )
                .await
                .unwrap()
                .unwrap()
        });
        (owner, claim)
    }
    #[test]
    fn abandoned_native_result_is_drained_before_acknowledged_shutdown() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        writer.append(0, b"abandoned result fixture").unwrap();
        let published = writer.seal().unwrap().publish().unwrap();
        let plan = published.plan;
        owner
            .client()
            .content_without_reply(ContentOperation::Complete(NativeProof {
                plan,
                recovery: false,
            }))
            .unwrap();
        drop(published);
        drop(content);
        block_on(owner.shutdown()).unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let asset = content
            .acquisition_result(
                claim.record.principal,
                claim.record.library,
                claim.record.id,
                true,
            )
            .unwrap()
            .expect("accepted completion survived abandoned reply");
        assert_eq!(
            content
                .verify_asset(claim.record.principal, claim.record.library, asset.id, true,)
                .unwrap()
                .asset,
            asset
        );
        assert!(
            content
                .recover_prepared(None, NonZeroU8::new(1).unwrap())
                .unwrap()
                .completed
                .is_empty()
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }

    #[test]
    fn abandoned_partial_retirement_keeps_its_charge_and_historical_receipt() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        writer.append(0, b"retained").unwrap();
        drop(writer);
        let activity = content.activity(claim.lease).unwrap();
        owner
            .client()
            .content_without_reply(ContentOperation::RetirePartial(NativeStoppedProof {
                lease: claim.lease,
                root: content.root,
                disposition: PartialDisposition::RetryAt { not_before: 0 },
                activity,
            }))
            .unwrap();
        drop(content);
        block_on(owner.shutdown()).unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let result = content
            .reconcile_partial(claim.lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap();
        assert_eq!(result.retained_reservation_bytes, 100);
        assert_eq!(
            result.record.snapshot.state,
            taviolo_core::jobs::JobState::Ready { not_before: 0 }
        );
        assert!(
            block_on(owner.client().claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
                NonZeroU16::new(600).unwrap()
            ))
            .unwrap()
            .is_none()
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }

    #[test]
    fn stopped_native_proof_rejects_an_unrelated_activity_or_storage_identity() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut other = claim.lease.attempt();
        other.generation = NonZeroU32::new(2).unwrap();
        let other =
            AcquisitionLease::for_migration_fixture(other, std::num::NonZeroU128::new(99).unwrap());
        let activity = content.activity(other).unwrap();
        assert!(matches!(
            content.request(ContentOperation::RetirePartial(NativeStoppedProof {
                lease: claim.lease,
                root: content.root,
                disposition: PartialDisposition::Fail,
                activity
            })),
            Err(ContentError::Integrity)
        ));
        let activity = content.activity(claim.lease).unwrap();
        let mut wrong = content.root;
        wrong.identity[0] ^= 1;
        assert!(matches!(
            content.request(ContentOperation::RetirePartial(NativeStoppedProof {
                lease: claim.lease,
                root: wrong,
                disposition: PartialDisposition::Fail,
                activity
            })),
            Err(ContentError::Integrity)
        ));
        assert_eq!(
            content.reconcile_partial(other, PartialDisposition::Fail),
            Err(ContentError::StaleAttempt)
        );
        let writer = content.begin(claim.lease).unwrap();
        drop(writer);
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
    #[test]
    fn actual_partial_write_error_faults_the_writer_without_creating_an_asset() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        let path = content.disk.stage(writer.plan.id);
        assert_eq!(
            writer.append_with(0, b"payload", |file, bytes| {
                file.write_all(&bytes[..3])?;
                Err(std::io::ErrorKind::StorageFull.into())
            }),
            Err(ContentError::StorageFull)
        );
        assert_eq!(
            writer.append(0, b"retry"),
            Err(ContentError::RecoveryRequired)
        );
        assert!(matches!(writer.seal(), Err(ContentError::RecoveryRequired)));
        assert_eq!(fs::read(path).unwrap(), b"pay");
        assert!(
            content
                .acquisition_result(
                    claim.record.principal,
                    claim.record.library,
                    claim.record.id,
                    true
                )
                .unwrap()
                .is_none()
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
    #[test]
    fn sync_failure_preserves_bytes_without_prepared_or_successful_result() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        writer.append(0, b"unsynced fixture").unwrap();
        let path = content.disk.stage(writer.plan.id);
        assert!(matches!(
            writer.seal_with(|_| Err(std::io::ErrorKind::StorageFull.into())),
            Err(ContentError::StorageFull)
        ));
        assert_eq!(fs::read(path).unwrap(), b"unsynced fixture");
        assert!(
            content
                .recover_prepared(None, NonZeroU8::new(1).unwrap())
                .unwrap()
                .completed
                .is_empty()
        );
        assert!(
            content
                .acquisition_result(
                    claim.record.principal,
                    claim.record.library,
                    claim.record.id,
                    true
                )
                .unwrap()
                .is_none()
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
    #[test]
    fn valid_orphan_identity_must_sync_again_before_registration() {
        let root = tempfile::tempdir().unwrap();
        let _guard = StateAuthority::try_acquire(root.path()).unwrap();
        assert!(matches!(
            DiskRoot::open_with_sync(root.path(), None, |_| Err(
                std::io::ErrorKind::StorageFull.into()
            )),
            Err(ContentError::StorageFull)
        ));
        let path = root.path().join("content-v1/identity");
        let original = fs::read(&path).unwrap();
        assert!(matches!(
            DiskRoot::open_with_sync(root.path(), None, |_| Err(
                std::io::ErrorKind::StorageFull.into()
            )),
            Err(ContentError::StorageFull)
        ));
        assert_eq!(fs::read(&path).unwrap(), original);
        drop(DiskRoot::open(root.path(), None).unwrap());
        assert_eq!(fs::read(path).unwrap(), original);
    }
    #[test]
    fn verified_result_rejects_each_wrong_context_and_replays_the_same_asset() {
        let root = tempfile::tempdir().unwrap();
        let (owner, claim) = setup(root.path());
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        writer.append(0, b"bound proof fixture").unwrap();
        let published = writer.seal().unwrap().publish().unwrap();
        let plan = published.plan;
        let other_root = tempfile::tempdir().unwrap();
        let (other_owner, other_claim) = setup(other_root.path());
        let mut foreign = plan;
        foreign.lease = other_claim.lease;
        let mut storage = plan;
        storage.root.identity[0] ^= 1;
        let mut size = plan;
        size.byte_length = Some(plan.byte_length.unwrap() + 1);
        let mut digest = plan;
        digest.digest.as_mut().unwrap()[0] ^= 1;
        for invalid in [foreign, storage, size, digest] {
            assert!(matches!(
                content.request(ContentOperation::Complete(NativeProof {
                    plan: invalid,
                    recovery: false
                })),
                Err(ContentError::Integrity)
            ));
        }
        let asset = published.commit().unwrap();
        let ContentOutcome::Asset(Some(replayed)) = content
            .request(ContentOperation::Complete(NativeProof {
                plan,
                recovery: false,
            }))
            .unwrap()
        else {
            panic!("expected exact result replay")
        };
        assert_eq!(asset, replayed);
        drop(content);
        block_on(owner.shutdown()).unwrap();
        block_on(other_owner.shutdown()).unwrap();
    }
}
