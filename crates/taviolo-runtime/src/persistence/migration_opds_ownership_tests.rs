//! Genuine format30 complete OPDS projections/charges and earlier protected history survive31.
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
pub(super) type Columns = BTreeMap<String, Vec<String>>;
fn observe(
    root: &std::path::Path,
    columns: Option<&Columns>,
) -> (Columns, Vec<(String, Vec<String>)>) {
    observe_prefix(root, columns, 30)
}
pub(super) fn observe_prefix(
    root: &std::path::Path,
    columns: Option<&Columns>,
    prefix: u32,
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
                format!("WHERE version<={prefix}")
            } else {
                String::new()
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
fn genuine30_original_opds_projection_charge_history_and_files_survive31_rollback_and_native_ownership()
 {
    let (
        root,
        files,
        scope,
        saved,
        admitted,
        run,
        configurations28,
        catalogs29,
        _projection_cycle,
        opds30,
    ) = genuine30_fixture();
    let prior = embedded()[..30].to_vec();
    let (principal, library) = (PrincipalId(scope.0 as u128), LibraryId(scope.1 as u128));
    let (columns, before) = observe(root.path(), None);
    let key = std::fs::read(root.path().join("acquisition.key")).unwrap();
    let mut failing = prior.clone();
    failing.push(migration(
        31,
        concat!(
            include_str!("../../migrations/0031_owned_opds2_runs.sql"),
            "\nINSERT INTO absent_opds2_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            31
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        30
    );
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "failed31 changed original rows/ledger"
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
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='recurring_opds2_runs')",
            )
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert!(absent, "failed31 left partial schema");
            c.close().await.unwrap();
        });
    }
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 45);
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "31 changed original rows/first30 ledger"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 45);
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "repeated preparation changed prior history"
    );
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(31)))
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
        "normal31 prior reads changed genuine30 rows/ledger"
    );
    assert!(std::fs::read(root.path().join("acquisition.key")).unwrap() == key);
    // Recover the actual protected projection and permanent original OPDS charge
    // produced by the published format-30 contract, before adding new ownership work.
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let original_policy = block_on(async {
        let c = owner.client();
        let record = c
            .inspect_opds2_projection(
                principal,
                library,
                true,
                opds30.representation.observation.page.cycle,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.items.len(), 2);
        assert_eq!(record.catalog.reference, catalogs29[0]);
        assert!(
            c.project_supplied_opds2_catalog(
                principal,
                library,
                true,
                acquisitions::Opds2ProjectionInput {
                    cycle: record.page.reference.cycle,
                    catalog: record.catalog.reference,
                    eligibility: vec![acquisitions::DiscoveryEligibility::Eligible; 2]
                }
            )
            .await
            .unwrap()
            .replayed
        );
        let replay = c
            .admit_recurring_opds2_http_item(
                principal,
                library,
                true,
                acquisitions::RecurringOpds2HttpItem {
                    cycle: opds30.admission.charge.cycle,
                    representation: opds30.representation,
                    request_key: acquisitions::AcquisitionKey::parse(
                        "genuine30-original-opds-charge",
                    )
                    .unwrap(),
                    max_bytes: 128,
                    max_attempts: 2,
                },
                acquisitions::RecurringAdmissionLimits {
                    max_pending: std::num::NonZeroU32::new(64).unwrap(),
                    discovery_bounds: record.page.policy.context.discovery_bounds,
                    parallelism_ceiling: NonZeroU16::new(
                        record.page.policy.context.parallelism.operator_ceiling,
                    )
                    .unwrap(),
                },
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, opds30.admission.charge);
        assert_eq!(replay.admission.record.id, opds30.admission.record.id);
        owner.shutdown().await.unwrap();
        record.page.policy
    });
    assert!(
        observe(root.path(), Some(&columns)).1 == before,
        "replaying published30 projection or original charge rewrote history"
    );
    assert!(std::fs::read(root.path().join("acquisition.key")).unwrap() == key);
    // New typed ownership uses fresh scoped source/interest/schedule rows in the
    // genuinely upgraded root. The old held feed attempt remains untouched.
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        use crate::persistence::recurring_interests::{
            RecurringInterestInput, RecurringInterestKey,
        };
        use acquisitions::*;
        let c = owner.client();
        let source = c
            .register_discovery_source(
                principal,
                library,
                true,
                &DiscoverySourceNamespace::parse("genuine31-owned-account").unwrap(),
                &DiscoverySourceIdentifier::parse("genuine31-owned-opds").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let configuration = c
            .revise_opds2_source_configuration(
                principal,
                library,
                true,
                source,
                0,
                Opds2SourceConfigurationInput {
                    document: SourceUri::from_owned(
                        "https://owned.example.test/genuine31-owned-catalog.json".into(),
                    )
                    .unwrap(),
                    limits: crate::adapters::sources::opds::OpdsLimits::new(
                        65536, 64, 16, 4096, 4, 4096,
                    )
                    .unwrap(),
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let interest = c
            .revise_recurring_interest(
                principal,
                library,
                true,
                &RecurringInterestKey::parse("genuine31-owned-interest").unwrap(),
                0,
                &RecurringInterestInput {
                    source,
                    profile: original_policy.interest.profile.clone(),
                    enabled: true,
                    discovery: original_policy.interest.discovery,
                },
            )
            .await
            .unwrap()
            .snapshot;
        let desired = original_policy.explanation.policy;
        let schedule = c
            .revise_interval_schedule(
                principal,
                library,
                true,
                &IntervalScheduleKey::parse("genuine31-owned-schedule").unwrap(),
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
        c.bind_recurring_opds2_schedule(
            principal,
            library,
            true,
            interest.interest.id,
            schedule.reference.schedule,
        )
        .await
        .unwrap();
        let input = RecurringOpds2RunInput {
            schedule: schedule.reference,
            previous: None,
            observed_at: 100,
            interest_revision: 1,
            configuration,
            alias: None,
            context: original_policy.context,
            adapter: Opds2RunAdapter::Opds2V1,
            max_attempts: std::num::NonZeroU32::new(2).unwrap(),
        };
        let planned = c
            .plan_next_recurring_opds2_run(principal, library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(!planned.replayed);
        assert_eq!(planned.record.attempts, 0);
        let Opds2RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_run(
                principal,
                library,
                true,
                planned.record.id,
                Opds2RunClaimLimits {
                    max_active: NonZeroU16::new(2).unwrap(),
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                    opds: crate::adapters::sources::opds::OpdsLimits::new(
                        65536, 64, 16, 4096, 4, 4096,
                    )
                    .unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("missing genuine31 claim beside retained held feed work")
        };
        assert_eq!(claim.lease.attempt().generation.get(), 1);
        c.cancel_recurring_opds2_run(principal, library, true, planned.record.id)
            .await
            .unwrap();
        let retired = c
            .reconcile_recurring_opds2_run(
                principal,
                library,
                true,
                claim.lease,
                Opds2RunFailureDisposition::Fail,
            )
            .await
            .unwrap();
        assert_eq!(retired.state, taviolo_core::jobs::JobState::Cancelled);
        assert_eq!(retired.attempts, 1);
        let replay = c
            .plan_next_recurring_opds2_run(principal, library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, planned.record.id);
        assert_eq!(replay.record.trigger.cycle.admitted, 0);
        owner.shutdown().await.unwrap();
    });
    let after = observe(root.path(), Some(&columns)).1;
    for ((table, old), (same, new)) in before.iter().zip(&after) {
        assert_eq!(table, same);
        if table != "sqlite_sequence" {
            assert!(
                old.iter().all(|row| new.contains(row)),
                "new ownership changed an original row in {table}"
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
    assert!(old_seq.keys().all(|key| new_seq.contains_key(key)));
    assert_eq!(
        new_seq
            .keys()
            .filter(|key| !old_seq.contains_key(*key))
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["recurring_opds2_runs"]
    );
    assert_eq!(new_seq["recurring_opds2_runs"], 1);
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
            "sequence must advance only by actual new ownership rows: {name}"
        );
    }
    assert!(std::fs::read(root.path().join("acquisition.key")).unwrap() == key);
}

// Shared actual published-layout preparation; callers add only later forward migrations.
type V30Fixture = (
    tempfile::TempDir,
    serde_json::Value,
    (i64, i64),
    acquisitions::RecurringSourcePageSaved,
    acquisitions::RecurringSourceItemAdmission,
    acquisitions::RecurringFeedRunId,
    [acquisitions::Opds2SourceConfigurationRef; 2],
    [acquisitions::Opds2CatalogRef; 2],
    DiscoveryCycleId,
    acquisitions::RecurringOpds2ItemAdmission,
);
pub(super) fn genuine30_fixture() -> V30Fixture {
    let super::source_material_upgrade::V23Fixture {
        root, files, scope, ..
    } = super::source_material_upgrade::v23_fixture();
    let prior = embedded()[..30].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        30
    );
    let (principal, library) = (PrincipalId(scope.0 as u128), LibraryId(scope.1 as u128));
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (saved, admitted, run, configurations28, catalogs29, _projection_cycle, opds30) = block_on(
        async {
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
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='recurring_opds2_runs')",
            )
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert!(absent, "fixture must actually precede31");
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
            let (catalogs29, projection_cycle) =
                acquisitions::opds_catalog_29_fixture_on_connection(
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
            let opds30 = acquisitions::opds_projection_30_fixture_on_connection(
                &mut tx,
                guard.root(),
                principal,
                library,
                catalogs29[0],
                projection_cycle,
            )
            .await
            .unwrap();
            let original_opds_counts:(i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds2_modes),(SELECT count(*) FROM recurring_opds2_pages),(SELECT count(*) FROM recurring_opds2_items),(SELECT count(*) FROM recurring_opds2_charges)").fetch_one(&mut *tx).await.unwrap();
            assert_eq!(original_opds_counts, (1, 1, 2, 1));
            tx.commit().await.unwrap();
            c.close().await.unwrap();
            (
                saved,
                admitted,
                run,
                configurations28,
                catalogs29,
                projection_cycle,
                opds30,
            )
        },
    );
    drop(guard);
    (
        root,
        files,
        scope,
        saved,
        admitted,
        run,
        configurations28,
        catalogs29,
        _projection_cycle,
        opds30,
    )
}
