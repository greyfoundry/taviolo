//! Ordinary synthetic transaction failures preserve complete original XML and decisions.
use super::*;
use sqlx::{ConnectOptions, Connection};
use taviolo_runtime::persistence::{
    StateAuthority, acquisitions::AcquisitionError, store::RequestError,
};

type Counts = (Vec<i64>, Vec<(String, i64)>);
fn counts(root: &std::path::Path) -> Counts {
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let mut rows = Vec::new();
        for query in [
            "SELECT count(*) FROM recurring_opds12_identity_reviews",
            "SELECT count(*) FROM recurring_opds12_pages",
            "SELECT count(*) FROM recurring_opds12_items",
            "SELECT count(*) FROM recurring_opds12_observations",
            "SELECT count(*) FROM discovery_pages",
            "SELECT count(*) FROM recurring_observations",
            "SELECT count(*) FROM recurring_identity_heads",
            "SELECT count(*) FROM recurring_item_charges",
            "SELECT count(*) FROM acquisition_jobs",
            "SELECT count(*) FROM catalogue_items",
            "SELECT count(*) FROM catalogue_item_identities",
            "SELECT count(*) FROM catalogue_source_items",
        ] {
            rows.push(sqlx::query_scalar(query).fetch_one(&mut c).await.unwrap());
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
fn sql(root: &std::path::Path, query: &str) {
    super::super::super::transactions::sql(root, query);
}
fn prepared() -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringOpds12RunRecord,
    Opds12IdentityReviewInput,
) {
    let (f, run) = observed(missing_xml());
    let identity = block_on(f.owner.client().register_source_item(
        f.scope.principal,
        f.scope.library,
        true,
        f.config.source,
        &SourceItemIdentifier::parse("urn:owned:review-transaction").unwrap(),
    ))
    .unwrap()
    .identity
    .id;
    let input = Opds12IdentityReviewInput {
        run: run.id,
        entry: NonZeroU16::MIN,
        identity,
    };
    (f, run, input)
}
#[test]
fn ignored_and_refused_xml_review_writes_preserve_original_observation_all_rows_and_sequences_before_exact_retry()
 {
    let (f, run, input) = prepared();
    let before = counts(f.root.path());
    let original = block_on(f.owner.client().inspect_recurring_opds12_run_observation(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
    ))
    .unwrap()
    .unwrap();
    for action in ["IGNORE", "ABORT,'owned XML review refusal'"] {
        sql(
            f.root.path(),
            &format!(
                "CREATE TRIGGER owned_xml_review_fault BEFORE INSERT ON recurring_opds12_identity_reviews BEGIN SELECT RAISE({action}); END;"
            ),
        );
        assert!(
            block_on(f.owner.client().review_recurring_opds12_identity(
                f.scope.principal,
                f.scope.library,
                true,
                input
            ))
            .is_err()
        );
        assert_eq!(counts(f.root.path()), before);
        assert_eq!(
            block_on(f.owner.client().inspect_recurring_opds12_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                run.id
            ))
            .unwrap()
            .unwrap(),
            original
        );
        sql(f.root.path(), "DROP TRIGGER owned_xml_review_fault;");
    }
    let saved = block_on(f.owner.client().review_recurring_opds12_identity(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap();
    assert!(!saved.replayed);
    assert_eq!(counts(f.root.path()).0[0], 1);
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn real_deferred_xml_review_commit_failure_replaces_connection_without_a_partial_decision_page_or_job()
 {
    let (f, run, input) = prepared();
    let before = counts(f.root.path());
    sql(
        f.root.path(),
        "CREATE TABLE owned_xml_review_commit(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED);CREATE TRIGGER owned_xml_review_fault AFTER INSERT ON recurring_opds12_identity_reviews BEGIN INSERT INTO owned_xml_review_commit VALUES(9223372036854775807); END;",
    );
    assert!(matches!(
        block_on(f.owner.client().review_recurring_opds12_identity(
            f.scope.principal,
            f.scope.library,
            true,
            input
        )),
        Err(RequestError::Operation(AcquisitionError::OutcomeUnknown))
    ));
    assert_eq!(counts(f.root.path()), before);
    assert!(
        block_on(f.owner.client().inspect_recurring_opds12_run_observation(
            f.scope.principal,
            f.scope.library,
            true,
            run.id
        ))
        .unwrap()
        .is_some()
    );
    sql(
        f.root.path(),
        "DROP TRIGGER owned_xml_review_fault;DROP TABLE owned_xml_review_commit;",
    );
    let saved = block_on(f.owner.client().review_recurring_opds12_identity(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap();
    assert!(!saved.replayed);
    assert!(
        block_on(f.owner.client().review_recurring_opds12_identity(
            f.scope.principal,
            f.scope.library,
            true,
            input
        ))
        .unwrap()
        .replayed
    );
    assert_eq!(counts(f.root.path()).0[0], 1);
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn reviewed_xml_projection_rollback_retains_prior_decision_and_original_document_without_partial_canonical_effects()
 {
    let (f, run, input) = prepared();
    let saved = block_on(f.owner.client().review_recurring_opds12_identity(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap();
    let before = counts(f.root.path());
    for table in [
        "recurring_opds12_pages",
        "discovery_pages",
        "recurring_observations",
        "recurring_opds12_items",
    ] {
        for action in ["IGNORE", "ABORT,'owned reviewed XML page refusal'"] {
            sql(
                f.root.path(),
                &format!(
                    "CREATE TRIGGER owned_xml_reviewed_page_fault BEFORE INSERT ON {table} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            assert!(
                block_on(f.owner.client().project_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id,
                    vec![DiscoveryEligibility::Eligible]
                ))
                .is_err(),
                "{table}, {action}"
            );
            assert_eq!(counts(f.root.path()), before, "{table}, {action}");
            assert_eq!(
                block_on(f.owner.client().review_recurring_opds12_identity(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    input
                ))
                .unwrap()
                .record,
                saved.record
            );
            sql(f.root.path(), "DROP TRIGGER owned_xml_reviewed_page_fault;");
        }
    }
    let page = block_on(f.owner.client().project_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap();
    assert!(!page.replayed);
    assert_eq!(page.record.items.len(), 1);
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn completed_xml_review_is_immutable_retained_and_new_decisions_cannot_be_added_after_whole_projection()
 {
    let original = xml(&(String::from(
        r#"<entry><link rel="http://opds-spec.org/acquisition/open-access" href="reviewed.epub"/></entry>"#,
    ) + &entry(
        "urn:owned:original-second",
        "",
        r#"<link rel="subsection" href="shelf.xml"/>"#,
    )));
    let (f, run) = observed(original);
    let identity = block_on(f.owner.client().register_source_item(
        f.scope.principal,
        f.scope.library,
        true,
        f.config.source,
        &SourceItemIdentifier::parse("urn:owned:retained-xml-review").unwrap(),
    ))
    .unwrap()
    .identity
    .id;
    let input = Opds12IdentityReviewInput {
        run: run.id,
        entry: NonZeroU16::MIN,
        identity,
    };
    let saved = block_on(f.owner.client().review_recurring_opds12_identity(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap();
    block_on(f.owner.client().project_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        vec![DiscoveryEligibility::Eligible; 2],
    ))
    .unwrap();
    assert!(matches!(
        block_on(f.owner.client().review_recurring_opds12_identity(
            f.scope.principal,
            f.scope.library,
            true,
            Opds12IdentityReviewInput {
                entry: NonZeroU16::new(2).unwrap(),
                ..input
            }
        )),
        Err(RequestError::Operation(
            AcquisitionError::Opds12ProjectionConflict
        ))
    ));
    assert_eq!(
        block_on(f.owner.client().review_recurring_opds12_identity(
            f.scope.principal,
            f.scope.library,
            true,
            input
        ))
        .unwrap()
        .record,
        saved.record
    );
    block_on(f.owner.shutdown()).unwrap();
    let authority = StateAuthority::try_acquire(f.root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for query in [
            "UPDATE recurring_opds12_identity_reviews SET identity_id=identity_id",
            "DELETE FROM recurring_opds12_identity_reviews",
            "INSERT OR REPLACE INTO recurring_opds12_identity_reviews SELECT * FROM recurring_opds12_identity_reviews",
            "INSERT INTO recurring_opds12_identity_reviews SELECT run_id,source_id,revision,2,original_kind,identity_id,recorded_at FROM recurring_opds12_identity_reviews",
        ] {
            assert!(sqlx::query(query).execute(&mut c).await.is_err());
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
