//! The original XML projection participates in its caller's held native transaction.
use super::*;
use crate::persistence::{StateAuthority, native38_fixture, prepare_database};
use sqlx::{ConnectOptions, Connection};
#[test]
fn complete_original_xml_projection_rolls_back_with_the_callers_transaction_and_retries() {
    let root = tempfile::tempdir().unwrap();
    let fixture = native38_fixture::restore(root.path());
    prepare_database(root.path()).unwrap();
    let principal = PrincipalId(fixture["principal"].as_u64().unwrap() as u128);
    let library = LibraryId(fixture["library"].as_u64().unwrap() as u128);
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let input = rt.block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect().await.unwrap();
        let (id, cycle, source, revision): (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT r.id,r.cycle_id,o.document_source,o.document_revision FROM recurring_opds12_runs r JOIN recurring_opds12_observations o ON o.run_id=r.id"
        ).fetch_one(&mut c).await.unwrap();
        let scope = Scope::new(principal, library, true).unwrap();
        let mut runtime = SourceRuntime::new(guard.root());
        let input = Opds12ProjectionInput {
            cycle: DiscoveryCycleId::from_u64(cycle as u64).unwrap(),
            document: Opds12DocumentRef {
                source: crate::persistence::acquisitions::DiscoverySourceId::from_u64(source as u64).unwrap(),
                revision: NonZeroU64::new(revision as u64).unwrap(),
            },
            eligibility: vec![DiscoveryEligibility::Eligible],
        };
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let before: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM recurring_pages),(SELECT count(*) FROM recurring_observations)"
        ).fetch_one(&mut *tx).await.unwrap();
        require_absent(&mut tx, scope, input.cycle).await.unwrap();
        let saved = pages::record(
            &mut tx, &mut runtime, scope, input.clone(),
            Some(crate::persistence::acquisitions::RecurringOpds12RunId::from_u64(id as u64).unwrap()),
        ).await.unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.record.items.len(), 1);
        assert_eq!(require_absent(&mut tx, scope, input.cycle).await.unwrap_err(), AcquisitionError::Opds12ProjectionInterface);
        let observation = &saved.record.page.observations[0];
        let native_observation: i64 = sqlx::query_scalar(
            "SELECT id FROM recurring_observations WHERE cycle_id=? AND sequence=1 AND ordinal=1"
        ).bind(input.cycle.get() as i64).fetch_one(&mut *tx).await.unwrap();
        let charge = CanonicalChargeInput {
            interest: saved.record.page.policy.interest.interest.id,
            item: observation.item,
            identity: observation.identity,
            observation: native_observation,
            source: None,
        };
        assert_eq!(require_charge_interface(&mut tx, charge, input.cycle).await.unwrap_err(), AcquisitionError::Opds12ProjectionInterface);
        assert_eq!(pages::metadata(&mut tx, scope, input.cycle).await.unwrap(), Some(saved.record));
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());
        let during: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM recurring_pages),(SELECT count(*) FROM recurring_observations)"
        ).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(during, (before.0 + 1, before.1 + 1));
        tx.rollback().await.unwrap();
        assert!(pages::metadata(&mut c, scope, input.cycle).await.unwrap().is_none());
        require_absent(&mut c, scope, input.cycle).await.unwrap();
        let after: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM recurring_pages),(SELECT count(*) FROM recurring_observations)"
        ).fetch_one(&mut c).await.unwrap();
        assert_eq!(after, before);
        let companions: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM recurring_opds12_pages),(SELECT count(*) FROM recurring_opds12_items)"
        ).fetch_one(&mut c).await.unwrap();
        assert_eq!(companions, (0, 0));
        drop(runtime);
        c.close().await.unwrap();
        input
    });
    drop(guard);
    let owner =
        crate::persistence::store::StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap())
            .unwrap();
    rt.block_on(async {
        let saved = owner
            .client()
            .project_recurring_opds12_run(
                principal,
                library,
                true,
                crate::persistence::acquisitions::RecurringOpds12RunId::from_u64(
                    fixture["xml_run"].as_u64().unwrap(),
                )
                .unwrap(),
                input.eligibility,
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        owner.shutdown().await.unwrap();
    });
}
