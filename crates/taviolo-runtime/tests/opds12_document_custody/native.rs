use super::*;
use sqlx::{ConnectOptions, Connection};
use taviolo_runtime::persistence::StateAuthority;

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
        // Only fixed owned-fixture tables/actions below are interpolated here.
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
}
pub(super) fn counts(root: &std::path::Path) -> (Vec<i64>, Vec<(String, i64)>) {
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
            "discovery_opds12_documents",
            "discovery_opds12_document_parts",
            "discovery_opds12_document_completions",
            "discovery_opds12_document_heads",
            "recurring_pages",
            "recurring_observations",
            "recurring_item_charges",
            "acquisition_jobs",
            "acquisition_inputs",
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
fn refused_or_ignored_header_part_completion_and_head_writes_rollback_all_document_companions() {
    for stage in ["header", "part", "completion", "initial-head", "later-head"] {
        for ignore in [false, true] {
            let (root, scope, owner, configuration) = fixture();
            let expected = if stage == "later-head" {
                block_on(owner.client().record_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    0,
                    input(configuration, empty_bytes()),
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
                "ABORT,'owned document write fixture'"
            };
            let target = match stage {
                "header" => "INSERT ON discovery_opds12_documents",
                "part" => "INSERT ON discovery_opds12_document_parts WHEN NEW.ordinal=2",
                "completion" => "INSERT ON discovery_opds12_document_completions",
                "initial-head" => "INSERT ON discovery_opds12_document_heads",
                _ => "UPDATE ON discovery_opds12_document_heads",
            };
            raw(
                root.path(),
                &format!(
                    "CREATE TRIGGER owned_document_write BEFORE {target} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            let result = block_on(owner.client().record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                expected,
                input(configuration, original_bytes()),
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
            raw(root.path(), "DROP TRIGGER owned_document_write;");
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                let saved = c
                    .record_supplied_opds12_document(
                        scope.principal,
                        scope.library,
                        true,
                        expected,
                        input(configuration, original_bytes()),
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                assert_eq!(saved.document.reference.revision.get(), expected + 1);
                assert_eq!(
                    c.resolve_opds12_document(
                        scope.principal,
                        scope.library,
                        true,
                        saved.document.reference
                    )
                    .await
                    .unwrap()
                    .unwrap()
                    .private_bytes(),
                    original_bytes()
                );
                if expected == 1 {
                    assert!(
                        c.record_supplied_opds12_document(
                            scope.principal,
                            scope.library,
                            true,
                            0,
                            input(configuration, empty_bytes())
                        )
                        .await
                        .unwrap()
                        .replayed
                    );
                }
                owner.shutdown().await.unwrap();
            });
        }
    }
}
#[test]
fn unknown_document_commit_reopens_without_a_partial_acknowledgement_and_same_retry_still_applies()
{
    for expected in [0, 1] {
        let (root, scope, owner, configuration) = fixture();
        if expected == 1 {
            block_on(owner.client().record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                0,
                input(configuration, empty_bytes()),
            ))
            .unwrap();
        }
        block_on(owner.shutdown()).unwrap();
        let before = counts(root.path());
        raw(
            root.path(),
            "CREATE TABLE owned_document_commit(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER owned_document_unknown AFTER INSERT ON discovery_opds12_document_completions BEGIN INSERT INTO owned_document_commit VALUES(9223372036854775807); END;",
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.record_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    expected,
                    input(configuration, original_bytes())
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::OutcomeUnknown)
            );
            let head = c
                .inspect_opds12_document_head(
                    scope.principal,
                    scope.library,
                    true,
                    configuration.source,
                )
                .await
                .unwrap();
            assert_eq!(
                head.map(|v| v.reference.revision.get()),
                if expected == 0 { None } else { Some(1) }
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), before);
        raw(root.path(), "DROP TRIGGER owned_document_unknown;");
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let saved = block_on(owner.client().record_supplied_opds12_document(
            scope.principal,
            scope.library,
            true,
            expected,
            input(configuration, original_bytes()),
        ))
        .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.document.reference.revision.get(), expected + 1);
        block_on(owner.shutdown()).unwrap();
    }
}
#[test]
fn native_document_history_is_immutable_retained_and_requires_complete_parts_before_commit() {
    let (root, scope, owner, configuration) = fixture();
    block_on(owner.client().record_supplied_opds12_document(
        scope.principal,
        scope.library,
        true,
        0,
        input(configuration, original_bytes()),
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
            "UPDATE discovery_opds12_documents SET byte_count=byte_count",
            "DELETE FROM discovery_opds12_documents",
            "INSERT OR REPLACE INTO discovery_opds12_documents SELECT * FROM discovery_opds12_documents",
            "UPDATE discovery_opds12_document_parts SET raw_length=raw_length",
            "DELETE FROM discovery_opds12_document_parts",
            "INSERT OR REPLACE INTO discovery_opds12_document_parts SELECT * FROM discovery_opds12_document_parts",
            "UPDATE discovery_opds12_document_completions SET revision=revision",
            "DELETE FROM discovery_opds12_document_completions",
            "INSERT OR REPLACE INTO discovery_opds12_document_completions SELECT * FROM discovery_opds12_document_completions",
            "UPDATE discovery_opds12_document_heads SET current_revision=current_revision",
            "DELETE FROM discovery_opds12_document_heads",
            "INSERT OR REPLACE INTO discovery_opds12_document_heads SELECT * FROM discovery_opds12_document_heads",
        ] {
            assert!(
                sqlx::raw_sql(statement).execute(&mut c).await.is_err(),
                "{statement}"
            );
        }
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        sqlx::query("INSERT INTO discovery_opds12_documents(source_id,revision,configuration_revision,origin,byte_count,part_count,document_kind,entries,continuation,body,recorded_at) SELECT source_id,revision+1,configuration_revision,origin,byte_count,part_count,document_kind,entries,continuation,body,recorded_at FROM discovery_opds12_documents WHERE revision=1").execute(&mut *tx).await.unwrap();
        assert!(sqlx::query("INSERT INTO discovery_opds12_document_completions(source_id,revision) SELECT source_id,revision FROM discovery_opds12_documents WHERE revision=2").execute(&mut *tx).await.is_err());
        assert!(
            tx.commit().await.is_err(),
            "incomplete original custody cannot commit"
        );
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(counts(root.path()), before);
}
