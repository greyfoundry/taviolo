use super::*;
use sqlx::{ConnectOptions, Connection};
use taviolo_runtime::persistence::{
    StateAuthority, acquisitions::AcquisitionError, store::RequestError,
};

fn raw(root: &std::path::Path, sql: &str) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        // Constructed only from the fixed owned fixture table/action cases below.
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
}
fn counts(root: &std::path::Path) -> (Vec<i64>, Vec<(String, i64)>) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let mut rows = Vec::new();
        for table in [
            "discovery_sources",
            "discovery_source_aliases",
            "discovery_cycles",
            "recurring_pages",
            "recurring_item_charges",
            "acquisition_state",
            "acquisition_jobs",
            "acquisition_inputs",
            "discovery_feed_configurations",
            "discovery_feed_configuration_heads",
        ] {
            rows.push(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("SELECT count(*) FROM {table}"))
                    .build_query_scalar()
                    .fetch_one(&mut c)
                    .await
                    .unwrap(),
            );
        }
        let sequences = sqlx::query_as("SELECT name,seq FROM sqlite_sequence ORDER BY name")
            .fetch_all(&mut c)
            .await
            .unwrap();
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        (rows, sequences)
    })
}
#[test]
fn failed_or_ignored_configuration_and_head_projection_rollback_complete_revision_and_retry_without_lost_history()
 {
    for stage in ["record", "initial-head", "later-head"] {
        for ignore in [false, true] {
            let (root, scope, owner, source) = fixture();
            let expected = if stage == "later-head" {
                block_on(owner.client().revise_feed_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    input("original", 65536),
                ))
                .unwrap();
                1
            } else {
                0
            };
            block_on(owner.shutdown()).unwrap();
            let before = counts(root.path());
            let action = if ignore {
                "IGNORE"
            } else {
                "ABORT,'owned configuration write fixture'"
            };
            let target = match stage {
                "record" => "INSERT ON discovery_feed_configurations",
                "initial-head" => "INSERT ON discovery_feed_configuration_heads",
                _ => "UPDATE ON discovery_feed_configuration_heads",
            };
            raw(
                root.path(),
                &format!(
                    "CREATE TRIGGER owned_feed_write BEFORE {target} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            let result = block_on(owner.client().revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                expected,
                input("next", 131072),
            ));
            assert!(
                matches!(
                    result,
                    Err(RequestError::Operation(
                        AcquisitionError::Storage | AcquisitionError::Integrity
                    ))
                ),
                "{stage} ignore={ignore}: {result:?}"
            );
            block_on(owner.shutdown()).unwrap();
            assert_eq!(counts(root.path()), before, "{stage} ignore={ignore}");
            raw(root.path(), "DROP TRIGGER owned_feed_write;");
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                let saved = c
                    .revise_feed_source_configuration(
                        scope.principal,
                        scope.library,
                        true,
                        source,
                        expected,
                        input("next", 131072),
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                assert_eq!(saved.configuration.reference.revision.get(), expected + 1);
                if expected == 1 {
                    let old = c
                        .revise_feed_source_configuration(
                            scope.principal,
                            scope.library,
                            true,
                            source,
                            0,
                            input("original", 65536),
                        )
                        .await
                        .unwrap();
                    assert!(old.replayed);
                    assert!(!old.configuration.current);
                }
            });
            block_on(owner.shutdown()).unwrap();
        }
    }
}
#[test]
fn uncertain_configuration_commit_replaces_connection_and_reopens_with_original_head_and_same_retry_contract()
 {
    for expected in [0, 1] {
        let (root, scope, owner, source) = fixture();
        if expected == 1 {
            block_on(owner.client().revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("original", 65536),
            ))
            .unwrap();
        }
        block_on(owner.shutdown()).unwrap();
        let before = counts(root.path());
        raw(
            root.path(),
            "CREATE TABLE owned_feed_commit_fixture(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER owned_feed_unknown AFTER INSERT ON discovery_feed_configurations BEGIN INSERT INTO owned_feed_commit_fixture VALUES(9223372036854775807); END;",
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.revise_feed_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    expected,
                    input("next", 131072)
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::OutcomeUnknown)
            );
            let read = c
                .inspect_feed_source_configuration_head(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                )
                .await
                .unwrap();
            assert_eq!(
                read.map(|v| v.reference.revision.get()),
                if expected == 0 { None } else { Some(1) }
            );
        });
        block_on(owner.shutdown()).unwrap();
        assert_eq!(counts(root.path()), before);
        raw(root.path(), "DROP TRIGGER owned_feed_unknown;");
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let saved = block_on(owner.client().revise_feed_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            expected,
            input("next", 131072),
        ))
        .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.configuration.reference.revision.get(), expected + 1);
        block_on(owner.shutdown()).unwrap();
    }
}
#[test]
fn native_configuration_rows_and_heads_are_immutable_retained_and_not_replaceable() {
    let (root, scope, owner, source) = fixture();
    block_on(owner.client().revise_feed_source_configuration(
        scope.principal,
        scope.library,
        true,
        source,
        0,
        input("original", 65536),
    ))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    let before = counts(root.path());
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for statement in [
            "UPDATE discovery_feed_configurations SET max_bytes=max_bytes",
            "DELETE FROM discovery_feed_configurations",
            "INSERT OR REPLACE INTO discovery_feed_configurations SELECT * FROM discovery_feed_configurations",
            "UPDATE discovery_feed_configuration_heads SET current_revision=current_revision",
            "DELETE FROM discovery_feed_configuration_heads",
            "INSERT OR REPLACE INTO discovery_feed_configuration_heads SELECT * FROM discovery_feed_configuration_heads",
        ] {
            assert!(sqlx::raw_sql(statement).execute(&mut c).await.is_err());
        }
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(counts(root.path()), before);
}
#[test]
#[ignore = "owned committed feed configuration fixture invoked and killed by bounded parent"]
fn committed_feed_configuration_child() {
    use std::io::Write;
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_FEED_CONFIG_ROOT").unwrap());
    let (scope, owner, source) = fixture_at(&root);
    for (expected, version, bytes) in [(0, "first", 65536), (1, "second", 131072)] {
        block_on(owner.client().revise_feed_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            expected,
            input(version, bytes),
        ))
        .unwrap();
    }
    let mut marker = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(root.join("feed-config-checkpoint.pending"))
        .unwrap();
    marker
        .write_all(
            &serde_json::to_vec(&[
                scope.principal.0 as u64,
                scope.library.0 as u64,
                source.get(),
            ])
            .unwrap(),
        )
        .unwrap();
    marker.sync_all().unwrap();
    drop(marker);
    std::fs::rename(
        root.join("feed-config-checkpoint.pending"),
        root.join("feed-config-checkpoint"),
    )
    .unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
#[test]
fn actual_killed_owner_recovers_original_private_input_and_later_head_without_jobs_or_retargeting()
{
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_core::security::{LibraryId, PrincipalId};
    use taviolo_runtime::persistence::acquisitions::DiscoverySourceId;
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let mut child = Child(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recovery::committed_feed_configuration_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAVIOLO_FEED_CONFIG_ROOT", root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let marker = root.path().join("feed-config-checkpoint");
    while !marker.exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned configuration child exited before checkpoint"
        );
        assert!(
            Instant::now() < deadline,
            "owned configuration checkpoint deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let bytes = std::fs::read(marker).unwrap();
    assert!(bytes.len() <= 256);
    let [p, l, s]: [u64; 3] = serde_json::from_slice(&bytes).unwrap();
    let (principal, library, source) = (
        PrincipalId(u128::from(p)),
        LibraryId(u128::from(l)),
        DiscoverySourceId::from_u64(s).unwrap(),
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let first = c
            .revise_feed_source_configuration(
                principal,
                library,
                true,
                source,
                0,
                input("first", 65536),
            )
            .await
            .unwrap();
        assert!(first.replayed);
        assert!(!first.configuration.current);
        let second = c
            .revise_feed_source_configuration(
                principal,
                library,
                true,
                source,
                1,
                input("second", 131072),
            )
            .await
            .unwrap();
        assert!(second.replayed);
        assert!(second.configuration.current);
        let resolved = c
            .resolve_feed_source_configuration(
                principal,
                library,
                true,
                first.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.document.expose_secret(),
            "https://feed.example.test/input.xml?owned-private-first"
        );
        assert!(
            c.list_http_acquisitions(principal, library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
    });
    block_on(owner.shutdown()).unwrap();
}
