//! Genuine format23 canonical history, fixed native files and ledger survive format24.
use super::tests::{block_on, fixture_bytes, migration};
use super::*;
use crate::persistence::{
    StateAuthority,
    acquisitions::{
        DiscoveryCycleId, DiscoveryEligibility, DiscoveryPageEnd, DiscoveryPageKey,
        DiscoveryPageRef, RecurringPageInput, RecurringPageItemInput,
    },
    catalogue::SourceItemIdentifier,
    local_profiles::{ProfileKey, ProfileParent},
    prepare_database,
    recurring_interests::{
        self, InterestOperation, InterestOutcome, RecurringInterestInput, RecurringInterestKey,
    },
    sqlite::prepare_with,
    store::StoreOwner,
};
use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use taviolo_core::{
    policy::discovery::DiscoveryPatch,
    security::{LibraryId, PrincipalId},
};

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
        let mut result = Vec::new();
        for table in tables {
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                    .bind(table)
                    .fetch_all(&mut c)
                    .await
                    .unwrap();
            assert!(!columns.is_empty());
            let values = columns
                .iter()
                .map(|n| format!("quote(\"{}\")", n.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join("||'|'||");
            let filter = if table == "_sqlx_migrations" {
                "WHERE version<=23"
            } else {
                ""
            };
            let rows = sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!(
                "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
                table.replace('"', "\"\"")
            ))
            .build_query_scalar()
            .fetch_all(&mut c)
            .await
            .unwrap();
            result.push((table.clone(), rows));
        }
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        result
    })
}

pub(super) struct V23Fixture {
    pub(super) root: tempfile::TempDir,
    pub(super) files: serde_json::Value,
    pub(super) scope: (i64, i64),
    pub(super) cycle: i64,
    pub(super) item: i64,
    pub(super) job: i64,
    pub(super) tables: Vec<String>,
}
pub(super) fn v23_fixture() -> V23Fixture {
    let (root, files, scope, _, _, canonical, _) = super::interest_upgrade::v20_fixture();
    let prior = embedded()[..23].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        23
    );
    let principal = PrincipalId(scope.0 as u128);
    let library = LibraryId(scope.1 as u128);
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (cycle, item, job, tables) = block_on(async {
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
            profile: ProfileParent {
                key: ProfileKey::parse("pending-upgrade-policy").unwrap(),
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
            InterestOperation::revise(
                principal,
                library,
                true,
                &RecurringInterestKey::parse("source-upgrade-interest").unwrap(),
                0,
                &desired,
            )
            .unwrap(),
        )
        .await
        .unwrap()
        {
            InterestOutcome::Revised(v) => v.snapshot.interest.id,
            _ => panic!("old interest fixture"),
        };
        let cycle: i64 = sqlx::query_scalar("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(?,?,'source-upgrade-cycle',3,0) RETURNING id").bind(scope.0).bind(scope.1).fetch_one(&mut *tx).await.unwrap();
        sqlx::query(
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,bound_at) VALUES(?,1,0)",
        )
        .bind(cycle)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query("INSERT INTO recurring_cycle_policies(cycle_id,interest_id,interest_revision,purpose,item_limit,payload,recorded_at) VALUES(?,?,1,0,3,?,0)").bind(cycle).bind(interest.get() as i64).bind(super::pending_upgrade::V22_BODY).execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO discovery_page_heads(cycle_id,last_sequence) VALUES(?,0)")
            .bind(cycle)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO recurring_pages(cycle_id,sequence,observation_count,recorded_at) VALUES(?,1,1,0)").bind(cycle).execute(&mut *tx).await.unwrap();
        let item = canonical.item.id.get() as i64;
        let observation: i64 = sqlx::query_scalar("INSERT INTO recurring_observations(cycle_id,sequence,ordinal,interest_id,item_id,identity_id,eligibility,published_at) VALUES(?,1,1,?,?,?,1,123) RETURNING id").bind(cycle).bind(interest.get() as i64).bind(item).bind(canonical.identity.id.get() as i64).fetch_one(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO discovery_page_entries(cycle_id,sequence,ordinal,item_key,eligibility) VALUES(?,1,1,?,1)").bind(cycle).bind(format!("canonical-{item}")).execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO discovery_pages(cycle_id,sequence,page_key,observed_at,page_end,item_count) VALUES(?,1,'source-upgrade-old-page',123,0,1)").bind(cycle).execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO recurring_selections(cycle_id,lower_position,upper_position,recorded_at) VALUES(?,0,(SELECT max(id) FROM recurring_candidates WHERE interest_id=?),0)").bind(cycle).bind(interest.get() as i64).execute(&mut *tx).await.unwrap();
        let job: i64 = sqlx::query_scalar("SELECT j.id FROM acquisition_jobs j WHERE j.principal_id=? AND j.library_id=? AND NOT EXISTS(SELECT 1 FROM discovery_cycle_items x WHERE x.job_id=j.id) ORDER BY j.id LIMIT 1").bind(scope.0).bind(scope.1).fetch_one(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO recurring_item_charges(interest_id,item_id,identity_id,observation_id,cycle_id,item_key,ordinal,job_id) VALUES(?,?,?,?,?,?,1,?)").bind(interest.get() as i64).bind(item).bind(canonical.identity.id.get() as i64).bind(observation).bind(cycle).bind(format!("canonical-{item}")).bind(job).execute(&mut *tx).await.unwrap();
        sqlx::query(
            "INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) VALUES(?,?,1,?)",
        )
        .bind(cycle)
        .bind(format!("canonical-{item}"))
        .bind(job)
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let tables =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        c.close().await.unwrap();
        (cycle, item, job, tables)
    });
    drop(guard);
    V23Fixture {
        root,
        files,
        scope,
        cycle,
        item,
        job,
        tables,
    }
}
#[test]
fn v23_source_material_upgrade_preserves_original_canonical_page_charge_native_files_ledger_and_sequences()
 {
    let V23Fixture {
        root,
        files,
        scope,
        cycle,
        item,
        job,
        tables,
    } = v23_fixture();
    let prior = embedded()[..23].to_vec();
    let principal = PrincipalId(scope.0 as u128);
    let library = LibraryId(scope.1 as u128);
    let before = observe(root.path(), &tables);
    let mut failing = prior.clone();
    failing.push(migration(
        24,
        concat!(
            include_str!("../../migrations/0024_recurring_source_material.sql"),
            "\nINSERT INTO absent_source_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            24
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        23
    );
    assert_eq!(observe(root.path(), &tables), before);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let expected46 = crate::persistence::native45_interest_fixture::legacy_rows_after46(&before);
    assert_eq!(observe(root.path(), &tables), expected46);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    assert_eq!(observe(root.path(), &tables), expected46);
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(24)))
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
        let cycle = DiscoveryCycleId::from_u64(cycle as u64).unwrap();
        let reference = DiscoveryPageRef {
            cycle,
            sequence: NonZeroU64::MIN,
        };
        let old = c
            .inspect_recurring_discovery_page(principal, library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old.observations[0].item.get(), item as u64);
        assert_eq!(
            old.candidates[0].cycle_admission.unwrap().job.get(),
            job as u64
        );
        assert!(
            c.inspect_recurring_source_page(principal, library, true, reference)
                .await
                .unwrap()
                .is_none()
        );
        let retry = c
            .record_recurring_discovery_page(
                principal,
                library,
                true,
                RecurringPageInput {
                    cycle,
                    key: DiscoveryPageKey::parse("source-upgrade-old-page").unwrap(),
                    expected_previous: 0,
                    observed_at: 123,
                    end: DiscoveryPageEnd::More,
                    items: vec![RecurringPageItemInput {
                        identifier: SourceItemIdentifier::parse("upgrade-canonical-item").unwrap(),
                        eligibility: DiscoveryEligibility::Eligible,
                        published_at: Some(123),
                    }],
                },
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.page, old);
        use crate::persistence::acquisitions::{
            DiscoveryCycleKey, RecurringCyclePolicyInput, RecurringCyclePurpose,
            RecurringSourcePageInput, SourceAdapterTag, SourceItemMaterialInput,
            SourcePublicationInput, SourceRepresentationInput, SourceUri,
        };
        let fresh = c
            .open_discovery_cycle(
                principal,
                library,
                true,
                &DiscoveryCycleKey::parse("source-after-genuine-upgrade").unwrap(),
                NonZeroU32::new(3).unwrap(),
            )
            .await
            .unwrap()
            .cycle
            .id;
        c.bind_recurring_cycle_policy(
            principal,
            library,
            true,
            RecurringCyclePolicyInput {
                cycle: fresh,
                interest: old.policy.interest.interest.id,
                revision: 1,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: old.policy.context,
            },
        )
        .await
        .unwrap();
        let fresh_page = c
            .record_recurring_source_page(
                principal,
                library,
                true,
                RecurringSourcePageInput {
                    page: RecurringPageInput {
                        cycle: fresh,
                        key: DiscoveryPageKey::parse("source-after-upgrade-page").unwrap(),
                        expected_previous: 0,
                        observed_at: 124,
                        end: DiscoveryPageEnd::Exhausted,
                        items: vec![RecurringPageItemInput {
                            identifier: SourceItemIdentifier::parse("new-after-genuine-upgrade")
                                .unwrap(),
                            eligibility: DiscoveryEligibility::Eligible,
                            published_at: None,
                        }],
                    },
                    adapter: SourceAdapterTag::parse("owned-upgrade/v1").unwrap(),
                    document: SourceUri::from_owned(
                        "https://owned.example.test/upgraded-feed".into(),
                    )
                    .unwrap(),
                    continuation: None,
                    items: vec![SourceItemMaterialInput {
                        publication: SourcePublicationInput {
                            raw: None,
                            unix_seconds: None,
                        },
                        representations: vec![SourceRepresentationInput {
                            source: SourceUri::from_owned(
                                "https://owned.example.test/upgraded-media".into(),
                            )
                            .unwrap(),
                            media_type: None,
                            declared_length: None,
                        }],
                    }],
                },
            )
            .await
            .unwrap();
        assert!(!fresh_page.replayed);
        assert!(fresh_page.record.page.observations[0].item.get() > item as u64);
        let resolved = c
            .resolve_recurring_source_representation(
                principal,
                library,
                true,
                fresh_page.record.items[0].representations[0],
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.source.expose_secret(),
            "https://owned.example.test/upgraded-media"
        );
        assert_eq!(
            c.inspect_recurring_discovery_page(principal, library, true, reference)
                .await
                .unwrap()
                .unwrap(),
            old
        );
    });
    block_on(owner.shutdown()).unwrap();
}
