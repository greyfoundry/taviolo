//! Real format24 protected source history and original charges survive format25.
use super::tests::{block_on, fixture_bytes, migration};
use super::*;
use crate::{
    adapters::sources::feeds::FeedLimits,
    persistence::{
        StateAuthority,
        acquisitions::{
            self, DiscoveryCycleId, DiscoverySourceId, FeedSourceConfigurationInput, SourceUri,
        },
        prepare_database,
        sqlite::prepare_with,
        store::StoreOwner,
    },
};
use sqlx::{ConnectOptions, Connection};
use std::num::NonZeroU16;
use taviolo_core::security::{LibraryId, PrincipalId};
type Rows = Vec<(String, Vec<String>)>;
fn observe(root: &std::path::Path, tables: &[String]) -> Rows {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let mut rows = Vec::new();
        for table in tables {
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                    .bind(table)
                    .fetch_all(&mut c)
                    .await
                    .unwrap();
            let values = columns
                .iter()
                .map(|s| format!("quote(\"{}\")", s.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join("||'|'||");
            let filter = if table == "_sqlx_migrations" {
                "WHERE version<=24"
            } else {
                ""
            };
            let values = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!(
                "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
                table.replace('"', "\"\"")
            ))
            .build_query_scalar()
            .fetch_all(&mut c)
            .await
            .unwrap();
            rows.push((table.clone(), values));
        }
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        rows
    })
}
#[test]
fn genuine24_feed_configuration_upgrade_preserves_protected_source_pages_original_charges_rows_files_ledger_and_sequences()
 {
    let super::source_material_upgrade::V23Fixture {
        root, files, scope, ..
    } = super::source_material_upgrade::v23_fixture();
    let prior = embedded()[..24].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        24
    );
    let (principal, library) = (PrincipalId(scope.0 as u128), LibraryId(scope.1 as u128));
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (saved, admitted, tables) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let interest:i64=sqlx::query_scalar("SELECT interest_id FROM recurring_cycle_policies WHERE cycle_id=(SELECT max(cycle_id) FROM recurring_cycle_policies)").fetch_one(&mut *tx).await.unwrap();
        let cycle:i64=sqlx::query_scalar("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(?,?,'genuine24-source-for-config',3,0) RETURNING id").bind(scope.0).bind(scope.1).fetch_one(&mut *tx).await.unwrap();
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
        assert!(!saved.replayed);
        assert!(!admitted.admission.replayed);
        tx.commit().await.unwrap();
        let tables =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        c.close().await.unwrap();
        (saved, admitted, tables)
    });
    drop(guard);
    let before = observe(root.path(), &tables);
    let mut failing = prior.clone();
    failing.push(migration(
        25,
        concat!(
            include_str!("../../migrations/0025_feed_source_configuration.sql"),
            "\nINSERT INTO absent_feed_configuration_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            25
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        24
    );
    assert!(
        observe(root.path(), &tables) == before,
        "failed configuration DDL changed prior native data"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 47);
    let expected46 = crate::persistence::native45_interest_fixture::legacy_rows_after46(&before);
    assert!(
        observe(root.path(), &tables) == expected46,
        "configuration preparation changed prior native data"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 47);
    assert!(
        observe(root.path(), &tables) == expected46,
        "repeated configuration preparation changed prior native data"
    );
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(25)))
    ));
    for (name, value) in files["files"].as_object().unwrap() {
        if name != "state.sqlite3" {
            assert!(
                std::fs::read(root.path().join(name)).unwrap()
                    == fixture_bytes(value.as_str().unwrap())
            );
        }
    }
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let reference = saved.record.items[0].representations[0];
        let old = c
            .resolve_recurring_source_representation(principal, library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            old.source.expose_secret(),
            "https://owned.example.test/genuine24-media"
        );
        let candidate = c
            .inspect_recurring_candidate(
                principal,
                library,
                true,
                admitted.admission.charge.interest,
                admitted.admission.charge.item,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(candidate.admission, Some(admitted.admission.charge));
        let source = DiscoverySourceId::from_u64(1).unwrap();
        let configured = c
            .revise_feed_source_configuration(
                principal,
                library,
                true,
                source,
                0,
                FeedSourceConfigurationInput {
                    document: SourceUri::from_owned(
                        "https://owned.example.test/future-configured-feed".into(),
                    )
                    .unwrap(),
                    limits: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
                },
            )
            .await
            .unwrap();
        assert!(!configured.replayed);
        assert_eq!(configured.configuration.reference.revision.get(), 1);
        let input = c
            .resolve_feed_source_configuration(
                principal,
                library,
                true,
                configured.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            input.document.expose_secret(),
            "https://owned.example.test/future-configured-feed"
        );
        let retained = c
            .resolve_recurring_source_representation(principal, library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            retained.source.expose_secret(),
            "https://owned.example.test/genuine24-media"
        );
    });
    block_on(owner.shutdown()).unwrap();
    assert!(
        observe(root.path(), &tables) == expected46,
        "new feed configuration changed prior native rows or original source/charge history"
    );
}
