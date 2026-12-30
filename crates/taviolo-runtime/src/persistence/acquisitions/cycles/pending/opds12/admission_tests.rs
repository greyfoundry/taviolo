//! One existing caller transaction owns the job, XML companion, permanent charge and counter.
use super::*;
use crate::persistence::{StateAuthority, native39_fixture, prepare_database, store::StoreOwner};
use sqlx::{ConnectOptions, Connection};
use taviolo_core::policy::discovery::DiscoveryBounds;

#[test]
fn original_xml_selected_charge_uses_the_callers_transaction_and_rolls_back_every_effect() {
    let root = tempfile::tempdir().unwrap();
    let fixture = native39_fixture::restore(root.path());
    prepare_database(root.path()).unwrap();
    let principal = PrincipalId(fixture["principal"].as_u64().unwrap() as u128);
    let library = LibraryId(fixture["library"].as_u64().unwrap() as u128);
    let cycle = DiscoveryCycleId::from_u64(fixture["projected_cycle"].as_u64().unwrap()).unwrap();
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let reference = Opds12RepresentationRef {
        observation: RecurringObservationRef {
            page: DiscoveryPageRef {
                cycle,
                sequence: NonZeroU64::MIN,
            },
            ordinal: NonZeroU16::MIN,
        },
        ordinal: NonZeroU8::MIN,
    };
    let input = || RecurringOpds12HttpItem {
        cycle,
        representation: reference,
        request_key: AcquisitionKey::parse("owned-held-xml-original").unwrap(),
        max_bytes: 4096,
        max_attempts: 2,
    };
    let n = |v| NonZeroU32::new(v).unwrap();
    let limits = RecurringAdmissionLimits {
        max_pending: n(16),
        discovery_bounds: DiscoveryBounds {
            minimum_interval_seconds: n(30),
            max_recurring_items: 16,
            max_backfill_admissions: 4,
            max_recent_selection: 64,
        },
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    };
    runtime.block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new().filename(authority.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema", "OFF").connect().await.unwrap();
        let mut source = SourceRuntime::new(authority.root());
        let scope = Scope::new(principal, library, true).unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let saved = admission::admit(&mut tx, &mut source, scope, input(), limits).await.unwrap();
        assert!(!saved.admission.replayed);
        assert!(admission::check(&mut tx, saved.admission.charge).await.unwrap());
        let during: (i64,i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM recurring_opds12_charges),(SELECT count(*) FROM recurring_item_charges),(SELECT count(*) FROM discovery_cycle_items),(SELECT sum(admitted) FROM discovery_cycles)").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(during, (1,1,1,1,1));
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());
        tx.rollback().await.unwrap();
        let after: (i64,i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM recurring_opds12_charges),(SELECT count(*) FROM recurring_item_charges),(SELECT count(*) FROM discovery_cycle_items),(SELECT sum(admitted) FROM discovery_cycles)").fetch_one(&mut c).await.unwrap();
        assert_eq!(after, (0,0,0,0,0));
        assert_eq!(pages::metadata(&mut c, scope, cycle).await.unwrap().unwrap().items[0].representations[0], reference);
        drop(source); c.close().await.unwrap();
    });
    drop(authority);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime.block_on(async {
        let saved = owner
            .client()
            .admit_recurring_opds12_http_item(principal, library, true, input(), limits)
            .await
            .unwrap();
        assert!(!saved.admission.replayed);
        assert_eq!(saved.admission.record.id.get(), 1);
        assert_eq!(saved.admission.charge.ordinal.get(), 1);
        owner.shutdown().await.unwrap();
    });
}
