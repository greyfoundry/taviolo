//! Genuine format25 configuration, protected pages, original charges and native files survive26.
use super::tests::{block_on, fixture_bytes, migration};
use super::*;
use crate::persistence::{
    StateAuthority,
    acquisitions::{
        self, DiscoveryCycleId, DiscoverySourceId, FeedRunAdapter, IntervalPolicy,
        IntervalScheduleKey, RecurringFeedRunInput,
    },
    prepare_database,
    sqlite::prepare_with,
    store::StoreOwner,
};
use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU16, NonZeroU32};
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
                "WHERE version<=25"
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
fn genuine25_feed_run_upgrade_preserves_configuration_history_protected_pages_original_charges_files_ledger_and_sequences()
 {
    let super::source_material_upgrade::V23Fixture {
        root, files, scope, ..
    } = super::source_material_upgrade::v23_fixture();
    assert_eq!(
        prepare_with(root.path(), embedded()[..24].to_vec())
            .unwrap()
            .schema_version,
        24
    );
    let (principal, library) = (PrincipalId(scope.0 as u128), LibraryId(scope.1 as u128));
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (saved, admitted, cycle) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let interest:i64=sqlx::query_scalar("SELECT interest_id FROM recurring_cycle_policies WHERE cycle_id=(SELECT max(cycle_id) FROM recurring_cycle_policies)").fetch_one(&mut *tx).await.unwrap();
        let cycle:i64=sqlx::query_scalar("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(?,?,'genuine25-source-for-run',3,0) RETURNING id").bind(scope.0).bind(scope.1).fetch_one(&mut *tx).await.unwrap();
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
        tx.commit().await.unwrap();
        c.close().await.unwrap();
        (saved, admitted, cycle)
    });
    drop(guard);
    let prior = embedded()[..25].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        25
    );
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (configurations, tables) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let configurations = acquisitions::feed_configuration_25_fixture_on_connection(
            &mut tx,
            guard.root(),
            principal,
            library,
            DiscoverySourceId::from_u64(1).unwrap(),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let tables =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        c.close().await.unwrap();
        (configurations, tables)
    });
    drop(guard);
    let before = observe(root.path(), &tables);
    let mut failing = prior.clone();
    failing.push(migration(
        26,
        concat!(
            include_str!("../../migrations/0026_recurring_feed_runs.sql"),
            "\nINSERT INTO absent_feed_run_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            26
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        25
    );
    assert!(
        observe(root.path(), &tables) == before,
        "failed run DDL changed genuine25 data"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let expected46 = crate::persistence::native45_interest_fixture::legacy_rows_after46(&before);
    assert!(
        observe(root.path(), &tables) == expected46,
        "run preparation changed original data"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    assert!(
        observe(root.path(), &tables) == expected46,
        "repeated preparation changed original data"
    );
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(26)))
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
    let policy = block_on(async {
        let c = owner.client();
        for (reference, name, current) in [
            (configurations[0], "genuine25-original-feed", false),
            (configurations[1], "genuine25-future-feed", true),
        ] {
            let original = c
                .resolve_feed_source_configuration(principal, library, true, reference)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(original.configuration.reference, reference);
            assert_eq!(original.configuration.current, current);
            assert_eq!(
                original.document.expose_secret(),
                format!("https://owned.example.test/{name}")
            );
        }
        let old = c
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
        c.inspect_recurring_cycle_policy(
            principal,
            library,
            true,
            DiscoveryCycleId::from_u64(cycle as u64).unwrap(),
        )
        .await
        .unwrap()
        .unwrap()
    });
    block_on(owner.shutdown()).unwrap();
    assert!(
        observe(root.path(), &tables) == expected46,
        "reads changed original rows, bytes, ledger or sequences"
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let desired = policy.explanation.policy;
        let schedule = c
            .revise_interval_schedule(
                principal,
                library,
                true,
                &IntervalScheduleKey::parse("after-genuine25-upgrade").unwrap(),
                0,
                IntervalPolicy::new(
                    100,
                    desired.cadence.interval_seconds,
                    desired.cadence.catch_up,
                    desired.recurring_item_limit,
                )
                .unwrap(),
            )
            .await
            .unwrap()
            .schedule;
        c.bind_recurring_feed_schedule(
            principal,
            library,
            true,
            policy.interest.interest.id,
            schedule.reference.schedule,
        )
        .await
        .unwrap();
        let run = c
            .plan_next_recurring_feed_run(
                principal,
                library,
                true,
                RecurringFeedRunInput {
                    schedule: schedule.reference,
                    previous: None,
                    observed_at: 100,
                    interest_revision: policy.interest.revision,
                    configuration: configurations[1],
                    alias: None,
                    context: policy.context,
                    adapter: FeedRunAdapter::RssAtomV1,
                    max_attempts: NonZeroU32::new(2).unwrap(),
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert!(!run.replayed);
        assert_eq!(run.record.trigger.occurrence.tick, 0);
        assert_eq!(run.record.configuration.reference, configurations[1]);
        owner.shutdown().await.unwrap();
    });
}
