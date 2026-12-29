//! Genuine29 protected complete catalog/feed history and files survive30 before normal projection.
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
                "WHERE version<=29"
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
fn genuine29_complete_catalog_history_and_files_survive30_rollback_and_native_projection() {
    let super::source_material_upgrade::V23Fixture {
        root, files, scope, ..
    } = super::source_material_upgrade::v23_fixture();
    let prior = embedded()[..29].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        29
    );
    let (principal, library) = (PrincipalId(scope.0 as u128), LibraryId(scope.1 as u128));
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (saved, admitted, run, configurations28, catalogs29, projection_cycle) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let present:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pragma_table_info('recurring_feed_runs') WHERE name='mode')").fetch_one(&mut c).await.unwrap();
        assert!(present, "fixture must actually include published27 mode");
        let absent: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='recurring_opds2_modes')",
        )
        .fetch_one(&mut c)
        .await
        .unwrap();
        assert!(absent, "fixture must actually precede30");
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let interest:i64=sqlx::query_scalar("SELECT interest_id FROM recurring_cycle_policies WHERE cycle_id=(SELECT max(cycle_id) FROM recurring_cycle_policies)").fetch_one(&mut *tx).await.unwrap();
        let cycle:i64=sqlx::query_scalar("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(?,?,'genuine29-protected-source',3,0) RETURNING id").bind(scope.0).bind(scope.1).fetch_one(&mut *tx).await.unwrap();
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
        let configurations28 = acquisitions::opds2_configuration_28_fixture_on_connection(
            &mut tx,
            guard.root(),
            principal,
            library,
            DiscoverySourceId::from_u64(1).unwrap(),
        )
        .await
        .unwrap();
        let (catalogs29, projection_cycle) = acquisitions::opds_catalog_29_fixture_on_connection(
            &mut tx,
            guard.root(),
            principal,
            library,
            configurations28,
            DiscoveryCycleId::from_u64(cycle as u64).unwrap(),
        )
        .await
        .unwrap();
        let old_catalog_counts:(i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM discovery_opds2_catalogs),(SELECT count(*) FROM discovery_opds2_catalog_parts),(SELECT count(*) FROM discovery_opds2_catalog_completions),(SELECT count(*) FROM discovery_opds2_catalog_heads)").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(old_catalog_counts, (2, 6, 2, 1));
        tx.commit().await.unwrap();
        c.close().await.unwrap();
        (
            saved,
            admitted,
            run,
            configurations28,
            catalogs29,
            projection_cycle,
        )
    });
    drop(guard);
    let (columns, before) = observe(root.path(), None);
    let key = std::fs::read(root.path().join("acquisition.key")).unwrap();
    let mut failing = prior.clone();
    failing.push(migration(
        30,
        concat!(
            include_str!("../../migrations/0030_opds2_canonical_admission.sql"),
            "\nINSERT INTO absent_opds2_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            30
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        29
    );
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "failed30 changed original rows/ledger"
    );
    {
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let absent: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='recurring_opds2_modes')",
            )
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert!(absent, "failed30 left partial schema");
            c.close().await.unwrap();
        });
    }
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 39);
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "30 changed original rows/first29 ledger"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 39);
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "repeated preparation changed prior history"
    );
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(30)))
    ));
    assert!(
        std::fs::read(root.path().join("acquisition.key")).unwrap() == key,
        "original owned source key changed"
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
        let source = DiscoverySourceId::from_u64(1).unwrap();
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
        let feed = c
            .inspect_feed_source_configuration_head(principal, library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(feed.reference.revision.get(), 2);
        let original = c
            .resolve_feed_source_configuration(principal, library, true, feed.reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            original.document.expose_secret(),
            "https://owned.example.test/genuine25-future-feed"
        );
        let limits =
            crate::adapters::sources::opds::OpdsLimits::new(65536, 64, 16, 4096, 32, 8192).unwrap();
        let config = c
            .revise_opds2_source_configuration(
                principal,
                library,
                true,
                source,
                0,
                acquisitions::Opds2SourceConfigurationInput {
                    document: acquisitions::SourceUri::from_owned(
                        "https://owned.example.test/genuine28-original-opds".into(),
                    )
                    .unwrap(),
                    limits,
                },
            )
            .await
            .unwrap();
        assert!(config.replayed);
        assert_eq!(config.configuration.reference, configurations28[0]);
        assert!(!config.configuration.current);
        assert_eq!(config.configuration.reference.revision.get(), 1);
        let resolved = c
            .resolve_opds2_source_configuration(
                principal,
                library,
                true,
                config.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.document.expose_secret(),
            "https://owned.example.test/genuine28-original-opds"
        );
        assert_eq!(resolved.configuration.limits, limits);
        let current = c
            .inspect_opds2_source_configuration_head(principal, library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.reference, configurations28[1]);
        let original_catalog = c
            .resolve_opds2_catalog(principal, library, true, catalogs29[0])
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original_catalog.private_bytes().len(), 8193);
        assert!(!original_catalog.record.current);
        assert_eq!(original_catalog.catalog().publications().len(), 2);
        assert!(original_catalog.catalog().groups().is_empty());
        assert_eq!(
            original_catalog.catalog().private_record()["extension"]["protectedOriginal"],
            "genuine29-complete-record"
        );
        let later_catalog = c
            .resolve_opds2_catalog(principal, library, true, catalogs29[1])
            .await
            .unwrap()
            .unwrap();
        assert_eq!(later_catalog.private_bytes().len(), 8194);
        assert!(later_catalog.record.current);
        assert_eq!(later_catalog.catalog().groups().len(), 1);
        assert_eq!(
            c.inspect_opds2_source_configuration_head(principal, library, true, source)
                .await
                .unwrap()
                .unwrap()
                .reference,
            configurations28[1]
        );
        owner.shutdown().await.unwrap();
    });
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "normal30 prior reads changed genuine29 rows/ledger"
    );
    assert!(std::fs::read(root.path().join("acquisition.key")).unwrap() == key);
    // Exercise the new SDK in this genuinely upgraded root. The empty scoped cycle
    // was already prepared under29; new canonical rows are expected append-only work.
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let projected = c
            .project_supplied_opds2_catalog(
                principal,
                library,
                true,
                acquisitions::Opds2ProjectionInput {
                    cycle: projection_cycle,
                    catalog: catalogs29[0],
                    eligibility: vec![acquisitions::DiscoveryEligibility::Eligible; 2],
                },
            )
            .await
            .unwrap();
        assert!(!projected.replayed);
        assert_eq!(projected.record.page.observations.len(), 2);
        assert_eq!(projected.record.catalog.reference, catalogs29[0]);
        let selected = c
            .resolve_opds2_source_representation(
                principal,
                library,
                true,
                projected.record.items[0].representations[0],
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            selected.source.unwrap().expose_secret(),
            "https://owned.example.test/genuine29-root/one.bin"
        );
        assert_eq!(selected.original_size, Some(999999));
        assert!(
            c.project_supplied_opds2_catalog(
                principal,
                library,
                true,
                acquisitions::Opds2ProjectionInput {
                    cycle: projection_cycle,
                    catalog: catalogs29[0],
                    eligibility: vec![acquisitions::DiscoveryEligibility::Eligible; 2],
                }
            )
            .await
            .unwrap()
            .replayed
        );
        owner.shutdown().await.unwrap();
    });
    let after = observe(root.path(), Some(&columns)).1;
    for ((table, old), (same, new)) in before.iter().zip(&after) {
        assert_eq!(table, same);
        if table != "sqlite_sequence" {
            assert!(
                old.iter().all(|row| new.contains(row)),
                "new projection changed an original row in {table}"
            );
        }
    }
    let sequence_values = |rows: &[(String, Vec<String>)]| -> BTreeMap<String, i64> {
        rows.iter()
            .find(|(name, _)| name == "sqlite_sequence")
            .unwrap()
            .1
            .iter()
            .map(|row| {
                let (name, value) = row.split_once('|').unwrap();
                (name.trim_matches('\'').to_owned(), value.parse().unwrap())
            })
            .collect()
    };
    let old_seq = sequence_values(&before);
    let new_seq = sequence_values(&after);
    assert_eq!(
        old_seq.keys().collect::<Vec<_>>(),
        new_seq.keys().collect::<Vec<_>>()
    );
    for (name, prior) in old_seq {
        let old_rows = before
            .iter()
            .find(|(table, _)| table == &name)
            .unwrap()
            .1
            .len() as i64;
        let new_rows = after
            .iter()
            .find(|(table, _)| table == &name)
            .unwrap()
            .1
            .len() as i64;
        assert_eq!(
            new_seq[&name],
            prior + new_rows - old_rows,
            "sequence must advance only by actual new canonical rows: {name}"
        );
    }
    assert!(std::fs::read(root.path().join("acquisition.key")).unwrap() == key);
}
