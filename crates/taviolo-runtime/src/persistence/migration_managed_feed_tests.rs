//! Genuine26 rows, original columns, protected inputs, files and first26 ledger survive27.
use super::{
    tests::{block_on, fixture_bytes, migration},
    *,
};
use crate::persistence::{
    StateAuthority,
    acquisitions::{self, DiscoveryCycleId, DiscoverySourceId, FeedRunMode},
    prepare_database,
    sqlite::prepare_with,
    store::StoreOwner,
};
use sqlx::{ConnectOptions, Connection};
use std::{collections::BTreeMap, num::NonZeroU16};
use taviolo_core::security::{LibraryId, PrincipalId};
type Columns = BTreeMap<String, Vec<String>>;
fn observe(
    root: &std::path::Path,
    columns: Option<&Columns>,
) -> (Columns, Vec<(String, Vec<String>)>) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let columns = if let Some(columns) = columns {
            columns.clone()
        } else {
            let names: Vec<String> = sqlx::query_scalar(
                "SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name",
            )
            .fetch_all(&mut c)
            .await
            .unwrap();
            let mut columns = Columns::new();
            for name in names {
                let fields =
                    sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                        .bind(&name)
                        .fetch_all(&mut c)
                        .await
                        .unwrap();
                columns.insert(name, fields);
            }
            columns
        };
        let mut rows = Vec::new();
        for (name, fields) in &columns {
            let values = fields
                .iter()
                .map(|v| format!("quote(\"{}\")", v.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join("||'|'||");
            let filter = if name == "_sqlx_migrations" {
                "WHERE version<=26"
            } else {
                ""
            };
            let values = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!(
                "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
                name.replace('"', "\"\"")
            ))
            .build_query_scalar()
            .fetch_all(&mut c)
            .await
            .unwrap();
            rows.push((name.clone(), values));
        }
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        (columns, rows)
    })
}
#[test]
fn genuine26_existing_held_run_defaults_to_observe_and_original_data_survives27_rollback_and_reopen()
 {
    let super::source_material_upgrade::V23Fixture {
        root, files, scope, ..
    } = super::source_material_upgrade::v23_fixture();
    let prior = embedded()[..26].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        26
    );
    let (principal, library) = (PrincipalId(scope.0 as u128), LibraryId(scope.1 as u128));
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (saved, admitted, run) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let absent:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM pragma_table_info('recurring_feed_runs') WHERE name='mode')").fetch_one(&mut c).await.unwrap();
        assert!(absent, "fixture must actually precede27");
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let interest:i64=sqlx::query_scalar("SELECT interest_id FROM recurring_cycle_policies WHERE cycle_id=(SELECT max(cycle_id) FROM recurring_cycle_policies)").fetch_one(&mut *tx).await.unwrap();
        let cycle:i64=sqlx::query_scalar("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(?,?,'genuine26-protected-source',3,0) RETURNING id").bind(scope.0).bind(scope.1).fetch_one(&mut *tx).await.unwrap();
        sqlx::query(
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,bound_at) VALUES(?,1,0)",
        )
        .bind(cycle)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query("INSERT INTO recurring_cycle_policies(cycle_id,interest_id,interest_revision,purpose,item_limit,payload,recorded_at) VALUES(?,?,1,0,3,?,0)").bind(cycle).bind(interest).bind(super::pending_upgrade::V22_BODY).execute(&mut *tx).await.unwrap();
        let (saved, admitted) = acquisitions::source_material_24_fixture_on_connection(
            &mut tx,
            guard.root(),
            principal,
            library,
            DiscoveryCycleId::from_u64(cycle as u64).unwrap(),
        )
        .await
        .unwrap();
        let configurations = acquisitions::feed_configuration_25_fixture_on_connection(
            &mut tx,
            guard.root(),
            principal,
            library,
            DiscoverySourceId::from_u64(1).unwrap(),
        )
        .await
        .unwrap();
        let run = acquisitions::feed_run_26_upgrade_fixture_on_connection(
            &mut tx,
            principal,
            library,
            DiscoveryCycleId::from_u64(cycle as u64).unwrap(),
            configurations[1],
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        c.close().await.unwrap();
        (saved, admitted, run)
    });
    drop(guard);
    let (columns, before) = observe(root.path(), None);
    let key = std::fs::read(root.path().join("acquisition.key")).unwrap();
    let mut failing = prior.clone();
    failing.push(migration(
        27,
        concat!(
            include_str!("../../migrations/0027_managed_feed_drain.sql"),
            "\nINSERT INTO absent_pending_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            27
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        26
    );
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "original rows or first26 ledger changed"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 37);
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "original rows or first26 ledger changed"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 37);
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "original rows or first26 ledger changed"
    );
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(27)))
    ));
    assert!(
        std::fs::read(root.path().join("acquisition.key")).unwrap() == key,
        "protected key changed"
    );
    for (name, value) in files["files"].as_object().unwrap() {
        if name != "state.sqlite3" {
            assert_eq!(
                std::fs::read(root.path().join(name)).unwrap(),
                fixture_bytes(value.as_str().unwrap())
            );
        }
    }
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let original = c
            .inspect_recurring_feed_run(principal, library, true, run)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.mode, FeedRunMode::Observe);
        assert_eq!(original.attempts, 1);
        assert_eq!(original.state, taviolo_core::jobs::JobState::Running);
        assert!(
            c.inspect_recurring_feed_run_lease(principal, library, true, run)
                .await
                .unwrap()
                .is_some()
        );
        let resolved = c
            .resolve_recurring_source_representation(
                principal,
                library,
                true,
                saved.record.items[0].representations[0],
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.source.expose_secret(),
            "https://owned.example.test/genuine24-media"
        );
        assert_eq!(
            c.inspect_recurring_candidate(
                principal,
                library,
                true,
                admitted.admission.charge.interest,
                admitted.admission.charge.item
            )
            .await
            .unwrap()
            .unwrap()
            .admission,
            Some(admitted.admission.charge)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "original rows or first26 ledger changed"
    );
}
