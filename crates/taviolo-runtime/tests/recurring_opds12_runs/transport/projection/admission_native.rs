//! Owned synthetic transaction faults retain every original observation and counter.
use super::admission::*;
use super::*;
use sqlx::{ConnectOptions, Connection};
use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};

fn counts(root: &std::path::Path) -> (Vec<i64>, Vec<(String, i64)>) {
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let mut counts = Vec::new();
        for table in [
            "recurring_opds12_pages",
            "recurring_opds12_items",
            "recurring_opds12_observations",
            "recurring_opds12_charges",
            "recurring_item_charges",
            "recurring_selections",
            "acquisition_jobs",
            "acquisition_inputs",
            "discovery_cycle_items",
            "recurring_identity_heads",
        ] {
            counts.push(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("SELECT count(*) FROM {table}"))
                    .build_query_scalar()
                    .fetch_one(&mut c)
                    .await
                    .unwrap(),
            );
        }
        counts.push(
            sqlx::query_scalar("SELECT coalesce(sum(admitted),0) FROM discovery_cycles")
                .fetch_one(&mut c)
                .await
                .unwrap(),
        );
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
        (counts, sequences)
    })
}
fn sql(root: &std::path::Path, statement: &str) {
    super::super::transactions::sql(root, statement);
}

#[test]
fn refused_and_ignored_xml_admission_stages_restore_all_rows_and_sequences_before_exact_retry() {
    let (f, record) = project(BODY.to_vec(), vec![DiscoveryEligibility::Eligible]);
    let reference = record.items[0].representations[0];
    let before = counts(f.root.path());
    for target in [
        "INSERT ON acquisition_jobs",
        "INSERT ON acquisition_inputs",
        "INSERT ON recurring_opds12_charges",
        "INSERT ON recurring_item_charges",
        "INSERT ON discovery_cycle_items",
        "UPDATE ON discovery_cycles WHEN NEW.admitted>OLD.admitted",
    ] {
        for action in ["IGNORE", "ABORT,'owned XML admission stage refusal'"] {
            sql(
                f.root.path(),
                &format!(
                    "CREATE TRIGGER owned_xml_admission_fault BEFORE {target} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            assert!(
                block_on(f.owner.client().admit_recurring_opds12_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    input(reference),
                    admission_limits()
                ))
                .is_err(),
                "{target}, {action}"
            );
            assert_eq!(counts(f.root.path()), before, "{target}, {action}");
            sql(f.root.path(), "DROP TRIGGER owned_xml_admission_fault;");
        }
    }
    let saved = block_on(f.owner.client().admit_recurring_opds12_http_item(
        f.scope.principal,
        f.scope.library,
        true,
        input(reference),
        admission_limits(),
    ))
    .unwrap();
    assert!(!saved.admission.replayed);
    assert_eq!(saved.admission.record.id.get(), 1);
    assert_eq!(saved.admission.charge.ordinal.get(), 1);
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn real_deferred_xml_charge_commit_failure_replaces_connection_and_retries_without_partial_effects()
{
    let (f, record) = project(BODY.to_vec(), vec![DiscoveryEligibility::Eligible]);
    let reference = record.items[0].representations[0];
    let before = counts(f.root.path());
    sql(
        f.root.path(),
        "CREATE TABLE owned_xml_charge_commit(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED);",
    );
    sql(
        f.root.path(),
        "CREATE TRIGGER owned_xml_charge_commit_fault AFTER INSERT ON recurring_opds12_charges BEGIN INSERT INTO owned_xml_charge_commit VALUES(9223372036854775807); END;",
    );
    assert_eq!(
        block_on(f.owner.client().admit_recurring_opds12_http_item(
            f.scope.principal,
            f.scope.library,
            true,
            input(reference),
            admission_limits()
        ))
        .unwrap_err(),
        RequestError::Operation(AcquisitionError::OutcomeUnknown)
    );
    assert_eq!(counts(f.root.path()), before);
    assert_eq!(
        block_on(f.owner.client().inspect_opds12_projection(
            f.scope.principal,
            f.scope.library,
            true,
            record.page.reference.cycle
        ))
        .unwrap()
        .unwrap(),
        record
    );
    sql(f.root.path(), "DROP TRIGGER owned_xml_charge_commit_fault;");
    sql(f.root.path(), "DROP TABLE owned_xml_charge_commit;");
    let saved = block_on(f.owner.client().admit_recurring_opds12_http_item(
        f.scope.principal,
        f.scope.library,
        true,
        input(reference),
        admission_limits(),
    ))
    .unwrap();
    assert!(!saved.admission.replayed);
    assert_eq!(saved.admission.record.id.get(), 1);
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn native_xml_original_charge_is_immutable_retained_and_cannot_be_replaced() {
    let (f, record) = project(BODY.to_vec(), vec![DiscoveryEligibility::Eligible]);
    block_on(f.owner.client().admit_recurring_opds12_http_item(
        f.scope.principal,
        f.scope.library,
        true,
        input(record.items[0].representations[0]),
        admission_limits(),
    ))
    .unwrap();
    block_on(f.owner.shutdown()).unwrap();
    let before = counts(f.root.path());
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
            "DELETE FROM recurring_opds12_charges",
            "UPDATE recurring_opds12_charges SET representation_ordinal=representation_ordinal",
            "INSERT OR REPLACE INTO recurring_opds12_charges SELECT * FROM recurring_opds12_charges",
        ] {
            assert!(
                sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
                    .execute(&mut c)
                    .await
                    .is_err()
            );
        }
        c.close().await.unwrap();
    });
    drop(authority);
    assert_eq!(counts(f.root.path()), before);
}
