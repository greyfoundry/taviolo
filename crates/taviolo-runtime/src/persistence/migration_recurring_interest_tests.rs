//! Actual format20 native/profile/catalogue history survives recurring-interest preparation.
use super::tests::{block_on, fixture_bytes, migration};
use super::*;
use crate::persistence::{
    StateAuthority,
    acquisitions::DiscoverySourceId,
    catalogue::{self, SourceItemIdentifier},
    local_authority::{self, AuthorityOperation},
    local_profiles as profiles, prepare_database,
    sqlite::prepare_with,
};
use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::security::{Action, LibraryId, PrincipalId};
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
            "WHERE version<=20"
        } else if table == "sqlite_sequence" {
            "WHERE name<>'recurring_interests'"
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
type V20InterestFixture = (
    tempfile::TempDir,
    serde_json::Value,
    (i64, i64),
    Vec<String>,
    PriorRows,
    crate::persistence::catalogue::SourceItemRegistered,
    profiles::DiscoveryProfileInput,
);
pub(super) fn v20_fixture() -> V20InterestFixture {
    let (root, fixture, scope, _, _, desired) = super::catalogue_upgrade::v19_fixture();
    let prior = embedded()[..20].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        20
    );
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let principal = PrincipalId(scope.0 as u128);
    let library = LibraryId(scope.1 as u128);
    let identifier = SourceItemIdentifier::parse("upgrade-canonical-item").unwrap();
    let (source_a, source_b) = (
        DiscoverySourceId::from_u64(1).unwrap(),
        DiscoverySourceId::from_u64(2).unwrap(),
    );
    let (tables, before, canonical) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        local_authority::apply(
            &mut c,
            AuthorityOperation::grant(principal, library, Action::CreateJob).unwrap(),
        )
        .await
        .unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let a = catalogue::register_on_connection(
            &mut tx,
            principal,
            library,
            true,
            source_a,
            &identifier,
        )
        .await
        .unwrap();
        let b = catalogue::register_on_connection(
            &mut tx,
            principal,
            library,
            true,
            source_b,
            &identifier,
        )
        .await
        .unwrap();
        assert_eq!(a.item, b.item);
        assert_eq!(a.identity, b.identity);
        assert_ne!(a.provenance.source, b.provenance.source);
        tx.commit().await.unwrap();
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        assert!(tables.iter().any(|n| n == "catalogue_items"));
        assert!(!tables.iter().any(|n| n.starts_with("recurring_interest")));
        let before = prior_rows(&mut c, &tables).await;
        c.close().await.unwrap();
        (tables, before, a)
    });
    drop(guard);
    (root, fixture, scope, tables, before, canonical, desired)
}
#[test]
fn v20_interest_upgrade_preserves_all_native_profile_source_page_charge_catalogue_rows_files_and_old_sequences()
 {
    let (root, fixture, scope, tables, before, canonical, desired) = v20_fixture();
    let prior = embedded()[..20].to_vec();
    let principal = PrincipalId(scope.0 as u128);
    let library = LibraryId(scope.1 as u128);
    let identifier = SourceItemIdentifier::parse("upgrade-canonical-item").unwrap();
    let (source_a, source_b) = (
        DiscoverySourceId::from_u64(1).unwrap(),
        DiscoverySourceId::from_u64(2).unwrap(),
    );
    let observe = || {
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let result = prior_rows(&mut c, &tables).await;
            c.close().await.unwrap();
            result
        })
    };
    let mut failing = prior.clone();
    failing.push(migration(
        21,
        concat!(
            include_str!("../../migrations/0021_recurring_interests.sql"),
            "\nINSERT INTO absent_interest_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            21
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        20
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
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'recurring_interest*'"
                )
                .fetch_one(&mut c)
                .await
                .unwrap(),
                0
            );
            c.close().await.unwrap();
        });
    }
    assert_eq!(
        prepare_with(root.path(), embedded()[..21].to_vec())
            .unwrap()
            .schema_version,
        21
    );
    assert_eq!(observe(), before);
    assert_eq!(
        prepare_with(root.path(), embedded()[..21].to_vec())
            .unwrap()
            .schema_version,
        21
    );
    assert_eq!(observe(), before);
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(21)))
    ));
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 29);
    let old = profiles::revise_discovery_profile(
        root.path(),
        library,
        &profiles::ProfileKey::parse("family-child").unwrap(),
        1,
        &desired,
    )
    .unwrap();
    assert_eq!(old.revision, 2);
    assert_eq!(old.discovery, desired.discovery);
    let owner =
        crate::persistence::store::StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap())
            .unwrap();
    block_on(async {
        use crate::persistence::recurring_interests::{
            RecurringInterestContext, RecurringInterestInput, RecurringInterestKey,
        };
        use taviolo_core::{
            policy::discovery::{
                CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
                InitialBackfill,
            },
            subscriptions::intervals::IntervalCatchUp,
        };
        let c = owner.client();
        let a = c
            .find_source_item(principal, library, true, source_a, &identifier)
            .await
            .unwrap()
            .unwrap();
        let b = c
            .find_source_item(principal, library, true, source_b, &identifier)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(a.item, canonical.item);
        assert_eq!(a.identity, canonical.identity);
        assert_eq!(a.item, b.item);
        assert_ne!(a.provenance, b.provenance);
        let input = RecurringInterestInput {
            source: source_a,
            profile: profiles::ProfileParent {
                key: profiles::ProfileKey::parse("family-child").unwrap(),
                revision: 2,
            },
            enabled: true,
            discovery: DiscoveryPatch {
                recurring_item_limit: NonZeroU32::new(3),
                initial_backfill: Some(InitialBackfill::Disabled),
                ..DiscoveryPatch::default()
            },
        };
        let key = RecurringInterestKey::parse("upgraded-interest").unwrap();
        let saved = c
            .revise_recurring_interest(principal, library, true, &key, 0, &input)
            .await
            .unwrap();
        let context = RecurringInterestContext {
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
            operation_discovery: DiscoveryPatch::default(),
            discovery_bounds: DiscoveryBounds {
                minimum_interval_seconds: NonZeroU32::new(30).unwrap(),
                max_recurring_items: 16,
                max_backfill_admissions: 4,
                max_recent_selection: 64,
            },
        };
        let explained = c
            .explain_recurring_interest(
                principal,
                library,
                true,
                saved.snapshot.interest.id,
                1,
                context,
            )
            .await
            .unwrap();
        assert_eq!(explained.snapshot, saved.snapshot);
        assert_eq!(explained.profile.snapshot, old);
        assert_eq!(explained.profile.policy.recurring_item_limit.get(), 3);
        assert_eq!(
            explained.profile.origins.recurring_item_limit,
            profiles::DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(
            c.revise_recurring_interest(principal, library, true, &key, 0, &input)
                .await
                .unwrap()
                .snapshot,
            saved.snapshot
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(observe(), before);
    for (name, value) in fixture["files"].as_object().unwrap() {
        if name != "state.sqlite3" {
            assert!(
                std::fs::read(root.path().join(name)).unwrap()
                    == fixture_bytes(value.as_str().unwrap())
            );
        }
    }
}
