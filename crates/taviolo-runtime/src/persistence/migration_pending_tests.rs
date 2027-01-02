//! A genuine format22 cycle/source/policy fixture upgrades without rewriting history.
use super::tests::{block_on, fixture_bytes, migration};
use super::*;
use crate::persistence::{
    StateAuthority, local_profiles as profiles, prepare_database,
    recurring_interests::{
        self, InterestOperation, InterestOutcome, RecurringInterestInput, RecurringInterestKey,
    },
    sqlite::prepare_with,
};
use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::DiscoveryPatch,
    security::{LibraryId, PrincipalId},
};
// Frozen format22 schema1 body, deliberately independent of the current writer.
pub(super) const V22_BODY:&[u8]=br#"{"version":1,"context":{"parallelism":[2,null,null,8],"default_discovery":[300,0,8,0,null,null,0],"group":[null,null,null,null,null,null,null],"operation":[null,null,null,null,null,null,null],"bounds":[30,16,4,64]},"explanation":{"profile":{"schema":1,"revision":1,"parallelism":[2],"parent":[],"discovery":[null,null,null,null,null,null,null]},"parallelism":{"value":2,"ceiling":8,"origin":{"kind":1,"profile":[{"key":"pending-upgrade-policy","revision":1}]}},"policy":[300,0,3,0,null,null,0],"bounds":[30,16,4,64],"origins":[{"kind":0,"profile":[]},{"kind":3,"profile":[]},{"kind":0,"profile":[]},{"kind":0,"profile":[]}],"lineage":[{"key":"pending-upgrade-policy","revision":1}]}}"#;
type Rows = Vec<(String, Vec<String>)>;
async fn prior_rows(c: &mut SqliteConnection, tables: &[String], cycle: i64) -> Rows {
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
            "WHERE version<=22".to_owned()
        } else if table == "sqlite_sequence" {
            "WHERE name NOT IN('recurring_observations','recurring_candidates')".to_owned()
        } else if [
            "discovery_page_heads",
            "discovery_pages",
            "discovery_page_entries",
        ]
        .contains(&table.as_str())
        {
            format!("WHERE cycle_id<>{cycle}")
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
fn v22_pending_upgrade_preserves_native_catalogue_interest_original_policy_source_rows_files_ledger_and_prior_sequences()
 {
    let (root, files, scope, _, _, canonical, _) = super::interest_upgrade::v20_fixture();
    let prior = embedded()[..22].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        22
    );
    let principal = PrincipalId(scope.0 as u128);
    let library = LibraryId(scope.1 as u128);
    let key = RecurringInterestKey::parse("pending-upgrade-interest").unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (tables, before, cycle, interest, desired, guards) = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        sqlx::query("INSERT INTO local_profile_revisions(library_id,profile_key,revision,schema_version,parallelism) VALUES(?,'pending-upgrade-policy',1,1,2)").bind(scope.1).execute(&mut *tx).await.unwrap();
        let desired = RecurringInterestInput {
            source: crate::persistence::acquisitions::DiscoverySourceId::from_u64(1).unwrap(),
            profile: profiles::ProfileParent {
                key: profiles::ProfileKey::parse("pending-upgrade-policy").unwrap(),
                revision: 1,
            },
            enabled: true,
            discovery: DiscoveryPatch {
                recurring_item_limit: NonZeroU32::new(3),
                ..DiscoveryPatch::default()
            },
        };
        let interest = match recurring_interests::apply_on_connection(
            &mut tx,
            InterestOperation::revise(principal, library, true, &key, 0, &desired).unwrap(),
        )
        .await
        .unwrap()
        {
            InterestOutcome::Revised(v) => v.snapshot,
            _ => panic!("old interest fixture"),
        };
        let cycle:i64=sqlx::query_scalar("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(?,?,'pending-upgrade-cycle',3,0) RETURNING id").bind(scope.0).bind(scope.1).fetch_one(&mut *tx).await.unwrap();
        sqlx::query(
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,bound_at) VALUES(?,1,0)",
        )
        .bind(cycle)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query("INSERT INTO recurring_cycle_policies(cycle_id,interest_id,interest_revision,purpose,item_limit,payload,recorded_at) VALUES(?,?,1,0,3,?,0)").bind(cycle).bind(interest.interest.id.get() as i64).bind(V22_BODY).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        assert!(tables.iter().any(|n| n == "recurring_cycle_policies"));
        assert!(!tables.iter().any(|n| n == "recurring_pages"));
        let guards:Vec<String>=sqlx::query_scalar("SELECT sql FROM sqlite_schema WHERE name IN('recurring_cycle_page_interface','recurring_cycle_item_interface') ORDER BY name").fetch_all(&mut c).await.unwrap();
        assert_eq!(guards.len(), 2);
        let before = prior_rows(&mut c, &tables, cycle).await;
        c.close().await.unwrap();
        (tables, before, cycle, interest, desired, guards)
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
            let rows = prior_rows(&mut c, &tables, cycle).await;
            c.close().await.unwrap();
            rows
        })
    };
    let mut failing = prior.clone();
    failing.push(migration(
        23,
        concat!(
            include_str!("../../migrations/0023_recurring_pending.sql"),
            "\nINSERT INTO absent_pending_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            23
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        22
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
            let actual:Vec<String>=sqlx::query_scalar("SELECT sql FROM sqlite_schema WHERE name IN('recurring_cycle_page_interface','recurring_cycle_item_interface') ORDER BY name").fetch_all(&mut c).await.unwrap();
            assert_eq!(actual, guards);
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM sqlite_schema WHERE name IN('recurring_pages','recurring_observations','recurring_identity_heads','recurring_candidates','recurring_selections','recurring_item_charges')").fetch_one(&mut c).await.unwrap(),0);
            c.close().await.unwrap();
        });
    }
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let expected46 = crate::persistence::native45_interest_fixture::legacy_rows_after46(&before);
    assert_eq!(observe(), expected46);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    assert_eq!(observe(), expected46);
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(23)))
    ));
    let owner =
        crate::persistence::store::StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap())
            .unwrap();
    block_on(async {
        use crate::persistence::{
            acquisitions::{
                DiscoveryCycleId, DiscoveryEligibility, DiscoveryPageEnd, DiscoveryPageKey,
                RecurringPageInput, RecurringPageItemInput,
            },
            catalogue::SourceItemIdentifier,
        };
        let c = owner.client();
        let cycle = DiscoveryCycleId::from_u64(cycle as u64).unwrap();
        let old = c
            .inspect_recurring_cycle_policy(principal, library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old.interest, interest);
        assert_eq!(old.explanation.snapshot.schema_version, 1);
        assert_eq!(old.explanation.parallelism.value.get(), 2);
        assert_eq!(old.explanation.policy.recurring_item_limit.get(), 3);
        assert_eq!(
            old.explanation.origins.recurring_item_limit,
            profiles::DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(old.recorded_at, 0);
        let same = c
            .revise_recurring_interest(principal, library, true, &key, 0, &desired)
            .await
            .unwrap();
        assert!(same.replayed);
        assert_eq!(same.snapshot, interest);
        let identifier = SourceItemIdentifier::parse("upgrade-canonical-item").unwrap();
        let found = c
            .find_source_item(principal, library, true, desired.source, &identifier)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.item, canonical.item);
        assert_eq!(found.identity, canonical.identity);
        let input = RecurringPageInput {
            cycle,
            key: DiscoveryPageKey::parse("upgraded-old-empty-cycle").unwrap(),
            expected_previous: 0,
            observed_at: 123,
            end: DiscoveryPageEnd::Exhausted,
            items: vec![RecurringPageItemInput {
                identifier,
                eligibility: DiscoveryEligibility::Eligible,
                published_at: None,
            }],
        };
        let saved = c
            .record_recurring_discovery_page(principal, library, true, input.clone())
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.page.policy, old);
        assert_eq!(saved.page.observations[0].item, canonical.item.id);
        assert_eq!(saved.page.observations[0].identity, canonical.identity.id);
        let pending = c
            .inspect_recurring_pending(
                principal,
                library,
                true,
                interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 1);
        assert_eq!(pending.items[0].item, canonical.item.id);
        assert!(pending.items[0].admission.is_none());
        let retry = c
            .record_recurring_discovery_page(principal, library, true, input)
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.page, saved.page);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(observe(), expected46);
    for (name, value) in files["files"].as_object().unwrap() {
        if name != "state.sqlite3" {
            assert!(
                std::fs::read(root.path().join(name)).unwrap()
                    == fixture_bytes(value.as_str().unwrap())
            )
        }
    }
}
