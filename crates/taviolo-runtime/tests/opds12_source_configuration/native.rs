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
            "discovery_opds12_configurations",
            "discovery_opds12_configuration_heads",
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
fn opds12_failed_or_ignored_configuration_and_head_projection_rollback_complete_revision_and_retry_without_lost_history()
 {
    for stage in ["record", "initial-head", "later-head"] {
        for ignore in [false, true] {
            let (root, scope, owner, source) = fixture();
            let expected = if stage == "later-head" {
                block_on(owner.client().revise_opds12_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    configured("original", 65536),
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
                "record" => "INSERT ON discovery_opds12_configurations",
                "initial-head" => "INSERT ON discovery_opds12_configuration_heads",
                _ => "UPDATE ON discovery_opds12_configuration_heads",
            };
            raw(
                root.path(),
                &format!(
                    "CREATE TRIGGER owned_opds12_write BEFORE {target} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            let result = block_on(owner.client().revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                expected,
                configured("next", 131072),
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
            raw(root.path(), "DROP TRIGGER owned_opds12_write;");
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                let saved = c
                    .revise_opds12_source_configuration(
                        scope.principal,
                        scope.library,
                        true,
                        source,
                        expected,
                        configured("next", 131072),
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                assert_eq!(saved.configuration.reference.revision.get(), expected + 1);
                if expected == 1 {
                    let old = c
                        .revise_opds12_source_configuration(
                            scope.principal,
                            scope.library,
                            true,
                            source,
                            0,
                            configured("original", 65536),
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
fn opds12_uncertain_configuration_commit_replaces_connection_and_reopens_with_original_head_and_same_retry_contract()
 {
    for expected in [0, 1] {
        let (root, scope, owner, source) = fixture();
        if expected == 1 {
            block_on(owner.client().revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                configured("original", 65536),
            ))
            .unwrap();
        }
        block_on(owner.shutdown()).unwrap();
        let before = counts(root.path());
        raw(
            root.path(),
            "CREATE TABLE owned_opds12_commit_fixture(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER owned_opds12_unknown AFTER INSERT ON discovery_opds12_configurations BEGIN INSERT INTO owned_opds12_commit_fixture VALUES(9223372036854775807); END;",
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.revise_opds12_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    expected,
                    configured("next", 131072)
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::OutcomeUnknown)
            );
            let read = c
                .inspect_opds12_source_configuration_head(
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
        raw(root.path(), "DROP TRIGGER owned_opds12_unknown;");
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let saved = block_on(owner.client().revise_opds12_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            expected,
            configured("next", 131072),
        ))
        .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.configuration.reference.revision.get(), expected + 1);
        block_on(owner.shutdown()).unwrap();
    }
}
#[test]
fn opds12_native_configuration_rows_and_heads_are_immutable_retained_and_not_replaceable() {
    let (root, scope, owner, source) = fixture();
    block_on(owner.client().revise_opds12_source_configuration(
        scope.principal,
        scope.library,
        true,
        source,
        0,
        configured("original", 65536),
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
            "UPDATE discovery_opds12_configurations SET max_bytes=max_bytes",
            "DELETE FROM discovery_opds12_configurations",
            "INSERT OR REPLACE INTO discovery_opds12_configurations SELECT * FROM discovery_opds12_configurations",
            "UPDATE discovery_opds12_configuration_heads SET current_revision=current_revision",
            "DELETE FROM discovery_opds12_configuration_heads",
            "INSERT OR REPLACE INTO discovery_opds12_configuration_heads SELECT * FROM discovery_opds12_configuration_heads",
        ] {
            assert!(sqlx::raw_sql(statement).execute(&mut c).await.is_err());
        }
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(counts(root.path()), before);
}
