use sqlx::{ConnectOptions, Connection};
use std::error::Error;
use std::path::Path;
use taviolo_core::policy::ProfileError;
use taviolo_core::security::LibraryId;
use taviolo_runtime::persistence::StateAuthority;
use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};
use taviolo_runtime::persistence::local_profiles::{
    ProfileKey, ProfileStoreError, ProfileValueSource, explain_local_profile, revise_local_profile,
};
use taviolo_runtime::persistence::prepare_database;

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
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
}

fn revision_count(root: &Path) -> i64 {
    let authority = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let count = sqlx::query_scalar("SELECT count(*) FROM local_profile_revisions")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        count
    })
}

fn key(value: &str) -> ProfileKey {
    ProfileKey::parse(value).unwrap()
}

fn library(root: &std::path::Path, value: &str) -> LibraryId {
    provision_local_scope(root, &ProvisioningKey::parse(value).unwrap())
        .unwrap()
        .library
}

#[test]
fn revision_retries_return_the_original_immutable_snapshot_not_the_latest_head() {
    let root = tempfile::tempdir().unwrap();
    let library = library(root.path(), "first");
    let first = revise_local_profile(root.path(), library, &key("normal"), 0, 3).unwrap();
    assert_eq!(first.revision, 1);
    assert_eq!(first.parallelism.get(), 3);
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 0, 3),
        Ok(first)
    );
    let second = revise_local_profile(root.path(), library, &key("normal"), 1, 5).unwrap();
    assert_eq!(second.revision, 2);
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 0, 3),
        Ok(first)
    );
    let first_again =
        explain_local_profile(root.path(), library, &key("normal"), 1, None, 8).unwrap();
    assert_eq!(first_again.snapshot, first);
    assert_eq!(first_again.effective_parallelism.get(), 3);
    assert_eq!(first_again.source, ProfileValueSource::StoredRevision);
    assert_eq!(first_again.operator_ceiling.get(), 8);
    let _owned_again = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn a_different_payload_or_unobserved_head_conflicts_without_replacing_history() {
    let root = tempfile::tempdir().unwrap();
    let library = library(root.path(), "first");
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 1, 3),
        Err(ProfileStoreError::Conflict)
    );
    let first = revise_local_profile(root.path(), library, &key("normal"), 0, 3).unwrap();
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 0, 4),
        Err(ProfileStoreError::Conflict)
    );
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 3, 3),
        Err(ProfileStoreError::Conflict)
    );
    assert_eq!(
        explain_local_profile(root.path(), library, &key("normal"), 1, None, 8)
            .unwrap()
            .snapshot,
        first
    );
}

#[test]
fn library_key_case_and_exact_revision_select_separate_local_storage() {
    let root = tempfile::tempdir().unwrap();
    let first = library(root.path(), "first");
    let second = library(root.path(), "second");
    for (library, profile, parallelism) in [
        (first, "normal", 3),
        (second, "normal", 7),
        (first, "Normal", 9),
    ] {
        revise_local_profile(root.path(), library, &key(profile), 0, parallelism).unwrap();
    }
    for (library, profile, expected) in [
        (first, "normal", 3),
        (second, "normal", 7),
        (first, "Normal", 9),
    ] {
        assert_eq!(
            explain_local_profile(root.path(), library, &key(profile), 1, None, 12)
                .unwrap()
                .effective_parallelism
                .get(),
            expected
        );
    }
    for (library, profile, revision) in [
        (first, "absent", 1),
        (first, "normal", 2),
        (LibraryId(i64::MAX as u128), "normal", 1),
    ] {
        assert_eq!(
            explain_local_profile(root.path(), library, &key(profile), revision, None, 12),
            Err(ProfileStoreError::NotFound)
        );
    }
}

#[test]
fn explanation_rechecks_current_ceiling_and_explains_explicit_replacement() {
    let root = tempfile::tempdir().unwrap();
    let library = library(root.path(), "first");
    let stored = revise_local_profile(root.path(), library, &key("normal"), 0, 6).unwrap();
    assert_eq!(
        explain_local_profile(root.path(), library, &key("normal"), 1, None, 4),
        Err(ProfileStoreError::Policy(ProfileError::ExceedsCeiling {
            requested: 6,
            ceiling: 4
        }))
    );
    let explained =
        explain_local_profile(root.path(), library, &key("normal"), 1, Some(3), 4).unwrap();
    assert_eq!(explained.snapshot, stored);
    assert_eq!(explained.effective_parallelism.get(), 3);
    assert_eq!(explained.source, ProfileValueSource::ExplicitOverride);
    assert_eq!(explained.operator_ceiling.get(), 4);
    assert_eq!(
        explain_local_profile(root.path(), library, &key("normal"), 1, Some(9), 4),
        Err(ProfileStoreError::Policy(ProfileError::ExceedsCeiling {
            requested: 9,
            ceiling: 4
        }))
    );
    assert_eq!(
        explain_local_profile(root.path(), library, &key("normal"), 1, None, 8)
            .unwrap()
            .snapshot,
        stored
    );
}

#[test]
fn impossible_ids_versions_and_policy_fail_before_any_state_io() {
    let root = tempfile::tempdir().unwrap().path().join("missing");
    for library in [LibraryId(0), LibraryId(u128::MAX)] {
        assert_eq!(
            revise_local_profile(&root, library, &key("normal"), 0, 3),
            Err(ProfileStoreError::InvalidRequest)
        );
        assert_eq!(
            explain_local_profile(&root, library, &key("normal"), 1, None, 4),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    for expected in [i64::MAX as u64, u64::MAX] {
        assert_eq!(
            revise_local_profile(&root, LibraryId(1), &key("normal"), expected, 3),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    for revision in [0, u64::MAX] {
        assert_eq!(
            explain_local_profile(&root, LibraryId(1), &key("normal"), revision, None, 4),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    assert_eq!(
        revise_local_profile(&root, LibraryId(1), &key("normal"), 0, 0),
        Err(ProfileStoreError::Policy(ProfileError::Zero))
    );
    assert_eq!(
        explain_local_profile(&root, LibraryId(1), &key("normal"), 1, Some(0), 0),
        Err(ProfileStoreError::Policy(ProfileError::InvalidCeiling))
    );
    assert_eq!(
        explain_local_profile(&root, LibraryId(1), &key("normal"), 1, Some(0), 4),
        Err(ProfileStoreError::Policy(ProfileError::Zero))
    );
    assert!(!root.exists());
}

#[test]
fn keys_are_bounded_ascii_case_sensitive_and_redacted() {
    for value in [
        "",
        " ",
        "a/b",
        "a\0b",
        "private\nvalue",
        "caf\u{e9}",
        &"a".repeat(65),
    ] {
        assert_eq!(
            ProfileKey::parse(value).unwrap_err(),
            ProfileStoreError::InvalidProfileKey
        );
    }
    for value in ["normal", "Normal", "a.A_0-9", &"a".repeat(64)] {
        let parsed = key(value);
        assert_eq!(format!("{parsed:?}"), "ProfileKey([REDACTED])");
    }
}

#[test]
fn current_database_and_exclusive_root_are_required_without_creation_fallback() {
    let root = tempfile::tempdir().unwrap();
    assert_eq!(
        revise_local_profile(root.path(), LibraryId(1), &key("normal"), 0, 3),
        Err(ProfileStoreError::Storage)
    );
    assert_eq!(
        explain_local_profile(root.path(), LibraryId(1), &key("normal"), 1, None, 4),
        Err(ProfileStoreError::Storage)
    );
    assert!(!root.path().join("state.sqlite3").exists());
    let library = library(root.path(), "first");
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 0, 3),
        Err(ProfileStoreError::Ownership)
    );
    assert_eq!(
        explain_local_profile(root.path(), library, &key("normal"), 1, None, 4),
        Err(ProfileStoreError::Ownership)
    );
}

#[test]
fn profile_errors_retain_no_keys_paths_or_raw_error_sources() {
    for error in [
        ProfileStoreError::InvalidProfileKey,
        ProfileStoreError::InvalidRequest,
        ProfileStoreError::NotFound,
        ProfileStoreError::Conflict,
        ProfileStoreError::Policy(ProfileError::Zero),
        ProfileStoreError::Policy(ProfileError::InvalidCeiling),
        ProfileStoreError::Policy(ProfileError::ExceedsCeiling {
            requested: 9,
            ceiling: 4,
        }),
        ProfileStoreError::Ownership,
        ProfileStoreError::HostThread,
        ProfileStoreError::Storage,
        ProfileStoreError::Integrity,
        ProfileStoreError::OutcomeUnknown,
        ProfileStoreError::ShutdownUnconfirmed,
        ProfileStoreError::WorkerPanicked,
    ] {
        assert!(error.source().is_none());
        let display = error.to_string();
        assert!(display.starts_with("local profile "));
        assert!(!display.contains("sensitive"));
        assert!(!display.contains("SELECT"));
    }
}

#[test]
fn unknown_library_and_gapped_revision_do_not_create_history() {
    let root = tempfile::tempdir().unwrap();
    let library = library(root.path(), "first");
    assert_eq!(
        revise_local_profile(root.path(), LibraryId(999), &key("normal"), 0, 3),
        Err(ProfileStoreError::NotFound)
    );
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), i64::MAX as u64 - 1, 3),
        Err(ProfileStoreError::Conflict)
    );
    assert_eq!(revision_count(root.path()), 0);
    let first = revise_local_profile(root.path(), library, &key("normal"), 0, u16::MAX).unwrap();
    assert_eq!(first.parallelism.get(), u16::MAX);
    assert_eq!(
        explain_local_profile(
            root.path(),
            library,
            &key("normal"),
            i64::MAX as u64,
            None,
            1
        ),
        Err(ProfileStoreError::NotFound)
    );
    assert_eq!(
        explain_local_profile(root.path(), library, &key("normal"), 1, Some(1), 1)
            .unwrap()
            .effective_parallelism
            .get(),
        1
    );
    assert_eq!(revision_count(root.path()), 1);
}

#[test]
fn statement_failure_rolls_back_and_same_target_can_succeed_after_repair() {
    let root = tempfile::tempdir().unwrap();
    let library = library(root.path(), "first");
    fixture(
        root.path(),
        "CREATE TRIGGER reject_profile BEFORE INSERT ON local_profile_revisions BEGIN SELECT RAISE(ABORT, 'sensitive-profile-detail'); END;",
    );
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 0, 3),
        Err(ProfileStoreError::Storage)
    );
    assert_eq!(revision_count(root.path()), 0);
    fixture(root.path(), "DROP TRIGGER reject_profile;");
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 0, 3)
            .unwrap()
            .revision,
        1
    );
    assert_eq!(revision_count(root.path()), 1);
}

#[test]
fn failed_deferred_commit_is_unknown_and_closed_before_retry() {
    let root = tempfile::tempdir().unwrap();
    let library = library(root.path(), "first");
    fixture(root.path(), "CREATE TABLE fixture_parent(id INTEGER PRIMARY KEY);
        CREATE TABLE fixture_child(parent_id INTEGER REFERENCES fixture_parent(id) DEFERRABLE INITIALLY DEFERRED);
        CREATE TRIGGER reject_commit AFTER INSERT ON local_profile_revisions BEGIN INSERT INTO fixture_child VALUES (999); END;");
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 0, 3),
        Err(ProfileStoreError::OutcomeUnknown)
    );
    assert_eq!(revision_count(root.path()), 0);
    fixture(root.path(), "DROP TRIGGER reject_commit;");
    let snapshot = revise_local_profile(root.path(), library, &key("normal"), 0, 3).unwrap();
    assert_eq!(snapshot.revision, 1);
    assert_eq!(
        revise_local_profile(root.path(), library, &key("normal"), 0, 3),
        Ok(snapshot)
    );
}

#[test]
fn history_is_sequential_immutable_and_constrained_in_the_actual_database() {
    let root = tempfile::tempdir().unwrap();
    let library = library(root.path(), "first");
    let first = revise_local_profile(root.path(), library, &key("normal"), 0, 3).unwrap();
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for statement in [
            "UPDATE local_profile_revisions SET parallelism=4",
            "DELETE FROM local_profile_revisions",
            "INSERT OR REPLACE INTO local_profile_revisions VALUES (1,'normal',1,1,4)",
            "INSERT INTO local_profile_revisions VALUES (1,'normal',1,1,3)",
            "INSERT INTO local_profile_revisions VALUES (1,'normal',3,1,3)",
            "INSERT INTO local_profile_revisions VALUES (1,'other',0,1,3)",
            "INSERT INTO local_profile_revisions VALUES (1,'other',1,2,3)",
            "INSERT INTO local_profile_revisions VALUES (1,'other',1,1,0)",
            "INSERT INTO local_profile_revisions VALUES (1,'other',1,1,65536)",
            "INSERT INTO local_profile_revisions VALUES (999,'other',1,1,3)",
            "INSERT INTO local_profile_revisions VALUES (1,'other',1,1,3.5)",
        ] {
            assert!(
                sqlx::query(statement)
                    .execute(&mut connection)
                    .await
                    .is_err(),
                "{statement}"
            );
        }
        for invalid_key in ["", "a/b", "a\0b", "caf\u{e9}", &"a".repeat(65)] {
            assert!(
                sqlx::query("INSERT INTO local_profile_revisions VALUES (1,?,1,1,3)")
                    .bind(invalid_key)
                    .execute(&mut connection)
                    .await
                    .is_err()
            );
        }
        connection.close().await.unwrap();
    });
    drop(authority);
    assert_eq!(revision_count(root.path()), 1);
    assert_eq!(
        explain_local_profile(root.path(), library, &key("normal"), 1, None, 4)
            .unwrap()
            .snapshot,
        first
    );
}

#[test]
fn v2_profile_operations_refuse_pending_history_until_explicit_preparation() {
    let root = tempfile::tempdir().unwrap();
    let history: Vec<_> = [
        (
            1,
            "database identity",
            include_str!("../migrations/0001_database_identity.sql"),
        ),
        (
            2,
            "local authority",
            include_str!("../migrations/0002_local_authority.sql"),
        ),
    ]
    .into_iter()
    .map(|(version, description, sql)| {
        sqlx::migrate::Migration::new(
            version,
            description.into(),
            sqlx::migrate::MigrationType::Simple,
            sqlx::SqlStr::from_static(sql),
            false,
        )
    })
    .collect();
    let checksums: Vec<_> = history
        .iter()
        .map(|entry| entry.checksum.to_vec())
        .collect();
    {
        let authority = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .create_if_missing(true)
                .connect()
                .await
                .unwrap();
            sqlx::migrate::Migrator::with_migrations(history)
                .run(&mut connection)
                .await
                .unwrap();
            sqlx::raw_sql("INSERT INTO authority_principals DEFAULT VALUES; INSERT INTO authority_libraries DEFAULT VALUES; INSERT INTO authority_grants VALUES(1,1,1); INSERT INTO authority_provisioning VALUES('existing',1,1);").execute(&mut connection).await.unwrap();
            connection.close().await.unwrap();
        });
    }
    assert_eq!(
        revise_local_profile(root.path(), LibraryId(1), &key("normal"), 0, 3),
        Err(ProfileStoreError::Integrity)
    );
    assert_eq!(
        explain_local_profile(root.path(), LibraryId(1), &key("normal"), 1, None, 4),
        Err(ProfileStoreError::Integrity)
    );
    {
        let authority = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let before: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            assert_eq!(before, 2);
            let objects: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'local_profile_*'",
            )
            .fetch_one(&mut connection)
            .await
            .unwrap();
            assert_eq!(objects, 0);
            connection.close().await.unwrap();
        });
    }
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 19);
    let existing =
        provision_local_scope(root.path(), &ProvisioningKey::parse("existing").unwrap()).unwrap();
    assert_eq!(existing.library, LibraryId(1));
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let after: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT checksum FROM _sqlx_migrations WHERE version <= 2 ORDER BY version",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        assert_eq!(after, checksums);
        connection.close().await.unwrap();
    });
    drop(authority);
    assert_eq!(
        revise_local_profile(root.path(), existing.library, &key("normal"), 0, 3)
            .unwrap()
            .revision,
        1
    );
}
