use sqlx::{ConnectOptions, Connection};
use std::error::Error;
use std::path::Path;
use taviolo_core::security::{Action, LibraryId, PrincipalId};
use taviolo_runtime::persistence::local_authority::{
    AuthorityError, ProvisioningKey, check_local_authority, provision_local_scope,
    revoke_local_grant,
};
use taviolo_runtime::persistence::{StateAuthority, prepare_database};

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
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

fn count(root: &Path, sql: &'static str) -> i64 {
    let authority = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let value = sqlx::query_scalar(sql)
            .fetch_one(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        value
    })
}

fn key(value: &str) -> ProvisioningKey {
    ProvisioningKey::parse(value).unwrap()
}

#[test]
fn local_provisioning_survives_reopen_and_keys_define_distinct_scopes() {
    let root = tempfile::tempdir().unwrap();
    let first = provision_local_scope(root.path(), &key("first")).unwrap();
    assert!(first.principal.0 > 0 && first.principal.0 <= i64::MAX as u128);
    assert!(first.library.0 > 0 && first.library.0 <= i64::MAX as u128);
    {
        let _guard = StateAuthority::try_acquire(root.path()).unwrap();
    }
    assert_eq!(
        provision_local_scope(root.path(), &key("first")).unwrap(),
        first
    );
    let second = provision_local_scope(root.path(), &key("second")).unwrap();
    assert_ne!(first.principal, second.principal);
    assert_ne!(first.library, second.library);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 30);
}

#[test]
fn fresh_check_requires_exact_persisted_scope_action_and_operator_permission() {
    let root = tempfile::tempdir().unwrap();
    let first = provision_local_scope(root.path(), &key("first")).unwrap();
    let second = provision_local_scope(root.path(), &key("second")).unwrap();
    for (principal, library, action, operator, expected) in [
        (
            first.principal,
            first.library,
            Action::ReadCatalogue,
            true,
            true,
        ),
        (
            second.principal,
            first.library,
            Action::ReadCatalogue,
            true,
            false,
        ),
        (
            first.principal,
            second.library,
            Action::ReadCatalogue,
            true,
            false,
        ),
        (
            first.principal,
            first.library,
            Action::CreateJob,
            true,
            false,
        ),
        (
            first.principal,
            first.library,
            Action::ReadCatalogue,
            false,
            false,
        ),
        (
            PrincipalId(i64::MAX as u128),
            first.library,
            Action::ReadCatalogue,
            true,
            false,
        ),
        (
            first.principal,
            LibraryId(i64::MAX as u128),
            Action::ReadCatalogue,
            true,
            false,
        ),
    ] {
        assert_eq!(
            check_local_authority(root.path(), principal, library, action, operator).unwrap(),
            expected
        );
    }
}

#[test]
fn revocation_is_idempotent_and_retry_never_regrants() {
    let root = tempfile::tempdir().unwrap();
    let request = key("stable");
    let scope = provision_local_scope(root.path(), &request).unwrap();
    assert!(
        revoke_local_grant(
            root.path(),
            scope.principal,
            scope.library,
            Action::ReadCatalogue
        )
        .unwrap()
    );
    assert!(
        !revoke_local_grant(
            root.path(),
            scope.principal,
            scope.library,
            Action::ReadCatalogue
        )
        .unwrap()
    );
    assert_eq!(provision_local_scope(root.path(), &request).unwrap(), scope);
    assert!(
        !check_local_authority(
            root.path(),
            scope.principal,
            scope.library,
            Action::ReadCatalogue,
            true
        )
        .unwrap()
    );
}

#[test]
fn revocation_does_not_cross_principal_library_or_action_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let first = provision_local_scope(root.path(), &key("first")).unwrap();
    let second = provision_local_scope(root.path(), &key("second")).unwrap();
    assert!(
        !revoke_local_grant(
            root.path(),
            first.principal,
            first.library,
            Action::CreateJob
        )
        .unwrap()
    );
    assert!(
        !revoke_local_grant(
            root.path(),
            second.principal,
            first.library,
            Action::ReadCatalogue
        )
        .unwrap()
    );
    assert!(
        !revoke_local_grant(
            root.path(),
            first.principal,
            second.library,
            Action::ReadCatalogue
        )
        .unwrap()
    );
    fixture(
        root.path(),
        "INSERT INTO authority_grants VALUES (1, 1, 2);",
    );
    assert!(
        revoke_local_grant(
            root.path(),
            first.principal,
            first.library,
            Action::ReadCatalogue
        )
        .unwrap()
    );
    assert!(
        check_local_authority(
            root.path(),
            first.principal,
            first.library,
            Action::CreateJob,
            true
        )
        .unwrap()
    );
    assert!(
        check_local_authority(
            root.path(),
            second.principal,
            second.library,
            Action::ReadCatalogue,
            true
        )
        .unwrap()
    );
    assert!(
        !check_local_authority(
            root.path(),
            first.principal,
            first.library,
            Action::ReadCatalogue,
            true
        )
        .unwrap()
    );
}

#[test]
fn request_key_bounds_and_diagnostics_are_value_free() {
    for value in [
        "",
        "private invalid key",
        "bad/path",
        "nul-\0suffix",
        "unicode-\u{03bb}",
        &"x".repeat(65),
    ] {
        let error = ProvisioningKey::parse(value).unwrap_err();
        assert!(matches!(error, AuthorityError::InvalidRequestKey));
        assert_eq!(error.to_string(), "invalid local authority request key");
        assert!(error.source().is_none());
    }
    let maximum = "x".repeat(64);
    assert!(ProvisioningKey::parse(&maximum).is_ok());
    let selected = key("sensitive-request-key");
    assert!(!format!("{selected:?}").contains("sensitive"));
}

#[test]
fn impossible_ids_and_operator_denial_short_circuit_without_state_access() {
    let temp = tempfile::tempdir().unwrap();
    let absent = temp.path().join("not-created");
    for (principal, library) in [
        (PrincipalId(0), LibraryId(1)),
        (PrincipalId(1), LibraryId(0)),
        (PrincipalId(u128::MAX), LibraryId(1)),
        (PrincipalId(1), LibraryId(u128::MAX)),
    ] {
        assert!(
            !check_local_authority(&absent, principal, library, Action::ReadCatalogue, true)
                .unwrap()
        );
        assert!(!revoke_local_grant(&absent, principal, library, Action::ReadCatalogue).unwrap());
    }
    assert!(
        !check_local_authority(
            &absent,
            PrincipalId(1),
            LibraryId(1),
            Action::ReadCatalogue,
            false
        )
        .unwrap()
    );
    assert!(!absent.exists());
}

#[test]
fn another_owner_refuses_provisioning_before_database_creation() {
    let root = tempfile::tempdir().unwrap();
    let _owner = StateAuthority::try_acquire(root.path()).unwrap();
    assert!(matches!(
        provision_local_scope(root.path(), &key("request")),
        Err(AuthorityError::Ownership)
    ));
    assert!(!root.path().join("state.sqlite3").exists());
}

#[test]
fn current_only_check_and_revoke_do_not_initialize_an_empty_database() {
    let root = tempfile::tempdir().unwrap();
    assert!(matches!(
        check_local_authority(
            root.path(),
            PrincipalId(1),
            LibraryId(1),
            Action::ReadCatalogue,
            true
        ),
        Err(AuthorityError::Storage)
    ));
    assert!(matches!(
        revoke_local_grant(
            root.path(),
            PrincipalId(1),
            LibraryId(1),
            Action::ReadCatalogue
        ),
        Err(AuthorityError::Storage)
    ));
    assert!(!root.path().join("state.sqlite3").exists());
}

#[test]
fn v1_checks_do_not_migrate_but_provisioning_upgrades() {
    let root = tempfile::tempdir().unwrap();
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        let identity = sqlx::migrate::Migration::new(
            1,
            "database identity".into(),
            sqlx::migrate::MigrationType::Simple,
            sqlx::SqlStr::from_static(include_str!("../migrations/0001_database_identity.sql")),
            false,
        );
        sqlx::migrate::Migrator::with_migrations(vec![identity])
            .run(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
    });
    drop(authority);
    assert!(matches!(
        check_local_authority(
            root.path(),
            PrincipalId(1),
            LibraryId(1),
            Action::ReadCatalogue,
            true
        ),
        Err(AuthorityError::Integrity)
    ));
    assert!(matches!(
        revoke_local_grant(
            root.path(),
            PrincipalId(1),
            LibraryId(1),
            Action::ReadCatalogue
        ),
        Err(AuthorityError::Integrity)
    ));
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM _sqlx_migrations"),
        1
    );
    assert_eq!(
        count(
            root.path(),
            "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'authority_*'"
        ),
        0
    );
    provision_local_scope(root.path(), &key("upgrade")).unwrap();
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 30);
}

#[test]
fn incompatible_histories_fail_closed_without_adding_another_scope() {
    for sql in [
        "PRAGMA application_id=123;",
        "UPDATE _sqlx_migrations SET success=0 WHERE version=1;",
        "INSERT INTO _sqlx_migrations(version,description,success,checksum,execution_time)
         SELECT 31,'future fixture',1,checksum,0 FROM _sqlx_migrations WHERE version=1;",
    ] {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(root.path(), &key("original")).unwrap();
        fixture(root.path(), sql);
        assert!(matches!(
            provision_local_scope(root.path(), &key("rejected")),
            Err(AuthorityError::Integrity)
        ));
        assert!(matches!(
            check_local_authority(
                root.path(),
                scope.principal,
                scope.library,
                Action::ReadCatalogue,
                true
            ),
            Err(AuthorityError::Integrity)
        ));
        assert!(matches!(
            revoke_local_grant(
                root.path(),
                scope.principal,
                scope.library,
                Action::ReadCatalogue
            ),
            Err(AuthorityError::Integrity)
        ));
        assert_eq!(
            count(root.path(), "SELECT count(*) FROM authority_provisioning"),
            1
        );
        assert_eq!(
            count(root.path(), "SELECT count(*) FROM authority_grants"),
            1
        );
    }
}

#[test]
fn statement_failure_rolls_back_the_entire_scope_and_closes() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(
        root.path(),
        "CREATE TRIGGER reject_receipt BEFORE INSERT ON authority_provisioning
        BEGIN SELECT RAISE(ABORT, 'sensitive statement detail'); END;",
    );
    let error = provision_local_scope(root.path(), &key("sensitive-key")).unwrap_err();
    assert_eq!(error, AuthorityError::Storage);
    assert!(error.source().is_none());
    assert!(!format!("{error:?} {error}").contains("sensitive"));
    for sql in [
        "SELECT count(*) FROM authority_principals",
        "SELECT count(*) FROM authority_libraries",
        "SELECT count(*) FROM authority_grants",
        "SELECT count(*) FROM authority_provisioning",
    ] {
        assert_eq!(count(root.path(), sql), 0);
    }
    fixture(root.path(), "DROP TRIGGER reject_receipt;");
    provision_local_scope(root.path(), &key("sensitive-key")).unwrap();
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM authority_provisioning"),
        1
    );
}

#[test]
fn actual_commit_failure_is_uncertain_and_closure_rolls_back_before_retry() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(
        root.path(),
        "CREATE TABLE failure_parent(id INTEGER PRIMARY KEY);
        CREATE TABLE failure_child(parent_id INTEGER REFERENCES failure_parent(id)
            DEFERRABLE INITIALLY DEFERRED);
        CREATE TRIGGER reject_commit AFTER INSERT ON authority_provisioning
            BEGIN INSERT INTO failure_child VALUES (999); END;",
    );
    assert_eq!(
        provision_local_scope(root.path(), &key("commit")),
        Err(AuthorityError::OutcomeUnknown)
    );
    for sql in [
        "SELECT count(*) FROM authority_principals",
        "SELECT count(*) FROM authority_libraries",
        "SELECT count(*) FROM authority_grants",
        "SELECT count(*) FROM authority_provisioning",
        "SELECT count(*) FROM failure_child",
    ] {
        assert_eq!(count(root.path(), sql), 0);
    }
    fixture(root.path(), "DROP TRIGGER reject_commit;");
    provision_local_scope(root.path(), &key("commit")).unwrap();
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM authority_provisioning"),
        1
    );
}

#[test]
fn committed_ids_are_not_reused_and_exhausted_allocation_does_not_fall_back() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(
        root.path(),
        "INSERT INTO authority_principals DEFAULT VALUES;
        DELETE FROM authority_principals;",
    );
    let scope = provision_local_scope(root.path(), &key("after-delete")).unwrap();
    assert_eq!(scope.principal, PrincipalId(2));
    fixture(
        root.path(),
        "INSERT INTO authority_principals VALUES (9223372036854775807);",
    );
    assert_eq!(
        provision_local_scope(root.path(), &key("exhausted")),
        Err(AuthorityError::Storage)
    );
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM authority_provisioning"),
        1
    );
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM authority_libraries"),
        1
    );
}

#[test]
fn library_exhaustion_rolls_back_a_new_principal() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    fixture(
        root.path(),
        "INSERT INTO authority_libraries VALUES (9223372036854775807);",
    );
    assert_eq!(
        provision_local_scope(root.path(), &key("exhausted")),
        Err(AuthorityError::Storage)
    );
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM authority_principals"),
        0
    );
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM authority_provisioning"),
        0
    );
}

#[test]
fn schema_rejects_invalid_identity_key_foreign_key_and_action_values() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(root.path(), &key("valid")).unwrap();
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        for sql in [
            "INSERT INTO authority_principals VALUES (0)",
            "INSERT INTO authority_principals VALUES (-1)",
            "INSERT INTO authority_principals VALUES ('not-an-id')",
            "INSERT INTO authority_grants VALUES (999, 999, 1)",
            "INSERT INTO authority_grants VALUES (1, 1, 9)",
            "DELETE FROM authority_principals WHERE id=1",
            "DELETE FROM authority_libraries WHERE id=1",
        ] {
            assert!(
                sqlx::raw_sql(sql).execute(&mut connection).await.is_err(),
                "{sql}"
            );
        }
        for value in [
            "",
            "bad key",
            "nul-\0suffix",
            "unicode-\u{03bb}",
            &"x".repeat(65),
        ] {
            assert!(
                sqlx::query("UPDATE authority_provisioning SET request_key=?")
                    .bind(value)
                    .execute(&mut connection)
                    .await
                    .is_err()
            );
        }
        connection.close().await.unwrap();
    });
    drop(authority);
    let case_distinct = provision_local_scope(root.path(), &key("Valid")).unwrap();
    assert_ne!(case_distinct, scope);
    provision_local_scope(root.path(), &key(&"x".repeat(64))).unwrap();
}

#[test]
fn all_error_classifications_drop_raw_sources_and_values() {
    use taviolo_runtime::persistence::{DatabaseError, OwnershipError};
    for (original, expected) in [
        (
            DatabaseError::Ownership(OwnershipError::Io(std::io::Error::other("sensitive"))),
            AuthorityError::Ownership,
        ),
        (
            DatabaseError::HostThread(std::io::Error::other("sensitive")),
            AuthorityError::HostThread,
        ),
        (
            DatabaseError::Sqlite(sqlx::Error::Io(std::io::Error::other("sensitive"))),
            AuthorityError::Storage,
        ),
        (
            DatabaseError::Migration(sqlx::migrate::MigrateError::Source(
                std::io::Error::other("sensitive").into(),
            )),
            AuthorityError::Integrity,
        ),
        (DatabaseError::NativeMismatch, AuthorityError::Integrity),
        (
            DatabaseError::ConfigurationMismatch,
            AuthorityError::Integrity,
        ),
        (DatabaseError::ForeignDatabase, AuthorityError::Integrity),
        (DatabaseError::Integrity, AuthorityError::Integrity),
        (
            DatabaseError::ShutdownUnconfirmed,
            AuthorityError::ShutdownUnconfirmed,
        ),
        (
            DatabaseError::WorkerPanicked,
            AuthorityError::WorkerPanicked,
        ),
    ] {
        let error = AuthorityError::from(original);
        assert_eq!(error, expected);
        assert!(error.source().is_none());
        assert!(!format!("{error:?} {error}").contains("sensitive"));
    }
    for (error, expected) in [
        (
            AuthorityError::InvalidRequestKey,
            "invalid local authority request key",
        ),
        (
            AuthorityError::Ownership,
            "local authority ownership failed",
        ),
        (
            AuthorityError::HostThread,
            "local authority owner initialization failed",
        ),
        (AuthorityError::Storage, "local authority storage failed"),
        (
            AuthorityError::Integrity,
            "local authority state is incompatible",
        ),
        (
            AuthorityError::OutcomeUnknown,
            "local authority outcome unknown; inspect or retry the same operation",
        ),
        (
            AuthorityError::ShutdownUnconfirmed,
            "local authority shutdown unconfirmed; process restart required",
        ),
        (
            AuthorityError::WorkerPanicked,
            "local authority worker panicked; process restart may be required",
        ),
    ] {
        assert_eq!(error.to_string(), expected);
        assert!(error.source().is_none());
    }
}

struct RunningChild(Option<std::process::Child>);

impl Drop for RunningChild {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn run_child(root: &Path, mode: &str) {
    use std::process::{Command, Stdio};
    use std::time::Duration;
    use wait_timeout::ChildExt;

    let mut running = RunningChild(Some(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "local_authority_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAVIOLO_LOCAL_AUTHORITY_TEST_ROOT", root)
            .env("TAVIOLO_LOCAL_AUTHORITY_TEST_MODE", mode)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    ));
    running
        .0
        .as_mut()
        .unwrap()
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .expect("authority fixture exceeded its process deadline");
    let output = running.0.take().unwrap().wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "authority child mode {mode} failed"
    );
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("1 passed; 0 failed; 0 ignored;"),
        "child must execute exactly its expected fixture"
    );
}

#[test]
fn independent_processes_persist_retry_and_revocation_without_duplicate_scopes() {
    let root = tempfile::tempdir().unwrap();
    run_child(root.path(), "provision");
    let scope = provision_local_scope(root.path(), &key("process-retry")).unwrap();
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM authority_provisioning"),
        1
    );
    run_child(root.path(), "revoke");
    run_child(root.path(), "check-retry");
    assert!(
        !check_local_authority(
            root.path(),
            scope.principal,
            scope.library,
            Action::ReadCatalogue,
            true
        )
        .unwrap()
    );
    assert_eq!(
        count(root.path(), "SELECT count(*) FROM authority_provisioning"),
        1
    );
}

#[test]
fn failed_real_authority_open_retains_ownership_only_until_process_exit() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("state.sqlite3"), b"not a database").unwrap();
    run_child(root.path(), "failed-open");
    let _next = StateAuthority::try_acquire(root.path()).unwrap();
    assert_eq!(
        std::fs::read(root.path().join("state.sqlite3")).unwrap(),
        b"not a database"
    );
}

#[test]
#[ignore = "IPC entry point explicitly executed by local-authority parent tests"]
fn local_authority_child() {
    use taviolo_runtime::persistence::OwnershipError;

    let root = std::env::var_os("TAVIOLO_LOCAL_AUTHORITY_TEST_ROOT").unwrap();
    let root = Path::new(&root);
    let mode = std::env::var("TAVIOLO_LOCAL_AUTHORITY_TEST_MODE").unwrap();
    let request = key("process-retry");
    if mode == "failed-open" {
        assert_eq!(
            provision_local_scope(root, &request),
            Err(AuthorityError::ShutdownUnconfirmed)
        );
        assert!(matches!(
            StateAuthority::try_acquire(root),
            Err(OwnershipError::AlreadyOwned)
        ));
        return;
    }
    let scope = provision_local_scope(root, &request).unwrap();
    match mode.as_str() {
        "provision" => assert!(
            check_local_authority(
                root,
                scope.principal,
                scope.library,
                Action::ReadCatalogue,
                true
            )
            .unwrap()
        ),
        "revoke" => assert!(
            revoke_local_grant(root, scope.principal, scope.library, Action::ReadCatalogue)
                .unwrap()
        ),
        "check-retry" => assert!(
            !check_local_authority(
                root,
                scope.principal,
                scope.library,
                Action::ReadCatalogue,
                true
            )
            .unwrap()
        ),
        _ => panic!("unknown fixture mode"),
    }
}
