//! Owned normal native failure/retry fixtures, not endpoint or production probes.
use super::super::transactions::sql;
use super::*;

fn collection_body() -> serde_json::Value {
    let mut body = body();
    let publications = body["publications"].clone();
    body["groups"] = serde_json::json!([{"metadata":{"title":"chosen original group"},"publications":publications}]);
    body
}
fn fault(statement: &str) {
    let (f, run, observed) = observed(collection_body());
    let key = std::fs::read(f.root.path().join("acquisition.key")).unwrap();
    sql(f.root.path(), statement);
    assert!(
        block_on(f.owner.client().project_recurring_opds2_collection(
            f.scope.principal,
            f.scope.library,
            true,
            run.id,
            group(1),
            vec![DiscoveryEligibility::Eligible]
        ))
        .is_err()
    );
    assert_no_projection(&f, run.trigger.cycle.id);
    assert_eq!(
        block_on(f.owner.client().inspect_recurring_opds2_run_observation(
            f.scope.principal,
            f.scope.library,
            true,
            run.id
        ))
        .unwrap()
        .unwrap(),
        observed
    );
    sql(f.root.path(), "DROP TRIGGER owned_collection_reject;");
    let saved = block_on(f.owner.client().project_recurring_opds2_collection(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        group(1),
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap();
    assert!(!saved.replayed);
    assert_eq!(saved.record.catalog, observed.catalog);
    assert_eq!(saved.record.collection, group(1));
    assert_eq!(native_counts(f.root.path()), [1, 2, 1, 1, 1, 1, 1, 1, 0]);
    assert_eq!(
        std::fs::read(f.root.path().join("acquisition.key")).unwrap(),
        key
    );
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn refused_or_ignored_collection_map_selection_and_canonical_writes_rollback_all_companions_and_retry_the_same_original()
 {
    for table in [
        "discovery_opds2_collection_maps",
        "discovery_opds2_collection_members",
        "discovery_opds2_collection_map_completions",
        "recurring_opds2_collection_selections",
        "recurring_opds2_modes",
        "recurring_opds2_pages",
        "recurring_opds2_items",
        "recurring_pages",
        "recurring_observations",
        "recurring_identity_heads",
    ] {
        for action in ["IGNORE", "ABORT,'owned collection fixture rejection'"] {
            fault(&format!(
                "CREATE TRIGGER owned_collection_reject BEFORE INSERT ON {table} BEGIN SELECT RAISE({action}); END;"
            ));
        }
    }
}
#[test]
fn collection_projection_deferred_commit_failure_cannot_leave_an_acknowledged_map_selection_or_canonical_page()
 {
    fault(
        "CREATE TABLE owned_collection_commit_failure(id INTEGER REFERENCES authority_principals(id) DEFERRABLE INITIALLY DEFERRED) STRICT;CREATE TRIGGER owned_collection_reject AFTER INSERT ON recurring_opds2_collection_selections BEGIN INSERT INTO owned_collection_commit_failure VALUES(9223372036854775807); END;",
    );
}
#[test]
fn completed_native_collection_map_and_selection_are_immutable_retained_and_close_every_foreign_key()
 {
    use sqlx::{ConnectOptions, Connection};
    let (f, run, _) = observed(collection_body());
    block_on(f.owner.client().project_recurring_opds2_collection(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        group(1),
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap();
    block_on(f.owner.shutdown()).unwrap();
    let authority =
        taviolo_runtime::persistence::StateAuthority::try_acquire(f.root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for statement in [
            "UPDATE discovery_opds2_collection_maps SET revision=revision",
            "DELETE FROM discovery_opds2_collection_maps",
            "UPDATE discovery_opds2_collection_members SET publication_count=publication_count",
            "DELETE FROM discovery_opds2_collection_members",
            "UPDATE discovery_opds2_collection_map_completions SET revision=revision",
            "DELETE FROM discovery_opds2_collection_map_completions",
            "UPDATE recurring_opds2_collection_selections SET ordinal=ordinal",
            "DELETE FROM recurring_opds2_collection_selections",
            "INSERT INTO discovery_opds2_collection_members SELECT source_id,revision,ordinal,publication_count FROM discovery_opds2_collection_members",
            "INSERT INTO recurring_opds2_collection_selections SELECT cycle_id,run_id,source_id,revision,ordinal FROM recurring_opds2_collection_selections",
        ] {
            assert!(sqlx::query(statement).execute(&mut c).await.is_err());
        }
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
    });
}
