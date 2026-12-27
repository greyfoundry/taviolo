use std::num::{NonZeroU16, NonZeroU32};
use std::path::Path;
use taviolo_core::jobs::JobState;
use taviolo_core::security::{Action, LibraryId, PrincipalId};
use taviolo_runtime::persistence::StateAuthority;
use taviolo_runtime::persistence::acquisitions::{
    AcquisitionError, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
};
use taviolo_runtime::persistence::local_authority::{
    ProvisionedScope, ProvisioningKey, provision_local_scope,
};
use taviolo_runtime::persistence::store::{RequestError, StoreOwner};
use zeroize::Zeroizing;

const SOURCE: &str = "https://fixture-user:fixture-password@fixture.invalid/private/SYNTHETIC-URI-SECRET?token=SYNTHETIC-QUERY-SECRET";

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn request(source: &str, bytes: u64, attempts: u32) -> HttpAcquisitionRequest {
    HttpAcquisitionRequest::new(
        SourceUri::from_owned(source.to_owned()).unwrap(),
        bytes,
        attempts,
    )
    .unwrap()
}

fn setup(root: &Path) -> (ProvisionedScope, StoreOwner) {
    let scope = provision_local_scope(
        root,
        &ProvisioningKey::parse("acquisition-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    assert!(
        block_on(owner.client().grant_local_action(
            scope.principal,
            scope.library,
            Action::CreateJob
        ))
        .unwrap()
    );
    (scope, owner)
}

fn counts(root: &Path) -> (i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let authority = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let counts = sqlx::query_as("SELECT (SELECT count(*) FROM acquisition_jobs), (SELECT count(*) FROM acquisition_inputs), (SELECT coalesce(max(pending_jobs),0) FROM acquisition_state)")
            .fetch_one(&mut connection).await.unwrap();
        connection.close().await.unwrap();
        counts
    })
}

fn fixture(root: &Path, sql: &'static str) {
    use sqlx::{ConnectOptions, Connection};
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
fn provisioning_remains_read_only_and_granting_requires_an_explicit_operator_call() {
    let root = tempfile::tempdir().unwrap();
    let scope =
        provision_local_scope(root.path(), &ProvisioningKey::parse("read-only").unwrap()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        let key = AcquisitionKey::parse("not-yet-permitted").unwrap();
        assert_eq!(
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert!(!root.path().join("acquisition.key").exists());
        assert!(
            client
                .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap()
        );
        assert!(
            !client
                .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap()
        );
        assert!(
            !client
                .grant_local_action(PrincipalId(999), scope.library, Action::CreateJob)
                .await
                .unwrap()
        );
        assert!(
            !client
                .grant_local_action(PrincipalId(0), scope.library, Action::CreateJob)
                .await
                .unwrap()
        );
        assert!(
            client
                .check_local_authority(scope.principal, scope.library, Action::CreateJob, true)
                .await
                .unwrap()
        );
        client
            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(
            !client
                .check_local_authority(scope.principal, scope.library, Action::CreateJob, true)
                .await
                .unwrap()
        );
        assert!(
            client
                .check_local_authority(scope.principal, scope.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (0, 0, 0));
}

#[test]
fn statement_and_unconfirmed_commit_failures_roll_back_and_reuse_the_orphan_key() {
    for mode in ["ignored", "statement", "deferred"] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner) = setup(root.path());
        block_on(owner.shutdown()).unwrap();
        fixture(
            root.path(),
            match mode {
                "ignored" => {
                    "CREATE TRIGGER fixture_input BEFORE INSERT ON acquisition_inputs BEGIN SELECT RAISE(IGNORE); END;"
                }
                "statement" => {
                    "CREATE TRIGGER fixture_input BEFORE INSERT ON acquisition_inputs BEGIN SELECT RAISE(ABORT,'synthetic-sql-sentinel'); END;"
                }
                _ => {
                    "CREATE TABLE fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE fixture_child(parent_id INTEGER REFERENCES fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER fixture_input AFTER INSERT ON acquisition_inputs BEGIN INSERT INTO fixture_child VALUES(999); END;"
                }
            },
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let key = AcquisitionKey::parse("retry-after-failure").unwrap();
        block_on(async {
            let client = owner.client();
            let error = client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap(),
                )
                .await
                .unwrap_err();
            let expected = match mode {
                "ignored" => AcquisitionError::Integrity,
                "statement" => AcquisitionError::Storage,
                _ => AcquisitionError::OutcomeUnknown,
            };
            assert_eq!(error, RequestError::Operation(expected));
            assert!(!format!("{error:?}").contains("synthetic-sql-sentinel"));
            assert!(
                client
                    .check_local_authority(scope.principal, scope.library, Action::CreateJob, true)
                    .await
                    .unwrap()
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (0, 0, 0));
        let orphan = Zeroizing::new(std::fs::read(root.path().join("acquisition.key")).unwrap());
        fixture(root.path(), "DROP TRIGGER fixture_input;");
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let accepted = owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap(),
                )
                .await
                .unwrap();
            assert!(!accepted.replayed);
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (1, 1, 1));
        assert!(
            std::fs::read(root.path().join("acquisition.key"))
                .unwrap()
                .as_slice()
                == orphan.as_slice()
        );
    }
}

#[test]
fn wrong_job_ciphertext_and_invalid_ciphertext_do_not_replay() {
    for replacement in ["copy", "invalid"] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner) = setup(root.path());
        let key = AcquisitionKey::parse("one").unwrap();
        block_on(async {
            let client = owner.client();
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap(),
                )
                .await
                .unwrap();
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("two").unwrap(),
                    request("https://fixture.invalid/other", 100, 2),
                    NonZeroU32::new(4).unwrap(),
                )
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
        });
        fixture(root.path(), "DROP TRIGGER acquisition_input_immutable;");
        fixture(
            root.path(),
            if replacement == "copy" {
                "UPDATE acquisition_inputs SET ciphertext=(SELECT ciphertext FROM acquisition_inputs WHERE job_id=2) WHERE job_id=1;"
            } else {
                "UPDATE acquisition_inputs SET ciphertext=zeroblob(41) WHERE job_id=1;"
            },
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .admit_http_acquisition(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        request(SOURCE, 100, 2),
                        NonZeroU32::new(4).unwrap()
                    )
                    .await,
                Err(RequestError::Operation(AcquisitionError::Integrity))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (2, 2, 2));
    }
}

#[test]
fn malformed_or_wrong_key_is_preserved_until_offline_restore() {
    for malformed in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner) = setup(root.path());
        let key = AcquisitionKey::parse("key-recovery").unwrap();
        let record = block_on(async {
            let accepted = owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap(),
                )
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
            accepted.record
        });
        let path = root.path().join("acquisition.key");
        let original = Zeroizing::new(std::fs::read(&path).unwrap());
        let mut changed = Zeroizing::new(original.to_vec());
        if malformed {
            changed.truncate(3);
        } else {
            let last = changed.len() - 1;
            changed[last] ^= 1;
        }
        std::fs::write(&path, &*changed).unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let client = owner.client();
            assert_eq!(
                client
                    .admit_http_acquisition(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        request(SOURCE, 100, 2),
                        NonZeroU32::new(4).unwrap()
                    )
                    .await,
                Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
            );
            assert_eq!(
                client
                    .inspect_acquisition(scope.principal, scope.library, true, record.id)
                    .await
                    .unwrap(),
                Some(record)
            );
            owner.shutdown().await.unwrap();
        });
        assert!(std::fs::read(&path).unwrap().as_slice() == changed.as_slice());
        std::fs::write(&path, &*original).unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            assert!(
                owner
                    .client()
                    .admit_http_acquisition(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        request(SOURCE, 100, 2),
                        NonZeroU32::new(4).unwrap()
                    )
                    .await
                    .unwrap()
                    .replayed
            );
            owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn simultaneous_equal_requests_share_one_committed_identity() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let ids = std::thread::scope(|threads| {
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let client = owner.client();
            tasks.push(threads.spawn(move || {
                block_on(client.admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("concurrent").unwrap(),
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap(),
                ))
                .unwrap()
                .record
                .id
            }));
        }
        tasks
            .into_iter()
            .map(|task| task.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(ids.iter().all(|id| *id == ids[0]));
    block_on(owner.shutdown()).unwrap();
    assert_eq!(counts(root.path()), (1, 1, 1));
}

#[cfg(unix)]
#[test]
fn source_key_symlinks_never_follow_or_overwrite_the_target() {
    for present in [false, true] {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("installation");
        std::fs::create_dir(&root).unwrap();
        let (scope, owner) = setup(&root);
        let target = parent.path().join("foreign-key-fixture");
        block_on(async {
            owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("symlink").unwrap(),
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap(),
                )
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
        });
        if present {
            std::fs::rename(root.join("acquisition.key"), &target).unwrap();
        } else {
            std::fs::rename(
                root.join("acquisition.key"),
                parent.path().join("fixture-key-backup"),
            )
            .unwrap();
        }
        let original = Zeroizing::new(if present {
            std::fs::read(&target).unwrap()
        } else {
            Vec::new()
        });
        std::os::unix::fs::symlink(&target, root.join("acquisition.key")).unwrap();
        let owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .admit_http_acquisition(
                        scope.principal,
                        scope.library,
                        true,
                        &AcquisitionKey::parse("symlink").unwrap(),
                        request(SOURCE, 100, 2),
                        NonZeroU32::new(4).unwrap()
                    )
                    .await,
                Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
            );
            owner.shutdown().await.unwrap();
        });
        if present {
            assert!(std::fs::read(&target).unwrap().as_slice() == original.as_slice());
        } else {
            assert!(!target.exists());
        }
        assert_eq!(counts(&root), (1, 1, 1));
    }
}

#[cfg(windows)]
#[test]
#[ignore = "requires file symlink privilege; invoked explicitly by Windows CI"]
fn windows_source_key_symlink_is_rejected() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("installation");
    std::fs::create_dir(&root).unwrap();
    let (scope, owner) = setup(&root);
    let target = parent.path().join("foreign-key-fixture");
    block_on(async {
        owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("symlink").unwrap(),
                request(SOURCE, 100, 2),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(root.join("acquisition.key"), &target).unwrap();
    let original = Zeroizing::new(std::fs::read(&target).unwrap());
    std::os::windows::fs::symlink_file(&target, root.join("acquisition.key")).unwrap();
    let owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse("symlink").unwrap(),
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
        );
        owner.shutdown().await.unwrap();
    });
    assert!(std::fs::read(&target).unwrap().as_slice() == original.as_slice());
    assert_eq!(counts(&root), (1, 1, 1));
}

#[cfg(unix)]
#[test]
fn fifo_key_is_refused_by_an_owned_child_before_its_deadline() {
    use std::process::{Command, Stdio};
    use std::time::Duration;
    use wait_timeout::ChildExt;
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    block_on(async {
        owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("fifo").unwrap(),
                request(SOURCE, 100, 2),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("fixture-key-backup"),
    )
    .unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(root.path().join("acquisition.key"))
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "fixture_fifo_key_admission"])
        .env("TAVIOLO_ACQUISITION_FIXTURE_ROOT", root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let status = child.wait_timeout(Duration::from_secs(20)).unwrap();
    if status.is_none() {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("FIFO fixture exceeded its bounded deadline");
    }
    assert!(status.unwrap().success(), "owned FIFO fixture failed");
    assert_eq!(counts(root.path()), (1, 1, 1));
}

#[cfg(unix)]
#[test]
#[ignore = "owned child fixture, invoked by the bounded FIFO parent"]
fn fixture_fifo_key_admission() {
    let root =
        std::path::PathBuf::from(std::env::var_os("TAVIOLO_ACQUISITION_FIXTURE_ROOT").unwrap());
    let owner = StoreOwner::open(&root, NonZeroU16::new(4).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .admit_http_acquisition(
                    PrincipalId(1),
                    LibraryId(1),
                    true,
                    &AcquisitionKey::parse("fifo").unwrap(),
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn source_and_request_bounds_are_explicit_and_debug_is_redacted() {
    for invalid in [
        "".to_owned(),
        "/relative".to_owned(),
        "ftp://fixture.invalid/a".to_owned(),
        "http://".to_owned(),
        " https://fixture.invalid/a".to_owned(),
        "https://fixture.invalid/a\nsecret".to_owned(),
        format!("https://fixture.invalid/{}", "x".repeat(8192)),
    ] {
        assert_eq!(
            SourceUri::from_owned(invalid).unwrap_err(),
            AcquisitionError::InvalidSource
        );
    }
    for source in [
        SOURCE,
        "https://例え.テスト/图像?签名=fixture",
        "http://[::1]:123/a",
    ] {
        let source = SourceUri::from_owned(source.to_owned()).unwrap();
        assert!(!format!("{source:?}").contains("SECRET"));
        assert!(!format!("{source:?}").contains("fixture-password"));
    }
    for (bytes, attempts) in [(0, 1), (u64::MAX, 1), (1, 0), (1, 65536)] {
        assert_eq!(
            HttpAcquisitionRequest::new(
                SourceUri::from_owned(SOURCE.to_owned()).unwrap(),
                bytes,
                attempts
            )
            .unwrap_err(),
            AcquisitionError::InvalidLimits
        );
    }
    for key in ["", "with spaces", "../private", "line\nsecret"] {
        assert_eq!(
            AcquisitionKey::parse(key).unwrap_err(),
            AcquisitionError::InvalidRequestKey
        );
    }
    assert!(!format!("{:?}", request(SOURCE, 100, 2)).contains("SECRET"));
}

#[test]
fn admission_replays_exact_input_and_conflicts_do_not_change_the_intent() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let client = owner.client();
    let key = AcquisitionKey::parse("first-request").unwrap();
    block_on(async {
        let first = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &key,
                request(SOURCE, 4096, 3),
                NonZeroU32::new(2).unwrap(),
            )
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(
            first.record.snapshot.state,
            JobState::Ready {
                not_before: first.record.created_at
            }
        );
        assert_eq!(first.record.snapshot.attempts, 0);
        let replay = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &key,
                request(SOURCE, 4096, 3),
                NonZeroU32::new(1).unwrap(),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, first.record);
        for different in [
            request("https://fixture.invalid/different", 4096, 3),
            request(SOURCE, 4097, 3),
            request(SOURCE, 4096, 4),
        ] {
            assert_eq!(
                client
                    .admit_http_acquisition(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        different,
                        NonZeroU32::new(2).unwrap()
                    )
                    .await,
                Err(RequestError::Operation(AcquisitionError::Conflict))
            );
        }
        assert_eq!(
            client
                .inspect_acquisition(scope.principal, scope.library, true, first.record.id)
                .await
                .unwrap(),
            Some(first.record)
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1));
}

#[test]
fn current_grant_and_operator_denial_admit_no_key_or_rows() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let client = owner.client();
    let key = AcquisitionKey::parse("denied").unwrap();
    block_on(async {
        assert_eq!(
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    false,
                    &key,
                    request(SOURCE, 10, 1),
                    NonZeroU32::new(2).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        client
            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    request(SOURCE, 10, 1),
                    NonZeroU32::new(2).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            client
                .admit_http_acquisition(
                    PrincipalId(0),
                    LibraryId(u128::MAX),
                    true,
                    &key,
                    request(SOURCE, 10, 1),
                    NonZeroU32::new(2).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
    assert_eq!(counts(root.path()), (0, 0, 0));
}

#[test]
fn queue_ceiling_replays_without_eviction_and_ready_cancel_releases_capacity() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let client = owner.client();
    let one = AcquisitionKey::parse("one").unwrap();
    let two = AcquisitionKey::parse("two").unwrap();
    block_on(async {
        let first = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &one,
                request(SOURCE, 10, 2),
                NonZeroU32::new(1).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &two,
                    request(SOURCE, 10, 2),
                    NonZeroU32::new(1).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Capacity))
        );
        let replay = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &one,
                request(SOURCE, 10, 2),
                NonZeroU32::new(1).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(replay.record, first.record);
        let cancelled = client
            .cancel_acquisition(scope.principal, scope.library, true, first.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cancelled.snapshot.state, JobState::Cancelled);
        assert_eq!(
            client
                .cancel_acquisition(scope.principal, scope.library, true, first.record.id)
                .await
                .unwrap(),
            Some(cancelled)
        );
        let second = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &two,
                request(SOURCE, 10, 2),
                NonZeroU32::new(1).unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(second.record.id, first.record.id);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (2, 2, 1));
}

#[test]
fn committed_source_survives_reopen_without_plaintext_in_database() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let key = AcquisitionKey::parse("persistent").unwrap();
    let first = block_on(async {
        let result = owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &key,
                request(SOURCE, 100, 2),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        result.record
    });
    let bytes = std::fs::read(root.path().join("state.sqlite3")).unwrap();
    assert!(
        !bytes
            .windows(b"SYNTHETIC-URI-SECRET".len())
            .any(|part| part == b"SYNTHETIC-URI-SECRET")
    );
    assert!(
        !bytes
            .windows(b"fixture-password".len())
            .any(|part| part == b"fixture-password")
    );
    let key_bytes = Zeroizing::new(std::fs::read(root.path().join("acquisition.key")).unwrap());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let replay = owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &key,
                request(SOURCE, 100, 2),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, first);
        owner.shutdown().await.unwrap();
    });
    assert!(
        std::fs::read(root.path().join("acquisition.key"))
            .unwrap()
            .as_slice()
            == key_bytes.as_slice()
    );
}

#[test]
fn missing_key_never_regenerates_and_metadata_and_cancellation_remain_available() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let key = AcquisitionKey::parse("restore-key").unwrap();
    let first = block_on(async {
        let result = owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &key,
                request(SOURCE, 100, 2),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        result.record
    });
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("fixture-key-backup"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        assert_eq!(
            client
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    request(SOURCE, 100, 2),
                    NonZeroU32::new(4).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
        );
        assert_eq!(
            client
                .inspect_acquisition(scope.principal, scope.library, true, first.id)
                .await
                .unwrap(),
            Some(first)
        );
        assert!(
            client
                .check_local_authority(scope.principal, scope.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        assert_eq!(
            client
                .cancel_acquisition(scope.principal, scope.library, true, first.id)
                .await
                .unwrap()
                .unwrap()
                .snapshot
                .state,
            JobState::Cancelled
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
    std::fs::rename(
        root.path().join("fixture-key-backup"),
        root.path().join("acquisition.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let replay = owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &key,
                request(SOURCE, 100, 2),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.snapshot.state, JobState::Cancelled);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn identical_keys_are_scoped_and_foreign_jobs_are_not_observable() {
    let root = tempfile::tempdir().unwrap();
    let first_scope =
        provision_local_scope(root.path(), &ProvisioningKey::parse("first").unwrap()).unwrap();
    let second_scope =
        provision_local_scope(root.path(), &ProvisioningKey::parse("second").unwrap()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let key = AcquisitionKey::parse("same-key").unwrap();
    block_on(async {
        let client = owner.client();
        assert!(
            client
                .grant_local_action(
                    first_scope.principal,
                    first_scope.library,
                    Action::CreateJob
                )
                .await
                .unwrap()
        );
        assert!(
            client
                .grant_local_action(
                    second_scope.principal,
                    second_scope.library,
                    Action::CreateJob
                )
                .await
                .unwrap()
        );
        let first = client
            .admit_http_acquisition(
                first_scope.principal,
                first_scope.library,
                true,
                &key,
                request(SOURCE, 100, 2),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        let second = client
            .admit_http_acquisition(
                second_scope.principal,
                second_scope.library,
                true,
                &key,
                request(SOURCE, 100, 2),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(first.record.id, second.record.id);
        assert_eq!(
            client
                .inspect_acquisition(
                    second_scope.principal,
                    second_scope.library,
                    true,
                    first.record.id
                )
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            client
                .cancel_acquisition(
                    second_scope.principal,
                    second_scope.library,
                    true,
                    first.record.id
                )
                .await
                .unwrap(),
            None
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (2, 2, 2));
}
