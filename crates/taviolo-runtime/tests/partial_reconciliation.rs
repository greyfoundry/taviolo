use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use taviolo_core::{jobs::JobState, security::Action};
use taviolo_runtime::{
    content::{ContentError, LocalContent, PartialDisposition},
    persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionClaim, AcquisitionKey, HttpAcquisitionRequest,
            SourceUri,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
fn setup(root: &std::path::Path) -> (ProvisionedScope, StoreOwner) {
    let scope = provision_local_scope(root, &ProvisioningKey::parse("partials").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(64).unwrap()).unwrap();
    block_on(
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    (scope, owner)
}
fn admit(owner: &StoreOwner, scope: ProvisionedScope, key: &str) {
    block_on(
        owner.client().admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse(key).unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.test/private?token=synthetic".into())
                    .unwrap(),
                100,
                3,
            )
            .unwrap(),
            NonZeroU32::new(32).unwrap(),
        ),
    )
    .unwrap();
}
fn claim(owner: &StoreOwner, bytes: u64) -> Option<AcquisitionClaim> {
    block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), bytes).unwrap(),
        NonZeroU16::new(600).unwrap(),
    ))
    .unwrap()
}
fn partials(root: &std::path::Path) -> Vec<Vec<u8>> {
    std::fs::read_dir(root.join("content-v1/staging"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect()
}

#[test]
fn stopped_partial_retries_without_losing_bytes_or_their_reservation() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "first");
    let first = claim(&owner, 100).unwrap();
    let lease = first.lease;
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut writer = content.begin(lease).unwrap();
    writer.append(0, b"retained partial").unwrap();
    assert_eq!(
        content.reconcile_partial(lease, PartialDisposition::RetryAt { not_before: 0 }),
        Err(ContentError::Busy)
    );
    drop(writer);
    let retired = content
        .reconcile_partial(lease, PartialDisposition::RetryAt { not_before: 0 })
        .unwrap();
    assert_eq!(
        retired.record.snapshot.state,
        JobState::Ready { not_before: 0 }
    );
    assert_eq!(retired.retained_reservation_bytes, 100);
    assert_eq!(partials(root.path()), vec![b"retained partial".to_vec()]);
    assert!(
        claim(&owner, 100).is_none(),
        "retained bytes must still consume the byte budget"
    );
    let next = claim(&owner, 200).unwrap();
    assert_eq!(next.record.snapshot.attempts, 2);
    assert_eq!(
        content
            .reconcile_partial(lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap(),
        retired
    );
    assert_eq!(
        content.reconcile_partial(lease, PartialDisposition::Fail),
        Err(ContentError::Conflict)
    );
    let mut writer = content.begin(next.lease).unwrap();
    writer.append(0, b"complete bytes").unwrap();
    assert_eq!(
        content
            .reconcile_partial(lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap(),
        retired,
        "historical replay must not require the newer attempt to stop"
    );
    let asset = writer.seal().unwrap().publish().unwrap().commit().unwrap();
    content
        .verify_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    assert_eq!(partials(root.path()), vec![b"retained partial".to_vec()]);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn reconciliation_does_not_need_unrelated_downloads_to_stop() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    admit(&owner, scope, "b");
    let a = claim(&owner, 400).unwrap();
    let b = claim(&owner, 400).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut live = content.begin(b.lease).unwrap();
    live.append(0, b"unrelated").unwrap();
    let retired = content
        .reconcile_partial(a.lease, PartialDisposition::Fail)
        .unwrap();
    assert_eq!(retired.retained_reservation_bytes, 0);
    assert_eq!(retired.record.snapshot.state, JobState::Failed);
    live.append(9, b" still running").unwrap();
    live.seal().unwrap().publish().unwrap().commit().unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn prepared_work_cannot_be_retired_as_a_streaming_partial() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    let a = claim(&owner, 400).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut writer = content.begin(a.lease).unwrap();
    writer.append(0, b"prepared").unwrap();
    let sealed = writer.seal().unwrap();
    assert_eq!(
        content.reconcile_partial(a.lease, PartialDisposition::Fail),
        Err(ContentError::Busy)
    );
    drop(sealed);
    assert_eq!(
        content.reconcile_partial(a.lease, PartialDisposition::Fail),
        Err(ContentError::RecoveryRequired)
    );
    let recovered = content
        .recover_prepared(None, NonZeroU8::new(1).unwrap())
        .unwrap();
    assert_eq!(recovered.completed.len(), 1);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn cancelled_or_exhausted_attempts_never_become_runnable() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    for generation in 1..=3 {
        let claim = claim(&owner, 100).unwrap();
        assert_eq!(claim.record.snapshot.attempts, generation);
        let result = content
            .reconcile_partial(claim.lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap();
        assert_eq!(result.retained_reservation_bytes, 0);
        assert_eq!(
            result.record.snapshot.state,
            if generation < 3 {
                JobState::Ready { not_before: 0 }
            } else {
                JobState::Failed
            }
        );
    }
    admit(&owner, scope, "cancel");
    let cancelled = claim(&owner, 100).unwrap();
    block_on(owner.client().cancel_acquisition(
        scope.principal,
        scope.library,
        true,
        cancelled.record.id,
    ))
    .unwrap();
    block_on(
        owner
            .client()
            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    assert_eq!(
        content
            .reconcile_partial(
                cancelled.lease,
                PartialDisposition::RetryAt { not_before: 0 }
            )
            .unwrap()
            .record
            .snapshot
            .state,
        JobState::Cancelled
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn revoked_retry_is_denied_but_native_failure_can_still_be_reconciled() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    let a = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    block_on(
        owner
            .client()
            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    assert_eq!(
        content.reconcile_partial(a.lease, PartialDisposition::RetryAt { not_before: -1 }),
        Err(ContentError::InvalidLimits)
    );
    assert_eq!(
        content.reconcile_partial(a.lease, PartialDisposition::RetryAt { not_before: 0 }),
        Err(ContentError::Denied)
    );
    assert_eq!(
        content
            .reconcile_partial(a.lease, PartialDisposition::Fail)
            .unwrap()
            .record
            .snapshot
            .state,
        JobState::Failed
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn prior_run_recovery_is_bounded_preserves_partials_and_needs_no_source_key() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    admit(&owner, scope, "b");
    admit(&owner, scope, "c");
    let a = claim(&owner, 500).unwrap();
    let b = claim(&owner, 500).unwrap();
    let c = claim(&owner, 500).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut writer = content.begin(a.lease).unwrap();
    writer.append(0, b"preserve after restart").unwrap();
    drop(writer);
    assert!(
        content
            .recover_partials(None, NonZeroU8::new(4).unwrap(), PartialDisposition::Fail)
            .unwrap()
            .reconciled
            .is_empty(),
        "current-run work needs exact explicit reconciliation"
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("acquisition-key-fixture-backup"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(64).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let first = content
        .recover_partials(None, NonZeroU8::new(1).unwrap(), PartialDisposition::Fail)
        .unwrap();
    assert_eq!(first.last_examined, Some(a.record.id));
    assert_eq!(first.reconciled.len(), 1);
    assert_eq!(first.reconciled[0].retained_reservation_bytes, 100);
    let second = content
        .recover_partials(
            first.last_examined,
            NonZeroU8::new(1).unwrap(),
            PartialDisposition::Fail,
        )
        .unwrap();
    assert_eq!(second.last_examined, Some(b.record.id));
    assert_eq!(second.reconciled.len(), 1);
    let third = content
        .recover_partials(
            second.last_examined,
            NonZeroU8::new(1).unwrap(),
            PartialDisposition::Fail,
        )
        .unwrap();
    assert_eq!(third.last_examined, Some(c.record.id));
    assert_eq!(third.reconciled.len(), 1);
    assert_eq!(
        partials(root.path()),
        vec![b"preserve after restart".to_vec()]
    );
    assert_eq!(
        content
            .reconcile_partial(a.lease, PartialDisposition::Fail)
            .unwrap(),
        first.reconciled[0]
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

fn sql_fixture(root: &std::path::Path, sql: &'static str) -> (i64, i64, i64, i64) {
    let authority = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        if !sql.is_empty() {
            sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
        }
        let result=sqlx::query_as("SELECT active_attempts,reserved_bytes,retained_bytes,(SELECT count(*) FROM native_stopped_attempts) FROM acquisition_state WHERE id=1").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        result
    })
}

#[test]
fn failed_transaction_cannot_partially_transfer_or_release_reservations() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    let a = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut writer = content.begin(a.lease).unwrap();
    writer.append(0, b"must remain").unwrap();
    drop(writer);
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(
        sql_fixture(
            root.path(),
            "CREATE TRIGGER fixture_reject_retirement BEFORE UPDATE OF phase ON acquisition_jobs WHEN NEW.phase IN(0,5,6) BEGIN SELECT RAISE(ABORT,'synthetic retirement fault'); END;"
        ),
        (1, 100, 0, 0)
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    assert_eq!(
        content.reconcile_partial(a.lease, PartialDisposition::Fail),
        Err(ContentError::Storage)
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(
        sql_fixture(root.path(), "DROP TRIGGER fixture_reject_retirement;"),
        (1, 100, 0, 0)
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    content
        .reconcile_partial(a.lease, PartialDisposition::Fail)
        .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(sql_fixture(root.path(), ""), (0, 0, 100, 1));
    assert_eq!(partials(root.path()), vec![b"must remain".to_vec()]);
}

#[test]
fn native_retirement_history_cannot_be_replaced_rewritten_or_deleted() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    let a = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut writer = content.begin(a.lease).unwrap();
    writer.append(0, b"retained history").unwrap();
    drop(writer);
    content
        .reconcile_partial(a.lease, PartialDisposition::Fail)
        .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
    let authority = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        for sql in [
            "DELETE FROM native_stopped_attempts",
            "UPDATE native_stopped_attempts SET result_phase=0",
            "INSERT OR REPLACE INTO native_stopped_attempts SELECT * FROM native_stopped_attempts",
            "UPDATE acquisition_stages SET phase=1,sha256=zeroblob(32),byte_length=16",
        ] {
            assert!(sqlx::raw_sql(sql).execute(&mut c).await.is_err());
        }
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM native_stopped_attempts")
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert_eq!(count, 1);
        c.close().await.unwrap();
    });
}

#[test]
fn missing_or_corrupt_partial_files_are_preserved_as_uncertain_charged_storage() {
    for missing in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner) = setup(root.path());
        admit(&owner, scope, "a");
        let a = claim(&owner, 100).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut writer = content.begin(a.lease).unwrap();
        writer.append(0, b"original").unwrap();
        drop(writer);
        let path = std::fs::read_dir(root.path().join("content-v1/staging"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        if missing {
            std::fs::remove_file(&path).unwrap();
        } else {
            std::fs::write(&path, b"modified").unwrap();
        }
        let retired = content
            .reconcile_partial(a.lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap();
        assert_eq!(retired.retained_reservation_bytes, 100);
        assert!(claim(&owner, 100).is_none());
        assert!(
            content
                .acquisition_result(scope.principal, scope.library, a.record.id, true)
                .unwrap()
                .is_none()
        );
        assert_eq!(path.exists(), !missing);
        if !missing {
            assert_eq!(std::fs::read(path).unwrap(), b"modified");
        }
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn bounded_recovery_cursor_advances_past_a_denied_retry() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "blocked");
    block_on(
        owner.client().admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse("exhausted").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.test/exhausted".into()).unwrap(),
                100,
                1,
            )
            .unwrap(),
            NonZeroU32::new(32).unwrap(),
        ),
    )
    .unwrap();
    let a = claim(&owner, 400).unwrap();
    let b = claim(&owner, 400).unwrap();
    block_on(
        owner
            .client()
            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let batch = content
        .recover_partials(
            None,
            NonZeroU8::new(2).unwrap(),
            PartialDisposition::RetryAt { not_before: 0 },
        )
        .unwrap();
    assert_eq!(batch.last_examined, Some(b.record.id));
    assert_eq!(batch.blocked.len(), 1);
    assert_eq!(batch.blocked[0].job, a.record.id);
    assert_eq!(batch.blocked[0].error, ContentError::Denied);
    assert_eq!(batch.reconciled.len(), 1);
    assert_eq!(batch.reconciled[0].record.snapshot.state, JobState::Failed);
    content
        .reconcile_partial(a.lease, PartialDisposition::Fail)
        .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn maximum_byte_reservation_transfers_without_overflow_or_lost_admission_charge() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let maximum = i64::MAX as u64;
    block_on(
        owner.client().admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse("maximum").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.test/maximum".into()).unwrap(),
                maximum,
                3,
            )
            .unwrap(),
            NonZeroU32::new(8).unwrap(),
        ),
    )
    .unwrap();
    let first = claim(&owner, maximum).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    drop(content.begin(first.lease).unwrap());
    assert_eq!(
        content
            .reconcile_partial(first.lease, PartialDisposition::Fail)
            .unwrap()
            .retained_reservation_bytes,
        maximum
    );
    admit(&owner, scope, "pending");
    assert!(claim(&owner, maximum).is_none());
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(sql_fixture(root.path(), ""), (0, 0, i64::MAX, 1));
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    assert!(claim(&owner, maximum).is_none());
    block_on(owner.shutdown()).unwrap();
}
