//! Durable local HTTP leases. Expiration retains both work and reservations.

use super::{
    AcquisitionError, AcquisitionId, AcquisitionOperation, AcquisitionOutcome, AcquisitionRecord,
    SelectionPressure, SourceHost, SourceRuntime, SourceUri, authorize, load_record, load_source,
    random_identity, read_state,
};
use sqlx::SqliteConnection;
use std::num::{NonZeroU16, NonZeroU128};
use taviolo_core::jobs::{AttemptKey, Job, JobState};
use taviolo_core::security::{LibraryId, PrincipalId};

/// Trusted operator ceilings for concurrent attempts and their maximum bytes.
/// Reservations are accounting, not enforced OS quotas or free-disk evidence.
#[derive(Clone, Copy, Debug)]
pub struct AcquisitionCapacity {
    count: NonZeroU16,
    bytes: i64,
}
impl AcquisitionCapacity {
    /// # Errors
    /// Rejects zero or unrepresentable aggregate byte limits.
    pub fn new(count: NonZeroU16, max_bytes: u64) -> Result<Self, AcquisitionError> {
        let bytes = i64::try_from(max_bytes)
            .ok()
            .filter(|value| *value > 0)
            .ok_or(AcquisitionError::InvalidLimits)?;
        Ok(Self { count, bytes })
    }
}

/// Exact internal attempt and store-run fence, never a remote credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcquisitionLease {
    pub(super) attempt: AttemptKey,
    pub(super) owner: NonZeroU128,
}
impl AcquisitionLease {
    #[cfg(test)]
    pub(crate) fn for_migration_fixture(attempt: AttemptKey, owner: NonZeroU128) -> Self {
        Self { attempt, owner }
    }
    #[must_use]
    pub fn attempt(self) -> AttemptKey {
        self.attempt
    }
}

/// Source handoff after a committed claim. No physical executor is started.
#[derive(Debug)]
pub struct AcquisitionClaim {
    pub record: AcquisitionRecord,
    pub lease: AcquisitionLease,
    pub lease_until: i64,
    pub source: SourceUri,
}

/// Current cancellation/reconciliation state; not proof that execution stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcquisitionLeaseStatus {
    pub record: AcquisitionRecord,
    pub lease_until: i64,
}

impl SourceRuntime<'_> {
    pub(super) fn run(&mut self) -> Result<NonZeroU128, AcquisitionError> {
        if let Some(run) = self.run {
            return Ok(run);
        }
        let run = NonZeroU128::new(u128::from_be_bytes(random_identity()?))
            .ok_or(AcquisitionError::Storage)?;
        self.run = Some(run);
        Ok(run)
    }

    pub(super) async fn audit_leases(
        &mut self,
        connection: &mut SqliteConnection,
    ) -> Result<(), AcquisitionError> {
        if self.leases_audited {
            return Ok(());
        }
        let (count, bytes, retained): (i64, i64, i64) = sqlx::query_as(
            "SELECT active_attempts,reserved_bytes,retained_bytes FROM acquisition_state WHERE id=1",
        )
        .fetch_one(&mut *connection)
        .await?;
        let (actual_count, actual_bytes): (i64, i64) = sqlx::query_as(
            "SELECT count(*),coalesce(sum(reservation_bytes),0) FROM acquisition_attempts",
        )
        .fetch_one(&mut *connection)
        .await?;
        let mismatch: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM acquisition_jobs j LEFT JOIN acquisition_attempts a ON a.job_id=j.id WHERE (j.phase IN (1,2,3) AND (a.job_id IS NULL OR a.generation<>j.attempts OR a.reservation_bytes<>j.max_bytes)) OR (j.phase NOT IN (1,2,3) AND a.job_id IS NOT NULL))")
            .fetch_one(&mut *connection).await?;
        let actual_retained: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(reservation_bytes),0) FROM native_stopped_attempts r WHERE NOT EXISTS(SELECT 1 FROM native_cleanup_confirmations c WHERE c.stage_id=r.stage_id)",
        )
        .fetch_one(&mut *connection)
        .await?;
        let retained_mismatch:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM native_stopped_attempts r LEFT JOIN acquisition_stages s ON s.id=r.stage_id JOIN acquisition_jobs j ON j.id=r.job_id WHERE r.stage_id IS NOT NULL AND (s.id IS NULL OR s.phase<>0 OR s.job_id<>r.job_id OR s.generation<>r.generation OR s.owner<>r.owner OR s.incarnation<>r.incarnation OR s.storage_id<>r.storage_id OR r.reservation_bytes<>j.max_bytes))").fetch_one(&mut *connection).await?;
        if count < 0
            || bytes < 0
            || retained < 0
            || bytes.checked_add(retained).is_none()
            || retained != actual_retained
            || retained_mismatch
            || count != actual_count
            || bytes != actual_bytes
            || mismatch
        {
            return Err(AcquisitionError::Integrity);
        }
        self.leases_audited = true;
        Ok(())
    }
}

pub(super) async fn apply(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: AcquisitionOperation,
    now: i64,
) -> Result<AcquisitionOutcome, AcquisitionError> {
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    match operation {
        AcquisitionOperation::Select {
            operator_permits,
            window,
        } => Ok(AcquisitionOutcome::Selected(
            super::selection::select(connection, runtime, operator_permits, window, now).await?,
        )),
        AcquisitionOperation::CurrentClaim {
            lease,
            operator_permits,
        } => {
            if !operator_permits {
                return Err(AcquisitionError::Denied);
            }
            if runtime.run()? != lease.owner {
                return Err(AcquisitionError::StaleAttempt);
            }
            runtime.audit_leases(connection).await?;
            let (record, owner, observed, until) =
                load_attempt(connection, lease.attempt.job.get()).await?;
            let job =
                Job::from_snapshot(record.snapshot).map_err(|_| AcquisitionError::Integrity)?;
            if owner != lease.owner
                || job.active_attempt() != Some(lease.attempt)
                || record.snapshot.state != JobState::Running
                || now < observed
                || now >= until
            {
                return Err(AcquisitionError::StaleAttempt);
            }
            authorize(
                connection,
                record.principal,
                record.library,
                operator_permits,
            )
            .await?;
            let key:Option<String>=sqlx::query_scalar("SELECT CASE WHEN length(CAST(request_key AS BLOB)) BETWEEN 1 AND 64 THEN request_key END FROM acquisition_jobs WHERE id=?")
                .bind(record.id.0).fetch_one(&mut *connection).await?;
            let key = key.ok_or(AcquisitionError::Integrity)?;
            super::AcquisitionKey::parse(&key).map_err(|_| AcquisitionError::Integrity)?;
            let state = runtime.ensure(connection).await?;
            let source = load_source(connection, runtime, &state, &record, &key).await?;
            Ok(AcquisitionOutcome::Claimed(Some(AcquisitionClaim {
                record,
                source,
                lease,
                lease_until: until,
            })))
        }
        AcquisitionOperation::Claim {
            operator_permits,
            capacity,
            lease_seconds,
        } => {
            if !operator_permits {
                return Err(AcquisitionError::Denied);
            }
            let until = deadline(now, lease_seconds)?;
            if read_state(connection).await?.is_none() {
                return Ok(AcquisitionOutcome::Claimed(None));
            }
            let (pressure, bytes_available) = headroom(connection, runtime, capacity).await?;
            if pressure != SelectionPressure::None {
                return Ok(AcquisitionOutcome::Claimed(None));
            }
            let selected: Option<(i64,i64,i64,Option<String>)> = sqlx::query_as("SELECT j.id,j.principal_id,j.library_id,CASE WHEN length(CAST(j.request_key AS BLOB)) BETWEEN 1 AND 64 THEN j.request_key END FROM acquisition_jobs j JOIN authority_grants g ON g.principal_id=j.principal_id AND g.library_id=j.library_id AND g.action=2 WHERE j.phase=0 AND j.not_before<=? AND j.max_bytes<=? ORDER BY j.not_before,j.id LIMIT 1")
                .bind(now).bind(bytes_available).fetch_optional(&mut *connection).await?;
            let Some((id, p, l, key)) = selected else {
                return Ok(AcquisitionOutcome::Claimed(None));
            };
            let key = key.ok_or(AcquisitionError::Integrity)?;
            super::AcquisitionKey::parse(&key).map_err(|_| AcquisitionError::Integrity)?;
            let principal = PrincipalId(p as u128);
            let library = LibraryId(l as u128);
            authorize(connection, principal, library, operator_permits).await?;
            let record = load_record(connection, principal, library, AcquisitionId(id))
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            let state = runtime.ensure(connection).await?;
            let source = load_source(connection, runtime, &state, &record, &key).await?;
            Ok(AcquisitionOutcome::Claimed(Some(
                commit_claim(connection, runtime, record, source, now, until).await?,
            )))
        }
        AcquisitionOperation::Renew {
            lease,
            operator_permits,
            lease_seconds,
        } => {
            if !operator_permits {
                return Err(AcquisitionError::Denied);
            }
            let until = deadline(now, lease_seconds)?;
            if runtime.run()? != lease.owner {
                return Err(AcquisitionError::StaleAttempt);
            }
            if read_state(connection).await?.is_none() {
                return Err(AcquisitionError::StaleAttempt);
            }
            runtime.audit_leases(connection).await?;
            let (mut record, owner, observed, previous) =
                load_attempt(connection, lease.attempt.job.get()).await?;
            let job =
                Job::from_snapshot(record.snapshot).map_err(|_| AcquisitionError::Integrity)?;
            if job.active_attempt() != Some(lease.attempt) || owner != lease.owner {
                return Err(AcquisitionError::StaleAttempt);
            }
            authorize(
                connection,
                record.principal,
                record.library,
                operator_permits,
            )
            .await?;
            if matches!(record.snapshot.state, JobState::Reconciling { .. }) {
                return Ok(AcquisitionOutcome::Renewed(AcquisitionLeaseStatus {
                    record,
                    lease_until: previous,
                }));
            }
            if now < observed || now >= previous {
                require_reconciliation(connection, &mut record).await?;
                return Ok(AcquisitionOutcome::Renewed(AcquisitionLeaseStatus {
                    record,
                    lease_until: previous,
                }));
            }
            let until = until.max(previous);
            let changed=sqlx::query("UPDATE acquisition_attempts SET observed_at=?,lease_until=? WHERE job_id=? AND generation=? AND owner=?")
                .bind(now).bind(until).bind(record.id.0).bind(lease.attempt.generation.get())
                .bind(owner.get().to_be_bytes().as_slice()).execute(connection).await?;
            if changed.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
            Ok(AcquisitionOutcome::Renewed(AcquisitionLeaseStatus {
                record,
                lease_until: until,
            }))
        }
        AcquisitionOperation::Recover { limit } => {
            if read_state(connection).await?.is_none() {
                return Ok(AcquisitionOutcome::Recovered(Vec::new()));
            }
            runtime.audit_leases(connection).await?;
            let owner = runtime.run()?;
            let ids:Vec<i64>=sqlx::query_scalar("SELECT a.job_id FROM acquisition_attempts a JOIN acquisition_jobs j ON j.id=a.job_id WHERE j.phase IN (1,2) AND (a.owner<>? OR a.lease_until<=? OR a.observed_at>?) ORDER BY a.job_id LIMIT ?")
                .bind(owner.get().to_be_bytes().as_slice()).bind(now).bind(now).bind(limit.get())
                .fetch_all(&mut *connection).await?;
            let mut records = Vec::with_capacity(ids.len());
            for id in ids {
                let (mut record, _, _, _) = load_attempt(connection, id as u128).await?;
                require_reconciliation(connection, &mut record).await?;
                records.push(record);
            }
            Ok(AcquisitionOutcome::Recovered(records))
        }
        _ => Err(AcquisitionError::Integrity),
    }
}

pub(super) async fn headroom(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    capacity: AcquisitionCapacity,
) -> Result<(SelectionPressure, i64), AcquisitionError> {
    runtime.audit_leases(connection).await?;
    let (count, active_bytes, retained_bytes): (i64, i64, i64) = sqlx::query_as(
        "SELECT active_attempts,reserved_bytes,retained_bytes FROM acquisition_state WHERE id=1",
    )
    .fetch_one(connection)
    .await?;
    if count < 0 || active_bytes < 0 || retained_bytes < 0 {
        return Err(AcquisitionError::Integrity);
    }
    let bytes = active_bytes
        .checked_add(retained_bytes)
        .ok_or(AcquisitionError::Integrity)?;
    if count >= i64::from(capacity.count.get()) {
        return Ok((SelectionPressure::Slots, 0));
    }
    if bytes >= capacity.bytes {
        return Ok((SelectionPressure::Bytes, 0));
    }
    Ok((SelectionPressure::None, capacity.bytes - bytes))
}

pub(super) async fn commit_claim(
    connection: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    mut record: AcquisitionRecord,
    source: SourceUri,
    now: i64,
    until: i64,
) -> Result<AcquisitionClaim, AcquisitionError> {
    let host = SourceHost::from_source(&source)?;
    if super::cooldowns::eligibility(connection, runtime, &record, &host, now)
        .await?
        .is_some()
    {
        return Err(AcquisitionError::SourceCooling);
    }
    let mut job = Job::from_snapshot(record.snapshot).map_err(|_| AcquisitionError::Integrity)?;
    let attempt = job.claim(now).map_err(|_| AcquisitionError::Integrity)?;
    let owner = runtime.run()?;
    let changed=sqlx::query("UPDATE acquisition_jobs SET phase=1,attempts=? WHERE id=? AND phase=0 AND attempts=? AND not_before<=?")
        .bind(attempt.generation.get()).bind(record.id.get() as i64).bind(record.snapshot.attempts).bind(now).execute(&mut *connection).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let inserted=sqlx::query("INSERT INTO acquisition_attempts(job_id,generation,owner,observed_at,lease_until,reservation_bytes) VALUES(?,?,?,?,?,?)")
        .bind(record.id.get() as i64).bind(attempt.generation.get()).bind(owner.get().to_be_bytes().as_slice()).bind(now).bind(until).bind(record.max_bytes as i64).execute(connection).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    record.snapshot = job.snapshot();
    Ok(AcquisitionClaim {
        record,
        source,
        lease: AcquisitionLease { attempt, owner },
        lease_until: until,
    })
}

pub(super) fn deadline(now: i64, seconds: NonZeroU16) -> Result<i64, AcquisitionError> {
    now.checked_add(i64::from(seconds.get()))
        .ok_or(AcquisitionError::Clock)
}

pub(super) async fn load_attempt(
    connection: &mut SqliteConnection,
    id: u128,
) -> Result<(AcquisitionRecord, NonZeroU128, i64, i64), AcquisitionError> {
    let id = i64::try_from(id)
        .ok()
        .filter(|id| *id > 0)
        .ok_or(AcquisitionError::StaleAttempt)?;
    type Raw = (i64, i64, i64, Option<Vec<u8>>, i64, i64, i64);
    let raw:Option<Raw>=sqlx::query_as("SELECT j.principal_id,j.library_id,a.generation,CASE WHEN length(a.owner)=16 THEN a.owner END,a.observed_at,a.lease_until,a.reservation_bytes FROM acquisition_attempts a JOIN acquisition_jobs j ON j.id=a.job_id WHERE a.job_id=?")
        .bind(id).fetch_optional(&mut *connection).await?;
    let (p, l, g, owner, observed, until, bytes) = raw.ok_or(AcquisitionError::StaleAttempt)?;
    let owner: [u8; 16] = owner
        .ok_or(AcquisitionError::Integrity)?
        .try_into()
        .map_err(|_| AcquisitionError::Integrity)?;
    let owner = NonZeroU128::new(u128::from_be_bytes(owner)).ok_or(AcquisitionError::Integrity)?;
    let record = load_record(
        connection,
        PrincipalId(p as u128),
        LibraryId(l as u128),
        AcquisitionId(id),
    )
    .await?
    .ok_or(AcquisitionError::Integrity)?;
    if i64::from(record.snapshot.attempts) != g
        || record.max_bytes as i64 != bytes
        || observed < 0
        || until <= observed
        || Job::from_snapshot(record.snapshot)
            .map_err(|_| AcquisitionError::Integrity)?
            .active_attempt()
            .is_none()
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok((record, owner, observed, until))
}

async fn require_reconciliation(
    connection: &mut SqliteConnection,
    record: &mut AcquisitionRecord,
) -> Result<(), AcquisitionError> {
    let mut job = Job::from_snapshot(record.snapshot).map_err(|_| AcquisitionError::Integrity)?;
    let attempt = job.active_attempt().ok_or(AcquisitionError::StaleAttempt)?;
    job.require_reconciliation(attempt)
        .map_err(|_| AcquisitionError::Integrity)?;
    let JobState::Reconciling { cancel_requested } = job.snapshot().state else {
        return Err(AcquisitionError::Integrity);
    };
    let changed=sqlx::query("UPDATE acquisition_jobs SET phase=3,cancel_requested=? WHERE id=? AND attempts=? AND phase IN (1,2,3)")
        .bind(cancel_requested).bind(record.id.0).bind(attempt.generation.get()).execute(connection).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    record.snapshot = job.snapshot();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::StateAuthority;
    use crate::persistence::acquisitions::{AcquisitionKey, HttpAcquisitionRequest};
    use crate::persistence::local_authority::{ProvisioningKey, provision_local_scope};
    use crate::persistence::store::StoreOwner;
    use sqlx::{ConnectOptions, Connection};
    use std::num::{NonZeroU8, NonZeroU32};

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }
    fn seed() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let scope =
            provision_local_scope(root.path(), &ProvisioningKey::parse("clock").unwrap()).unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let client = owner.client();
            client
                .grant_local_action(
                    scope.principal,
                    scope.library,
                    taviolo_core::security::Action::CreateJob,
                )
                .await
                .unwrap();
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("clock").unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/clock".into()).unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(8).unwrap(),
                )
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
        });
        root
    }
    async fn open(guard: &StateAuthority) -> SqliteConnection {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        sqlx::query("UPDATE acquisition_jobs SET not_before=10 WHERE phase=0")
            .execute(&mut connection)
            .await
            .unwrap();
        connection
    }
    async fn at(
        connection: &mut SqliteConnection,
        runtime: &mut SourceRuntime<'_>,
        operation: AcquisitionOperation,
        now: i64,
    ) -> Result<AcquisitionOutcome, AcquisitionError> {
        let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let outcome = apply(&mut transaction, runtime, operation, now).await;
        if outcome.is_ok() {
            transaction.commit().await.unwrap();
        } else {
            transaction.rollback().await.unwrap();
        }
        outcome
    }
    async fn claim(
        connection: &mut SqliteConnection,
        runtime: &mut SourceRuntime<'_>,
    ) -> AcquisitionClaim {
        let result = at(
            connection,
            runtime,
            AcquisitionOperation::Claim {
                operator_permits: true,
                capacity: AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
                lease_seconds: NonZeroU16::new(10).unwrap(),
            },
            10,
        )
        .await
        .unwrap();
        let AcquisitionOutcome::Claimed(Some(claim)) = result else {
            panic!("expected committed claim")
        };
        claim
    }
    fn renew(lease: AcquisitionLease, seconds: u16) -> AcquisitionOperation {
        AcquisitionOperation::Renew {
            lease,
            operator_permits: true,
            lease_seconds: NonZeroU16::new(seconds).unwrap(),
        }
    }
    async fn counts(connection: &mut SqliteConnection) -> (i64, i64) {
        sqlx::query_as("SELECT active_attempts,reserved_bytes FROM acquisition_state WHERE id=1")
            .fetch_one(connection)
            .await
            .unwrap()
    }

    #[test]
    fn source_reload_requires_the_exact_current_running_lease_without_extending_it() {
        let root = seed();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = open(&guard).await;
            let mut runtime = SourceRuntime::new(guard.root());
            let claim = claim(&mut connection, &mut runtime).await;
            let current = |lease| AcquisitionOperation::CurrentClaim {
                lease,
                operator_permits: true,
            };
            let AcquisitionOutcome::Claimed(Some(original)) =
                at(&mut connection, &mut runtime, current(claim.lease), 11)
                    .await
                    .unwrap()
            else {
                panic!("expected original intent");
            };
            assert_eq!(original.record, claim.record);
            assert_eq!(
                original.source.expose_secret(),
                claim.source.expose_secret()
            );
            assert_eq!(original.lease_until, 20);
            for now in [9, 20, 21] {
                assert!(matches!(
                    at(&mut connection, &mut runtime, current(claim.lease), now).await,
                    Err(AcquisitionError::StaleAttempt)
                ));
            }
            let mut other = SourceRuntime::new(guard.root());
            assert!(matches!(
                at(&mut connection, &mut other, current(claim.lease), 11).await,
                Err(AcquisitionError::StaleAttempt)
            ));
            super::super::apply(
                &mut connection,
                &mut runtime,
                AcquisitionOperation::Cancel {
                    principal: claim.record.principal,
                    library: claim.record.library,
                    operator_permits: true,
                    id: claim.record.id,
                },
            )
            .await
            .unwrap();
            assert!(matches!(
                at(&mut connection, &mut runtime, current(claim.lease), 12).await,
                Err(AcquisitionError::StaleAttempt)
            ));
            assert_eq!(counts(&mut connection).await, (1, 100));
            drop(runtime);
            drop(other);
            connection.close().await.unwrap();
        });
    }

    #[test]
    fn exact_expiry_and_backwards_clock_reconcile_cancellation_without_releasing_resources() {
        for now in [9, 20] {
            let root = seed();
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut connection = open(&guard).await;
                let mut runtime = SourceRuntime::new(guard.root());
                let claim = claim(&mut connection, &mut runtime).await;
                super::super::apply(
                    &mut connection,
                    &mut runtime,
                    AcquisitionOperation::Cancel {
                        principal: claim.record.principal,
                        library: claim.record.library,
                        operator_permits: true,
                        id: claim.record.id,
                    },
                )
                .await
                .unwrap();
                let result = at(&mut connection, &mut runtime, renew(claim.lease, 10), now)
                    .await
                    .unwrap();
                let AcquisitionOutcome::Renewed(status) = result else {
                    panic!("expected renewal observation")
                };
                assert_eq!(
                    status.record.snapshot.state,
                    JobState::Reconciling {
                        cancel_requested: true
                    }
                );
                assert_eq!(status.record.snapshot.attempts, 1);
                assert_eq!(status.lease_until, 20);
                assert_eq!(counts(&mut connection).await, (1, 100));
                let AcquisitionOutcome::Renewed(again) =
                    at(&mut connection, &mut runtime, renew(claim.lease, 100), 21)
                        .await
                        .unwrap()
                else {
                    panic!("expected retained reconciliation")
                };
                assert_eq!(again, status);
                assert_eq!(counts(&mut connection).await, (1, 100));
                drop(runtime);
                connection.close().await.unwrap();
            });
        }
    }

    #[test]
    fn renewal_never_shortens_deadline_and_invalid_times_do_not_mutate() {
        let root = seed();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = open(&guard).await;
            let mut runtime = SourceRuntime::new(guard.root());
            let claim = claim(&mut connection, &mut runtime).await;
            let AcquisitionOutcome::Renewed(first) =
                at(&mut connection, &mut runtime, renew(claim.lease, 30), 11)
                    .await
                    .unwrap()
            else {
                panic!("expected renewal")
            };
            assert_eq!(first.lease_until, 41);
            let AcquisitionOutcome::Renewed(second) =
                at(&mut connection, &mut runtime, renew(claim.lease, 1), 12)
                    .await
                    .unwrap()
            else {
                panic!("expected renewal")
            };
            assert_eq!(second.lease_until, 41);
            assert_eq!(second.record.snapshot.state, JobState::Running);
            for now in [-1, i64::MAX] {
                assert!(matches!(
                    at(&mut connection, &mut runtime, renew(claim.lease, 10), now).await,
                    Err(AcquisitionError::Clock)
                ));
            }
            let (_, _, observed, until) =
                load_attempt(&mut connection, claim.lease.attempt.job.get())
                    .await
                    .unwrap();
            assert_eq!((observed, until), (12, 41));
            assert_eq!(counts(&mut connection).await, (1, 100));
            drop(runtime);
            connection.close().await.unwrap();
        });
    }

    #[test]
    fn every_fence_component_and_a_new_owner_reject_old_renewals() {
        let root = seed();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = open(&guard).await;
            let mut runtime = SourceRuntime::new(guard.root());
            let claim = claim(&mut connection, &mut runtime).await;
            let mut foreign = claim.lease;
            foreign.attempt.job = NonZeroU128::new(foreign.attempt.job.get() + 1).unwrap();
            let mut generation = claim.lease;
            generation.attempt.generation = NonZeroU32::new(2).unwrap();
            let mut incarnation = claim.lease;
            incarnation.attempt.incarnation =
                NonZeroU128::new(if incarnation.attempt.incarnation.get() == 1 {
                    2
                } else {
                    1
                })
                .unwrap();
            let mut owner = claim.lease;
            owner.owner = NonZeroU128::new(if owner.owner.get() == 1 { 2 } else { 1 }).unwrap();
            for lease in [incarnation, foreign, generation, owner] {
                assert!(matches!(
                    at(&mut connection, &mut runtime, renew(lease, 10), 11).await,
                    Err(AcquisitionError::StaleAttempt)
                ));
            }
            let mut replacement = SourceRuntime::new(guard.root());
            assert!(matches!(
                at(
                    &mut connection,
                    &mut replacement,
                    renew(claim.lease, 10),
                    11
                )
                .await,
                Err(AcquisitionError::StaleAttempt)
            ));
            let AcquisitionOutcome::Recovered(records) = at(
                &mut connection,
                &mut replacement,
                AcquisitionOperation::Recover {
                    limit: NonZeroU8::new(1).unwrap(),
                },
                11,
            )
            .await
            .unwrap() else {
                panic!("expected recovery")
            };
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].snapshot.state,
                JobState::Reconciling {
                    cancel_requested: false
                }
            );
            assert_eq!(records[0].snapshot.attempts, 1);
            assert_eq!(counts(&mut connection).await, (1, 100));
            drop(replacement);
            drop(runtime);
            connection.close().await.unwrap();
        });
    }

    #[test]
    fn inconsistent_counter_or_missing_active_lease_is_refused_without_repair() {
        for sql in [
            "UPDATE acquisition_state SET reserved_bytes=101",
            "DELETE FROM acquisition_attempts",
        ] {
            let root = seed();
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut connection = open(&guard).await;
                let mut runtime = SourceRuntime::new(guard.root());
                claim(&mut connection, &mut runtime).await;
                sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
                let before = counts(&mut connection).await;
                let mut replacement = SourceRuntime::new(guard.root());
                assert!(matches!(
                    at(
                        &mut connection,
                        &mut replacement,
                        AcquisitionOperation::Recover {
                            limit: NonZeroU8::new(1).unwrap()
                        },
                        11
                    )
                    .await,
                    Err(AcquisitionError::Integrity)
                ));
                assert_eq!(counts(&mut connection).await, before);
                drop(replacement);
                drop(runtime);
                connection.close().await.unwrap();
            });
        }
    }
}
