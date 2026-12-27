use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use std::path::Path;
use taviolo_core::jobs::JobState;
use taviolo_core::security::Action;
use taviolo_runtime::persistence::StateAuthority;
use taviolo_runtime::persistence::acquisitions::{
    AcquisitionCapacity, AcquisitionError, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
};
use taviolo_runtime::persistence::local_authority::{
    ProvisionedScope, ProvisioningKey, provision_local_scope,
};
use taviolo_runtime::persistence::prepare_database;
use taviolo_runtime::persistence::store::{RequestError, StoreOwner};

const SOURCE: &str = "https://fixture.invalid/SYNTHETIC-LEASE-SECRET?token=synthetic";

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn capacity(count: u16, bytes: u64) -> AcquisitionCapacity {
    AcquisitionCapacity::new(NonZeroU16::new(count).unwrap(), bytes).unwrap()
}

fn setup(root: &Path) -> (ProvisionedScope, StoreOwner) {
    let scope = provision_local_scope(root, &ProvisioningKey::parse("fixture").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    block_on(
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    (scope, owner)
}

fn request(bytes: u64) -> HttpAcquisitionRequest {
    HttpAcquisitionRequest::new(SourceUri::from_owned(SOURCE.into()).unwrap(), bytes, 3).unwrap()
}

fn fixture(root: &Path, sql: &'static str) {
    let authority = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
}

#[test]
fn competing_clients_claim_one_job_and_replay_keeps_its_consumed_budget() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    block_on(async {
        let client = owner.client();
        let key = AcquisitionKey::parse("one").unwrap();
        let first = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &key,
                request(100),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        let clients: Vec<_> = (0..8).map(|_| owner.client()).collect();
        let claims = futures_util::future::join_all(clients.iter().map(|client| {
            client.claim_http_acquisition(true, capacity(8, 800), NonZeroU16::new(60).unwrap())
        }))
        .await;
        let mut issued = Vec::new();
        for result in claims {
            if let Some(claim) = result.unwrap() {
                issued.push(claim);
            }
        }
        assert_eq!(issued.len(), 1);
        assert_eq!(issued[0].record.id, first.record.id);
        let replay = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &key,
                request(100),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.snapshot.attempts, 1);
        assert_eq!(replay.record.snapshot.state, JobState::Running);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn denied_and_oversized_head_rows_do_not_block_a_later_eligible_request() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    block_on(async {
        let client = owner.client();
        client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("denied").unwrap(),
                request(100),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        client
            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let second = client
            .provision_local_scope(&ProvisioningKey::parse("second").unwrap())
            .await
            .unwrap();
        client
            .grant_local_action(second.principal, second.library, Action::CreateJob)
            .await
            .unwrap();
        client
            .admit_http_acquisition(
                second.principal,
                second.library,
                true,
                &AcquisitionKey::parse("large").unwrap(),
                request(500),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        let wanted = client
            .admit_http_acquisition(
                second.principal,
                second.library,
                true,
                &AcquisitionKey::parse("small").unwrap(),
                request(100),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        assert!(matches!(
            client
                .claim_http_acquisition(false, capacity(2, 200), NonZeroU16::new(60).unwrap())
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        let claim = client
            .claim_http_acquisition(true, capacity(2, 200), NonZeroU16::new(60).unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.record.id, wanted.record.id);
        client
            .revoke_local_grant(second.principal, second.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(matches!(
            client
                .renew_acquisition_lease(claim.lease, true, NonZeroU16::new(60).unwrap())
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn bounded_recovery_works_without_source_key_and_never_frees_unknown_reservations() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    block_on(async {
        let client = owner.client();
        for i in 0..4 {
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse(&format!("item-{i}")).unwrap(),
                    request(100),
                    NonZeroU32::new(8).unwrap(),
                )
                .await
                .unwrap();
        }
        for _ in 0..3 {
            client
                .claim_http_acquisition(true, capacity(3, 300), NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .unwrap();
        }
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("fixture-key-backup"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        for _ in 0..3 {
            let records = client
                .reconcile_acquisition_leases(NonZeroU8::new(1).unwrap())
                .await
                .unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].snapshot.state,
                JobState::Reconciling {
                    cancel_requested: false
                }
            );
            assert_eq!(records[0].snapshot.attempts, 1);
        }
        assert!(
            client
                .reconcile_acquisition_leases(NonZeroU8::new(1).unwrap())
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            client
                .claim_http_acquisition(true, capacity(3, 300), NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            client
                .claim_http_acquisition(true, capacity(4, 400), NonZeroU16::new(60).unwrap())
                .await,
            Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
        ));
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn statement_and_uncertain_commit_failures_preserve_ready_work_and_retry_identity() {
    for (sql, expected) in [
        (
            "CREATE TRIGGER fixture_ignore_attempt BEFORE INSERT ON acquisition_attempts BEGIN SELECT RAISE(IGNORE); END;",
            AcquisitionError::Integrity,
        ),
        (
            "CREATE TABLE fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE fixture_child(id INTEGER REFERENCES fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER fixture_commit AFTER INSERT ON acquisition_attempts BEGIN INSERT INTO fixture_child VALUES(1); END;",
            AcquisitionError::OutcomeUnknown,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner) = setup(root.path());
        let admitted = block_on(async {
            let admitted = owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("retry").unwrap(),
                    request(100),
                    NonZeroU32::new(8).unwrap(),
                )
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
            admitted.record
        });
        fixture(root.path(), sql);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let client = owner.client();
            assert!(
                matches!(client.claim_http_acquisition(true,capacity(1,100),NonZeroU16::new(60).unwrap()).await,Err(RequestError::Operation(error)) if error==expected)
            );
            assert_eq!(
                client
                    .inspect_acquisition(scope.principal, scope.library, true, admitted.id)
                    .await
                    .unwrap(),
                Some(admitted)
            );
            owner.shutdown().await.unwrap();
        });
        fixture(
            root.path(),
            "DROP TRIGGER IF EXISTS fixture_ignore_attempt; DROP TRIGGER IF EXISTS fixture_commit;",
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let claim = owner
                .client()
                .claim_http_acquisition(true, capacity(1, 100), NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(claim.record.id, admitted.id);
            assert_eq!(claim.record.snapshot.attempts, 1);
            owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn fifty_thousand_due_oversized_rows_do_not_expand_into_source_handoffs() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let wanted = block_on(async {
        let wanted = owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("actual-source").unwrap(),
                request(100),
                NonZeroU32::new(60000).unwrap(),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        wanted.record
    });
    // Synthetic scheduler pressure only; not 50k downloads or a throughput benchmark.
    fixture(
        root.path(),
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<50000) INSERT INTO acquisition_jobs(principal_id,library_id,request_key,max_bytes,max_attempts,attempts,phase,not_before,cancel_requested,created_at) SELECT 1,1,'fixture.'||x,500,1,0,0,0,0,0 FROM n;",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let claim = owner
            .client()
            .claim_http_acquisition(true, capacity(1, 100), NonZeroU16::new(60).unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.record.id, wanted.id);
        assert_eq!(claim.source.expose_secret(), SOURCE);
        assert!(
            owner
                .client()
                .claim_http_acquisition(true, capacity(1, 100), NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn empty_poll_does_not_initialize_source_material() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        assert!(
            owner
                .client()
                .claim_http_acquisition(true, capacity(2, 1000), NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn strict_lease_schema_rejects_replacement_backwards_time_and_unproven_terminal_states() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    block_on(async {
        owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("schema").unwrap(),
                request(100),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        owner
            .client()
            .claim_http_acquisition(true, capacity(1, 100), NonZeroU16::new(60).unwrap())
            .await
            .unwrap()
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        for sql in [
            "UPDATE acquisition_attempts SET generation=generation+1",
            "UPDATE acquisition_attempts SET owner=zeroblob(16)",
            "UPDATE acquisition_attempts SET observed_at=observed_at-1",
            "UPDATE acquisition_attempts SET lease_until=lease_until-1",
            "INSERT OR REPLACE INTO acquisition_attempts SELECT * FROM acquisition_attempts",
            "UPDATE acquisition_jobs SET phase=0,attempts=0",
            "UPDATE acquisition_jobs SET phase=4",
            "DELETE FROM acquisition_jobs",
            "UPDATE acquisition_state SET active_attempts=-1",
        ] {
            assert!(
                sqlx::raw_sql(sql).execute(&mut connection).await.is_err(),
                "invalid mutation was admitted"
            );
        }
        let counters: (i64, i64) =
            sqlx::query_as("SELECT active_attempts,reserved_bytes FROM acquisition_state")
                .fetch_one(&mut connection)
                .await
                .unwrap();
        assert_eq!(counters, (1, 100));
        connection.close().await.unwrap();
    });
    assert!(matches!(
        AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 0),
        Err(AcquisitionError::InvalidLimits)
    ));
    assert!(matches!(
        AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), u64::MAX),
        Err(AcquisitionError::InvalidLimits)
    ));
    assert!(AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), i64::MAX as u64).is_ok());
}

#[test]
fn claim_commits_source_and_budget_and_cancellation_retains_capacity() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let client = owner.client();
    block_on(async {
        let admitted = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("first").unwrap(),
                request(100),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("second").unwrap(),
                request(100),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        let claim = client
            .claim_http_acquisition(true, capacity(1, 100), NonZeroU16::new(60).unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.record.id, admitted.record.id);
        assert_eq!(claim.record.snapshot.state, JobState::Running);
        assert_eq!(claim.record.snapshot.attempts, 1);
        assert_eq!(claim.source.expose_secret(), SOURCE);
        assert!(!format!("{claim:?}").contains("SYNTHETIC-LEASE-SECRET"));
        assert!(
            client
                .claim_http_acquisition(true, capacity(2, 199), NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        let cancelled = client
            .cancel_acquisition(scope.principal, scope.library, true, claim.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cancelled.snapshot.state, JobState::Cancelling);
        assert!(
            client
                .claim_http_acquisition(true, capacity(1, 1000), NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        let renewed = client
            .renew_acquisition_lease(claim.lease, true, NonZeroU16::new(90).unwrap())
            .await
            .unwrap();
        assert_eq!(renewed.record, cancelled);
        assert!(renewed.lease_until >= claim.lease_until);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn restart_reconciles_without_requeue_or_reset_and_old_owner_cannot_renew() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let claim = block_on(async {
        owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("restart").unwrap(),
                request(100),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        let claim = owner
            .client()
            .claim_http_acquisition(true, capacity(1, 100), NonZeroU16::new(60).unwrap())
            .await
            .unwrap()
            .unwrap();
        owner.shutdown().await.unwrap();
        claim
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        assert!(matches!(
            client
                .renew_acquisition_lease(claim.lease, true, NonZeroU16::new(60).unwrap())
                .await,
            Err(RequestError::Operation(AcquisitionError::StaleAttempt))
        ));
        let recovered = client
            .reconcile_acquisition_leases(NonZeroU8::new(1).unwrap())
            .await
            .unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(
            recovered[0].snapshot.state,
            JobState::Reconciling {
                cancel_requested: false
            }
        );
        assert_eq!(recovered[0].snapshot.attempts, 1);
        assert!(
            client
                .claim_http_acquisition(true, capacity(1, 100), NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            client
                .reconcile_acquisition_leases(NonZeroU8::new(1).unwrap())
                .await
                .unwrap()
                .is_empty()
        );
        owner.shutdown().await.unwrap();
    });
}
