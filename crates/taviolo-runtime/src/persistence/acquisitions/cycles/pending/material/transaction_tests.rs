use super::*;
use crate::persistence::{StateAuthority, acquisitions, store::StoreOwner};
use sqlx::{ConnectOptions, Connection};

fn input(page: RecurringPageInput) -> RecurringSourcePageInput {
    RecurringSourcePageInput {
        items: page
            .items
            .iter()
            .map(|_| SourceItemMaterialInput {
                publication: SourcePublicationInput {
                    raw: None,
                    unix_seconds: None,
                },
                representations: vec![SourceRepresentationInput {
                    source: acquisitions::SourceUri::from_owned(
                        "https://owned.example.test/original".into(),
                    )
                    .unwrap(),
                    media_type: None,
                    declared_length: None,
                }],
            })
            .collect(),
        page,
        adapter: SourceAdapterTag::parse("owned-fixture/v1").unwrap(),
        document: acquisitions::SourceUri::from_owned("https://owned.example.test/feed".into())
            .unwrap(),
        continuation: None,
    }
}

#[test]
fn source_page_and_resolved_charge_share_the_callers_held_transaction_and_all_rows_rollback_with_it()
 {
    let acquisitions::RecurringPendingFixture {
        root,
        scope,
        policy,
        page,
    } = acquisitions::recurring_pending_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema", "OFF").connect().await.unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut runtime = SourceRuntime::new(guard.root());
        let context = Scope::new(scope.principal, scope.library, true).unwrap();
        let saved = pages::record(&mut tx, &mut runtime, context, input(page.clone())).await.unwrap();
        let reference = saved.record.items[0].representations[0];
        // Ordinary partial writes must refuse inside a valid held transaction.
        assert!(sqlx::query("INSERT INTO recurring_pages(cycle_id,sequence,observation_count,recorded_at) VALUES(?,2,0,0)")
            .bind(policy.cycle.get() as i64).execute(&mut *tx).await.is_err());
        for statement in [
            "UPDATE recurring_source_modes SET adapter_tag=adapter_tag",
            "DELETE FROM recurring_source_modes",
            "UPDATE recurring_source_pages SET has_continuation=has_continuation",
            "DELETE FROM recurring_source_pages",
            "UPDATE recurring_source_items SET representation_count=representation_count",
            "DELETE FROM recurring_source_items",
        ] { assert!(sqlx::raw_sql(statement).execute(&mut *tx).await.is_err()); }
        let admitted = admission::admit(&mut tx, &mut runtime, context, RecurringSourceHttpItem { cycle: policy.cycle, representation: reference, request_key: AcquisitionKey::parse("held-source-job").unwrap(), max_bytes: 1024, max_attempts: 2 }, RecurringAdmissionLimits { max_pending: NonZeroU32::new(16).unwrap(), discovery_bounds: policy.context.discovery_bounds, parallelism_ceiling: NonZeroU16::new(8).unwrap() }).await.unwrap();
        assert!(!admitted.admission.replayed);
        for statement in ["UPDATE recurring_source_charges SET representation_ordinal=representation_ordinal", "DELETE FROM recurring_source_charges"] {
            assert!(sqlx::raw_sql(statement).execute(&mut *tx).await.is_err());
        }
        let counts: (i64,i64,i64,i64,i64,i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM recurring_source_modes),(SELECT count(*) FROM recurring_source_pages),(SELECT count(*) FROM recurring_source_items),(SELECT count(*) FROM recurring_source_charges),(SELECT count(*) FROM recurring_item_charges),(SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM acquisition_inputs),(SELECT count(*) FROM recurring_observations),(SELECT admitted FROM discovery_cycles WHERE id=?)").bind(policy.cycle.get() as i64).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(counts, (1,1,2,1,1,1,1,2,1));
        assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        tx.rollback().await.unwrap(); drop(runtime); c.close().await.unwrap();
    });
    drop(guard);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_recurring_discovery_page_head(
                scope.principal,
                scope.library,
                true,
                policy.cycle
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                policy.interest,
                None,
                NonZeroU16::new(16).unwrap()
            )
            .await
            .unwrap()
            .items
            .is_empty()
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, policy.cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            0
        );
        let saved = c
            .record_recurring_source_page(scope.principal, scope.library, true, input(page))
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.record.page.observations[0].item.get(), 1);
        owner.shutdown().await.unwrap();
    });
}
