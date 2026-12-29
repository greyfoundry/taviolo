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
            "discovery_opds2_catalogs",
            "discovery_opds2_catalog_parts",
            "discovery_opds2_catalog_completions",
            "discovery_opds2_catalog_heads",
            "recurring_opds2_modes",
            "recurring_opds2_pages",
            "recurring_opds2_items",
            "recurring_opds2_charges",
            "discovery_pages",
            "recurring_pages",
            "recurring_observations",
            "recurring_item_charges",
            "acquisition_jobs",
            "acquisition_inputs",
            "recurring_identity_heads",
        ] {
            rows.push(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("SELECT count(*) FROM {table}"))
                    .build_query_scalar()
                    .fetch_one(&mut c)
                    .await
                    .unwrap(),
            );
        }
        rows.push(
            sqlx::query_scalar("SELECT COALESCE(sum(admitted),0) FROM discovery_cycles")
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
        (rows, sequences)
    })
}

#[test]
fn refused_and_ignored_projection_and_charge_writes_leave_no_partial_effect_or_burned_identifier() {
    for target in [
        "INSERT ON recurring_opds2_modes",
        "INSERT ON recurring_opds2_pages",
        "INSERT ON recurring_opds2_items WHEN NEW.ordinal=2",
        "INSERT ON discovery_pages",
        "INSERT ON recurring_pages",
        "INSERT ON recurring_observations WHEN NEW.ordinal=2",
        "INSERT ON acquisition_jobs",
        "INSERT ON acquisition_inputs",
        "INSERT ON recurring_opds2_charges",
        "INSERT ON recurring_item_charges",
        "UPDATE ON discovery_cycles WHEN NEW.admitted>OLD.admitted",
    ] {
        let capture_stage = target.contains("acquisition_")
            || target.contains("charges")
            || target.starts_with("UPDATE");
        for ignore in [false, true] {
            let setup = Setup::new();
            let reference = if capture_stage {
                Some(
                    block_on(setup.owner.client().project_supplied_opds2_catalog(
                        setup.scope.principal,
                        setup.scope.library,
                        true,
                        projection(&setup),
                    ))
                    .unwrap()
                    .record
                    .items[0]
                        .representations[63],
                )
            } else {
                None
            };
            let input = projection(&setup);
            let scope = setup.scope;
            block_on(setup.owner.shutdown()).unwrap();
            let before = counts(setup.root.path());
            let action = if ignore {
                "IGNORE"
            } else {
                "ABORT,'owned OPDS effect fixture'"
            };
            raw(
                setup.root.path(),
                &format!(
                    "CREATE TRIGGER owned_opds_effect BEFORE {target} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            let result = if let Some(reference) = reference {
                block_on(owner.client().admit_recurring_opds2_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    capture(setup.cycle, reference, "owned-atomic-original"),
                    limits(),
                ))
                .map(|_| ())
            } else {
                block_on(owner.client().project_supplied_opds2_catalog(
                    scope.principal,
                    scope.library,
                    true,
                    input.clone(),
                ))
                .map(|_| ())
            };
            assert!(
                matches!(
                    result,
                    Err(RequestError::Operation(
                        AcquisitionError::Storage | AcquisitionError::Integrity
                    ))
                ),
                "{target}, ignore={ignore}: {result:?}"
            );
            block_on(owner.shutdown()).unwrap();
            assert_eq!(
                counts(setup.root.path()),
                before,
                "{target}, ignore={ignore}"
            );
            raw(setup.root.path(), "DROP TRIGGER owned_opds_effect;");
            let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            let record = block_on(owner.client().project_supplied_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .unwrap();
            assert_eq!(record.replayed, capture_stage);
            let admitted = block_on(owner.client().admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(
                    setup.cycle,
                    record.record.items[0].representations[63],
                    "owned-atomic-original",
                ),
                limits(),
            ))
            .unwrap();
            assert!(!admitted.admission.replayed);
            assert_eq!(admitted.admission.record.id.get(), 1);
            assert_eq!(admitted.admission.charge.ordinal.get(), 1);
            block_on(owner.shutdown()).unwrap();
        }
    }
}

#[test]
fn real_deferred_commit_failure_reopens_without_partial_projection_or_selected_charge() {
    for charge in [false, true] {
        let setup = Setup::new();
        let reference = if charge {
            Some(
                block_on(setup.owner.client().project_supplied_opds2_catalog(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    projection(&setup),
                ))
                .unwrap()
                .record
                .items[0]
                    .representations[63],
            )
        } else {
            None
        };
        let input = projection(&setup);
        let scope = setup.scope;
        block_on(setup.owner.shutdown()).unwrap();
        let before = counts(setup.root.path());
        let target = if charge {
            "recurring_opds2_charges"
        } else {
            "recurring_opds2_pages"
        };
        raw(
            setup.root.path(),
            &format!(
                "CREATE TABLE owned_opds_commit(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER owned_opds_unknown AFTER INSERT ON {target} BEGIN INSERT INTO owned_opds_commit VALUES(9223372036854775807); END;"
            ),
        );
        let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let result = if let Some(reference) = reference {
            block_on(owner.client().admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(setup.cycle, reference, "owned-unknown-original"),
                limits(),
            ))
            .map(|_| ())
        } else {
            block_on(owner.client().project_supplied_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                input.clone(),
            ))
            .map(|_| ())
        };
        assert_eq!(
            result.unwrap_err(),
            RequestError::Operation(AcquisitionError::OutcomeUnknown)
        );
        assert!(
            block_on(owner.client().list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                NonZeroU8::MIN
            ))
            .unwrap()
            .entries
            .is_empty()
        );
        block_on(owner.shutdown()).unwrap();
        assert_eq!(counts(setup.root.path()), before);
        raw(setup.root.path(), "DROP TRIGGER owned_opds_unknown;");
        let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let projected = block_on(owner.client().project_supplied_opds2_catalog(
            scope.principal,
            scope.library,
            true,
            input,
        ))
        .unwrap();
        assert_eq!(projected.replayed, charge);
        let saved = block_on(owner.client().admit_recurring_opds2_http_item(
            scope.principal,
            scope.library,
            true,
            capture(
                setup.cycle,
                projected.record.items[0].representations[63],
                "owned-unknown-original",
            ),
            limits(),
        ))
        .unwrap();
        assert!(!saved.admission.replayed);
        assert_eq!(saved.admission.record.id.get(), 1);
        assert_eq!(saved.admission.charge.ordinal.get(), 1);
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn native_projection_and_original_charge_history_is_immutable_retained_and_complete_at_commit() {
    let setup = Setup::new();
    let scope = setup.scope;
    let projected = block_on(setup.owner.client().project_supplied_opds2_catalog(
        scope.principal,
        scope.library,
        true,
        projection(&setup),
    ))
    .unwrap();
    block_on(setup.owner.client().admit_recurring_opds2_http_item(
        scope.principal,
        scope.library,
        true,
        capture(
            setup.cycle,
            projected.record.items[0].representations[63],
            "owned-retained-original",
        ),
        limits(),
    ))
    .unwrap();
    let empty_cycle = block_on(super::next_cycle(
        &setup.owner.client(),
        scope,
        setup.interest,
        "owned-incomplete-projection",
    ));
    block_on(setup.owner.shutdown()).unwrap();
    let before = counts(setup.root.path());
    let guard = StateAuthority::try_acquire(setup.root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for table in [
            "recurring_opds2_modes",
            "recurring_opds2_pages",
            "recurring_opds2_items",
            "recurring_opds2_charges",
        ] {
            for statement in [
                format!("DELETE FROM {table}"),
                format!("UPDATE {table} SET cycle_id=cycle_id"),
                format!("INSERT OR REPLACE INTO {table} SELECT * FROM {table}"),
            ] {
                assert!(
                    sqlx::raw_sql(sqlx::AssertSqlSafe(statement.as_str()))
                        .execute(&mut c)
                        .await
                        .is_err(),
                    "{statement}"
                );
            }
        }
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        sqlx::query("INSERT INTO recurring_opds2_modes(cycle_id,source_id,kind,projected_cycle_id,recorded_at) VALUES(?,?,0,?,1)").bind(empty_cycle.get() as i64).bind(setup.catalog.source.get() as i64).bind(empty_cycle.get() as i64).execute(&mut *tx).await.unwrap();
        assert!(
            tx.commit().await.is_err(),
            "projection mode without original complete page cannot commit"
        );
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(counts(setup.root.path()), before);
}
