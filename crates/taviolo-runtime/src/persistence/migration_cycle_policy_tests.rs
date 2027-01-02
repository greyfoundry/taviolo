//! Actual format21 native/profile/catalogue/interest state survives cycle snapshots.
use super::tests::{block_on, fixture_bytes, migration};
use super::*;
use crate::persistence::{
    StateAuthority,
    acquisitions::{DiscoveryCycleId, DiscoverySourceId},
    catalogue::SourceItemIdentifier,
    local_profiles as profiles, prepare_database,
    recurring_interests::{
        self, InterestOperation, InterestOutcome, RecurringInterestInput, RecurringInterestKey,
    },
    sqlite::prepare_with,
};
use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{CandidateOrder, DiscoveryPatch},
    security::{LibraryId, PrincipalId},
};
type PriorRows = Vec<(String, Vec<String>)>;
async fn prior_rows(
    c: &mut SqliteConnection,
    tables: &[String],
    new_binding_cycle: i64,
) -> PriorRows {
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
            "WHERE version<=21".to_owned()
        } else if table == "discovery_cycle_sources" {
            format!("WHERE cycle_id<>{new_binding_cycle}")
        } else {
            String::new()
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
#[test]
fn v21_cycle_policy_upgrade_preserves_native_profile_source_page_charge_catalogue_interest_rows_files_and_sequences()
 {
    let (root, fixture, scope, _, _, canonical, _) = super::interest_upgrade::v20_fixture();
    let prior = embedded()[..21].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        21
    );
    let principal = PrincipalId(scope.0 as u128);
    let library = LibraryId(scope.1 as u128);
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let key = RecurringInterestKey::parse("upgrade-cycle-interest").unwrap();
    let (tables, before, input, interest, cycle) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let first = RecurringInterestInput {
            source: DiscoverySourceId::from_u64(1).unwrap(),
            profile: profiles::ProfileParent {
                key: profiles::ProfileKey::parse("family-child").unwrap(),
                revision: 2,
            },
            enabled: true,
            discovery: DiscoveryPatch {
                recurring_item_limit: NonZeroU32::new(3),
                ..DiscoveryPatch::default()
            },
        };
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let original = match recurring_interests::apply_on_connection(
            &mut tx,
            InterestOperation::revise(principal, library, true, &key, 0, &first).unwrap(),
        )
        .await
        .unwrap()
        {
            InterestOutcome::Revised(v) => v.snapshot,
            _ => panic!("fixture interest outcome"),
        };
        let mut input = first.clone();
        input.discovery.order = Some(CandidateOrder::NewestObserved);
        let interest = match recurring_interests::apply_on_connection(
            &mut tx,
            InterestOperation::revise(principal, library, true, &key, 1, &input).unwrap(),
        )
        .await
        .unwrap()
        {
            InterestOutcome::Revised(v) => v.snapshot,
            _ => panic!("fixture desired revision"),
        };
        assert_eq!(interest.interest, original.interest);
        assert_eq!(interest.revision, 2);
        let other = match recurring_interests::apply_on_connection(
            &mut tx,
            InterestOperation::revise(
                principal,
                library,
                true,
                &RecurringInterestKey::parse("independent-upgrade-interest").unwrap(),
                0,
                &first,
            )
            .unwrap(),
        )
        .await
        .unwrap()
        {
            InterestOutcome::Revised(v) => v.snapshot,
            _ => panic!("fixture independent interest"),
        };
        assert_ne!(interest.interest.id, other.interest.id);
        let cycle:i64=sqlx::query_scalar("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(?,?,'upgrade-empty-cycle',3,0) RETURNING id").bind(scope.0).bind(scope.1).fetch_one(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        assert!(tables.iter().any(|n| n == "recurring_interest_revisions"));
        assert!(!tables.iter().any(|n| n == "recurring_cycle_policies"));
        let before = prior_rows(&mut c, &tables, cycle).await;
        c.close().await.unwrap();
        (tables, before, input, interest, cycle)
    });
    drop(guard);
    let observe = || {
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let result = prior_rows(&mut c, &tables, cycle).await;
            c.close().await.unwrap();
            result
        })
    };
    let mut failing = prior.clone();
    failing.push(migration(
        22,
        concat!(
            include_str!("../../migrations/0022_recurring_cycle_policies.sql"),
            "\nINSERT INTO absent_cycle_policy_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            22
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        21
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
                    "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'recurring_cycle*'"
                )
                .fetch_one(&mut c)
                .await
                .unwrap(),
                0
            );
            c.close().await.unwrap();
        });
    }
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 46);
    let expected46 = crate::persistence::native45_interest_fixture::legacy_rows_after46(&before);
    assert_eq!(observe(), expected46);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 46);
    assert_eq!(observe(), expected46);
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(22)))
    ));
    let owner =
        crate::persistence::store::StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap())
            .unwrap();
    block_on(async {
        use crate::persistence::{
            acquisitions::{RecurringCyclePolicyInput, RecurringCyclePurpose},
            recurring_interests::RecurringInterestContext,
        };
        use taviolo_core::{
            policy::discovery::{
                DiscoveryBounds, DiscoveryCadence, DiscoveryPolicy, InitialBackfill,
            },
            subscriptions::intervals::IntervalCatchUp,
        };
        let c = owner.client();
        assert_eq!(
            c.revise_recurring_interest(principal, library, true, &key, 1, &input)
                .await
                .unwrap()
                .snapshot,
            interest
        );
        let old = c
            .find_source_item(
                principal,
                library,
                true,
                DiscoverySourceId::from_u64(1).unwrap(),
                &SourceItemIdentifier::parse("upgrade-canonical-item").unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old.item, canonical.item);
        assert_eq!(old.identity, canonical.identity);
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
        let plan = RecurringCyclePolicyInput {
            cycle: DiscoveryCycleId::from_u64(cycle as u64).unwrap(),
            interest: interest.interest.id,
            revision: 2,
            purpose: RecurringCyclePurpose::Recurring,
            alias: None,
            context,
        };
        let saved = c
            .bind_recurring_cycle_policy(principal, library, true, plan)
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.snapshot.interest, interest);
        assert_eq!(
            saved.snapshot.explanation.policy.recurring_item_limit.get(),
            3
        );
        assert_eq!(
            saved.snapshot.explanation.origins.recurring_item_limit,
            profiles::DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(saved.snapshot.explanation.lineage.len(), 2);
        assert_eq!(saved.snapshot.binding.source, input.source);
        let repeated = c
            .bind_recurring_cycle_policy(principal, library, true, plan)
            .await
            .unwrap();
        assert!(repeated.replayed);
        assert_eq!(repeated.snapshot, saved.snapshot);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(observe(), expected46);
    for (name, value) in fixture["files"].as_object().unwrap() {
        if name != "state.sqlite3" {
            assert!(
                std::fs::read(root.path().join(name)).unwrap()
                    == fixture_bytes(value.as_str().unwrap())
            );
        }
    }
}
