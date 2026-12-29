use super::*;
use crate::persistence::{StateAuthority, store::StoreOwner};
use sqlx::{ConnectOptions, Connection};

#[test]
fn opds_projection_selected_link_and_canonical_job_share_the_held_transaction_and_rollback_all_companions()
 {
    let fixture = opds_admission_fixture();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let guard = StateAuthority::try_acquire(fixture.root.path()).unwrap();
    let input = || Opds2ProjectionInput {
        cycle: fixture.cycle,
        catalog: fixture.catalog,
        eligibility: vec![DiscoveryEligibility::Eligible; 2],
    };
    rt.block_on(async {
        let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();
        let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();let mut runtime=SourceRuntime::new(guard.root());let scope=Scope::new(fixture.scope.principal,fixture.scope.library,true).unwrap();
        let projection=match apply(&mut tx,&mut runtime,OpdsOperation::Project {scope,input:input()}).await.unwrap() {OpdsOutcome::Saved(v)=>*v,_=>panic!("missing held original projection")};
        let reference=projection.record.items[0].representations[0];
        let admitted=match apply(&mut tx,&mut runtime,OpdsOperation::Admit {scope,input:Box::new(RecurringOpds2HttpItem {cycle:fixture.cycle,representation:reference,request_key:AcquisitionKey::parse("owned-held-opds-job").unwrap(),max_bytes:128,max_attempts:2}),limits:fixture.limits}).await.unwrap() {
            OpdsOutcome::Admitted(v)=>v,_=>panic!("missing held selected original charge"),
        };
        assert_eq!(admitted.admission.charge.ordinal.get(),1);assert_eq!(admitted.admission.charge.interest,fixture.interest);
        let counts:(i64,i64,i64,i64,i64,i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds2_modes),(SELECT count(*) FROM recurring_opds2_pages),(SELECT count(*) FROM recurring_opds2_items),(SELECT count(*) FROM recurring_opds2_charges),(SELECT count(*) FROM recurring_item_charges),(SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM acquisition_inputs),(SELECT count(*) FROM recurring_observations),(SELECT admitted FROM discovery_cycles WHERE id=?)")
            .bind(fixture.cycle.get() as i64).fetch_one(&mut *tx).await.unwrap();assert_eq!(counts,(1,1,2,1,1,1,1,2,1));
        assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());assert!(StateAuthority::try_acquire(fixture.root.path()).is_err());
        tx.rollback().await.unwrap();drop(runtime);c.close().await.unwrap();
    });
    drop(guard);
    let owner = StoreOwner::open(fixture.root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_opds2_projection(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                fixture.cycle
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_recurring_pending(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                fixture.interest,
                None,
                NonZeroU16::new(8).unwrap()
            )
            .await
            .unwrap()
            .items
            .is_empty()
        );
        let projected = c
            .project_supplied_opds2_catalog(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                input(),
            )
            .await
            .unwrap();
        assert!(!projected.replayed);
        let admitted = c
            .admit_recurring_opds2_http_item(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                RecurringOpds2HttpItem {
                    cycle: fixture.cycle,
                    representation: projected.record.items[0].representations[0],
                    request_key: AcquisitionKey::parse("owned-held-opds-job").unwrap(),
                    max_bytes: 128,
                    max_attempts: 2,
                },
                fixture.limits,
            )
            .await
            .unwrap();
        assert!(!admitted.admission.replayed);
        assert_eq!(admitted.admission.record.id.get(), 1);
        assert_eq!(admitted.admission.charge.ordinal.get(), 1);
        owner.shutdown().await.unwrap();
    });
}
