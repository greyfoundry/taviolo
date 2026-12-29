//! Owned synthetic native transaction faults; no external data or endpoints.
use super::*;
use sqlx::{ConnectOptions, Connection};
fn counts(root: &std::path::Path) -> Vec<(String, i64)> {
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let mut result = vec![];
        for table in [
            "catalogue_items",
            "catalogue_item_identities",
            "catalogue_source_items",
            "discovery_pages",
            "discovery_page_entries",
            "recurring_pages",
            "recurring_observations",
            "recurring_identity_heads",
            "recurring_candidates",
            "recurring_item_charges",
            "recurring_opds12_pages",
            "recurring_opds12_items",
            "recurring_opds12_observations",
        ] {
            let count: i64 =
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("SELECT count(*) FROM {table}"))
                    .build_query_scalar()
                    .fetch_one(&mut c)
                    .await
                    .unwrap();
            result.push((table.to_owned(), count));
        }
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        result
    })
}
#[test]
fn ignored_or_refused_projection_stages_rollback_every_canonical_effect_and_original_observation_retries()
 {
    let (f, run) = observed(BODY.to_vec());
    let before = counts(f.root.path());
    for table in [
        "recurring_opds12_pages",
        "recurring_opds12_items",
        "catalogue_items",
        "catalogue_item_identities",
        "catalogue_source_items",
        "discovery_pages",
        "discovery_page_entries",
        "recurring_pages",
        "recurring_observations",
        "recurring_identity_heads",
        "recurring_candidates",
    ] {
        for action in ["IGNORE", "ABORT,'owned XML projection fixture refusal'"] {
            super::super::transactions::sql(
                f.root.path(),
                &format!(
                    "CREATE TRIGGER owned_xml_projection_fault BEFORE INSERT ON {table} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            let result = block_on(f.owner.client().project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible],
            ));
            assert!(result.is_err(), "stage {table}, {action}");
            assert_eq!(counts(f.root.path()), before, "stage {table}, {action}");
            super::super::transactions::sql(
                f.root.path(),
                "DROP TRIGGER owned_xml_projection_fault;",
            );
        }
    }
    let saved = block_on(f.owner.client().project_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap();
    assert!(!saved.replayed);
    assert_eq!(saved.record.items.len(), 1);
    assert_eq!(saved.record.page.cycle.admitted, 0);
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn deferred_commit_failure_keeps_original_observation_and_no_canonical_result_until_a_complete_retry()
 {
    let (f, run) = observed(BODY.to_vec());
    let before = counts(f.root.path());
    super::super::transactions::sql(
        f.root.path(),
        "CREATE TABLE owned_xml_deferred_parent(id INTEGER PRIMARY KEY); CREATE TABLE owned_xml_deferred_child(id INTEGER REFERENCES owned_xml_deferred_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER owned_xml_deferred_fault AFTER INSERT ON recurring_opds12_items BEGIN INSERT INTO owned_xml_deferred_child VALUES(1); END;",
    );
    assert!(
        block_on(f.owner.client().project_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            run.id,
            vec![DiscoveryEligibility::Eligible]
        ))
        .is_err()
    );
    assert_eq!(counts(f.root.path()), before);
    super::super::transactions::sql(
        f.root.path(),
        "DROP TRIGGER owned_xml_deferred_fault; DROP TABLE owned_xml_deferred_child; DROP TABLE owned_xml_deferred_parent;",
    );
    let saved = block_on(f.owner.client().project_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap();
    assert!(!saved.replayed);
    block_on(f.owner.shutdown()).unwrap();
}
