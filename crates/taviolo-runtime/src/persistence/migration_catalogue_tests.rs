//! Genuine format19 history remains intact while adding canonical item metadata.
use super::tests::{block_on, fixture_bytes, migration};
use super::*;
use crate::persistence::{
    StateAuthority, local_profiles as profiles, prepare_database, sqlite::prepare_with,
};
use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        InitialBackfill,
    },
    subscriptions::intervals::IntervalCatchUp,
};

type PriorRows = Vec<(String, Vec<String>)>;
async fn prior_rows(c: &mut SqliteConnection, tables: &[String]) -> PriorRows {
    let mut result = Vec::new();
    for table in tables {
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                .bind(table)
                .fetch_all(&mut *c)
                .await
                .unwrap();
        assert!(!columns.is_empty());
        let values = columns
            .iter()
            .map(|n| format!("quote(\"{}\")", n.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join("||'|'||");
        let filter = if table == "_sqlx_migrations" {
            "WHERE version<=19"
        } else {
            ""
        };
        let query = format!(
            "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
            table.replace('"', "\"\"")
        );
        let rows = sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
            .build_query_scalar()
            .fetch_all(&mut *c)
            .await
            .unwrap();
        result.push((table.clone(), rows));
    }
    result
}
type V19CatalogueFixture = (
    tempfile::TempDir,
    serde_json::Value,
    (i64, i64),
    Vec<String>,
    PriorRows,
    profiles::DiscoveryProfileInput,
);
pub(super) fn v19_fixture() -> V19CatalogueFixture {
    let (root, fixture, _, _) = super::discovery_profiles::v18_fixture();
    let prior = embedded()[..19].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        19
    );
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (scope, tables, before, desired) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let scope: (i64, i64) =
            sqlx::query_as("SELECT principal_id,library_id FROM acquisition_jobs WHERE id=1")
                .fetch_one(&mut c)
                .await
                .unwrap();
        let desired = profiles::DiscoveryProfileInput {
            parallelism: None,
            parent: Some(profiles::ProfileParent {
                key: profiles::ProfileKey::parse("family-root").unwrap(),
                revision: 2,
            }),
            discovery: DiscoveryPatch {
                cadence: Some(DiscoveryCadence {
                    interval_seconds: NonZeroU32::new(90).unwrap(),
                    catch_up: IntervalCatchUp::Latest,
                }),
                recurring_item_limit: NonZeroU32::new(4),
                initial_backfill: Some(InitialBackfill::MostRecentObserved {
                    selection_limit: NonZeroU32::new(32).unwrap(),
                    admission_limit: NonZeroU32::new(2).unwrap(),
                }),
                order: Some(CandidateOrder::NewestObserved),
            },
        };
        let outcome = profiles::apply(
            &mut c,
            profiles::ProfileOperation::revise_discovery(
                profiles::LibraryId(scope.1 as u128),
                &profiles::ProfileKey::parse("family-child").unwrap(),
                1,
                &desired,
            )
            .unwrap(),
        )
        .await
        .unwrap();
        assert!(
            matches!(outcome,profiles::ProfileOutcome::DiscoveryRevised(s) if s.schema_version==3 && s.revision==2 && s.discovery==desired.discovery)
        );
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        assert!(!tables.iter().any(|n| n.starts_with("catalogue_")));
        let before = prior_rows(&mut c, &tables).await;
        c.close().await.unwrap();
        (scope, tables, before, desired)
    });
    drop(guard);
    (root, fixture, scope, tables, before, desired)
}
#[test]
fn v19_catalogue_upgrade_preserves_all_native_profile_source_page_charge_rows_files_and_sequences()
{
    let (root, fixture, scope, tables, before, desired) = v19_fixture();
    let prior = embedded()[..19].to_vec();
    let observe = || {
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let rows = prior_rows(&mut c, &tables).await;
            c.close().await.unwrap();
            rows
        })
    };
    let mut failing = prior.clone();
    failing.push(migration(
        20,
        concat!(
            include_str!("../../migrations/0020_catalogue_items.sql"),
            "\nINSERT INTO absent_catalogue_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            20
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        19
    );
    assert_eq!(observe(), before);
    {
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let objects: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'catalogue_*'",
            )
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert_eq!(objects, 0);
            c.close().await.unwrap();
        });
    }
    assert_eq!(
        prepare_with(root.path(), embedded()[..20].to_vec())
            .unwrap()
            .schema_version,
        20
    );
    assert_eq!(observe(), before);
    assert_eq!(
        prepare_with(root.path(), embedded()[..20].to_vec())
            .unwrap()
            .schema_version,
        20
    );
    assert_eq!(observe(), before);
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(20)))
    ));
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 31);
    let context = profiles::DiscoveryProfileContext {
        parallelism: profiles::ProfileResolutionContext {
            default_parallelism: 2,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: 8,
        },
        default_discovery: DiscoveryPolicy {
            cadence: DiscoveryCadence {
                interval_seconds: NonZeroU32::new(300).unwrap(),
                catch_up: IntervalCatchUp::All,
            },
            recurring_item_limit: NonZeroU32::new(8).unwrap(),
            initial_backfill: InitialBackfill::Disabled,
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPatch::default(),
        subscription_discovery: DiscoveryPatch::default(),
        operation_discovery: DiscoveryPatch::default(),
        discovery_bounds: DiscoveryBounds {
            minimum_interval_seconds: NonZeroU32::new(30).unwrap(),
            max_recurring_items: 16,
            max_backfill_admissions: 4,
            max_recent_selection: 64,
        },
    };
    let saved = profiles::revise_discovery_profile(
        root.path(),
        profiles::LibraryId(scope.1 as u128),
        &profiles::ProfileKey::parse("family-child").unwrap(),
        1,
        &desired,
    )
    .unwrap();
    assert_eq!(saved.revision, 2);
    let explained = profiles::explain_discovery_profile(
        root.path(),
        profiles::LibraryId(scope.1 as u128),
        &profiles::ProfileKey::parse("family-child").unwrap(),
        2,
        context,
    )
    .unwrap();
    assert_eq!(explained.snapshot, saved);
    assert_eq!(explained.lineage.len(), 2);
    assert_eq!(explained.parallelism.value.get(), 2);
    assert_eq!(
        explained.policy.initial_backfill,
        desired.discovery.initial_backfill.unwrap()
    );
    let owner =
        crate::persistence::store::StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap())
            .unwrap();
    block_on(async {
        use crate::persistence::{
            acquisitions::DiscoverySourceId, catalogue::SourceItemIdentifier,
        };
        use taviolo_core::security::{Action, LibraryId, PrincipalId};
        let c = owner.client();
        let principal = PrincipalId(scope.0 as u128);
        let library = LibraryId(scope.1 as u128);
        c.grant_local_action(principal, library, Action::CreateJob)
            .await
            .unwrap();
        let native = SourceItemIdentifier::parse("prior-source-logical-item").unwrap();
        let a = c
            .register_source_item(
                principal,
                library,
                true,
                DiscoverySourceId::from_u64(1).unwrap(),
                &native,
            )
            .await
            .unwrap();
        let b = c
            .register_source_item(
                principal,
                library,
                true,
                DiscoverySourceId::from_u64(2).unwrap(),
                &native,
            )
            .await
            .unwrap();
        assert_eq!(a.item, b.item);
        assert_eq!(a.identity, b.identity);
        assert_ne!(a.provenance.source, b.provenance.source);
        owner.shutdown().await.unwrap();
    });
    for (name, value) in fixture["files"].as_object().unwrap() {
        if name != "state.sqlite3" {
            assert!(
                std::fs::read(root.path().join(name)).unwrap()
                    == fixture_bytes(value.as_str().unwrap())
            );
        }
    }
}
