//! Actual published31 plans/claims and all earlier protected custody survive32.
use super::{
    opds2_ownership_upgrade::{genuine30_fixture, observe_prefix},
    tests::{block_on, fixture_bytes, migration},
    *,
};
use crate::persistence::{
    StateAuthority, acquisitions, prepare_database, sqlite::prepare_with, store::StoreOwner,
};
use sqlx::{ConnectOptions, Connection};
use std::num::NonZeroU16;
use taviolo_core::{
    jobs::JobState,
    security::{LibraryId, PrincipalId},
};

#[test]
fn genuine31_original_opds_plan_claim_catalog_projection_charge_ledger_and_files_survive32_rollback_and_idempotent_preparation()
 {
    let (root, files, scope, _material, _charge, feed, configurations, catalogs, _cycle, original) =
        genuine30_fixture();
    let prior = embedded()[..31].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        31
    );
    let (principal, library) = (PrincipalId(scope.0 as u128), LibraryId(scope.1 as u128));
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let run = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        assert!(!sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM pragma_table_info('recurring_opds2_runs') WHERE name='mode')").fetch_one(&mut c).await.unwrap());
        assert!(!sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='recurring_opds2_observations')").fetch_one(&mut c).await.unwrap());
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let run = acquisitions::opds_run_31_upgrade_fixture_on_connection(
            &mut tx,
            principal,
            library,
            original.admission.charge.cycle,
            configurations[1],
        )
        .await
        .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM recurring_opds2_runs WHERE phase=1 AND attempts=1"
            )
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
            1
        );
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut *tx)
                .await
                .unwrap()
                .is_empty()
        );
        tx.commit().await.unwrap();
        c.close().await.unwrap();
        run
    });
    drop(guard);
    let (columns, before) = observe_prefix(root.path(), None, 31);
    let key = std::fs::read(root.path().join("acquisition.key")).unwrap();
    let mut failed = prior.clone();
    failed.push(migration(
        32,
        concat!(
            include_str!("../../migrations/0032_owned_opds2_observations.sql"),
            "\nINSERT INTO absent_owned_opds32_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failed),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            32
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        31
    );
    assert_eq!(observe_prefix(root.path(), Some(&columns), 31).1, before);
    {
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            assert!(!sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM pragma_table_info('recurring_opds2_runs') WHERE name='mode')").fetch_one(&mut c).await.unwrap());
            assert!(!sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name IN('recurring_opds2_dispatches','recurring_opds2_observations','recurring_opds2_pending_results'))").fetch_one(&mut c).await.unwrap());
            c.close().await.unwrap();
        });
    }
    for _ in 0..2 {
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 37);
        assert_eq!(
            observe_prefix(root.path(), Some(&columns), 31).1,
            before,
            "forward32 changed a published31 field, row, sequence or ledger"
        );
    }
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(32)))
    ));
    assert_eq!(
        std::fs::read(root.path().join("acquisition.key")).unwrap(),
        key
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
        let actual = c
            .inspect_recurring_opds2_run(principal, library, true, run)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(actual.mode, acquisitions::Opds2RunMode::Observe);
        assert_eq!(actual.state, JobState::Running);
        assert_eq!(actual.attempts, 1);
        assert_eq!(actual.configuration.reference, configurations[1]);
        assert!(
            c.inspect_recurring_opds2_run_lease(principal, library, true, run)
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            c.inspect_recurring_opds2_run_observation(principal, library, true, run)
                .await
                .unwrap()
                .is_none()
        );
        let held = c
            .inspect_recurring_feed_run(principal, library, true, feed)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(held.state, JobState::Running);
        assert_eq!(held.attempts, 1);
        let projected = c
            .inspect_opds2_projection(principal, library, true, original.admission.charge.cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(projected.catalog.reference, catalogs[0]);
        assert_eq!(projected.items.len(), 2);
        let retained = c
            .resolve_opds2_catalog(principal, library, true, catalogs[0])
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.private_bytes().len(), 8193);
        assert_eq!(retained.catalog().publications().len(), 2);
        let retry = c
            .admit_recurring_opds2_http_item(
                principal,
                library,
                true,
                acquisitions::RecurringOpds2HttpItem {
                    cycle: original.admission.charge.cycle,
                    representation: original.representation,
                    request_key: acquisitions::AcquisitionKey::parse(
                        "genuine30-original-opds-charge",
                    )
                    .unwrap(),
                    max_bytes: 128,
                    max_attempts: 2,
                },
                acquisitions::RecurringAdmissionLimits {
                    max_pending: std::num::NonZeroU32::new(64).unwrap(),
                    discovery_bounds: projected.page.policy.context.discovery_bounds,
                    parallelism_ceiling: NonZeroU16::new(
                        projected.page.policy.context.parallelism.operator_ceiling,
                    )
                    .unwrap(),
                },
            )
            .await
            .unwrap();
        assert!(retry.admission.replayed);
        assert_eq!(retry.admission.charge, original.admission.charge);
        assert_eq!(retry.admission.record.id, original.admission.record.id);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(
        observe_prefix(root.path(), Some(&columns), 31).1,
        before,
        "normal current-format reads/retry rewrote original31 history"
    );
    assert_eq!(
        std::fs::read(root.path().join("acquisition.key")).unwrap(),
        key
    );
}
