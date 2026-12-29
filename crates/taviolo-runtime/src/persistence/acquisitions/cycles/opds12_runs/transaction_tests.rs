use super::*;
use crate::persistence::{StateAuthority, store::StoreOwner};
use sqlx::{ConnectOptions, Connection};
use std::num::NonZeroU16;

#[test]
fn opds12_plan_claim_cancel_and_retirement_share_the_callers_held_transaction_and_rollback_every_companion()
 {
    let (root, scope, input) = opds12_run_37_fixture();
    let before_key = std::fs::read(root.path().join("acquisition.key")).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let limits = Opds12RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: crate::adapters::sources::opds::Opds12Limits::new(
            crate::adapters::sources::opds::Opds12Bounds {
                bytes: 65536,
                entries: 64,
                depth: 16,
                text: 4096,
                links: 4,
                events: 4096,
                attributes: 32,
                namespaces: 128,
            },
        )
        .unwrap(),
    };
    rt.block_on(async {
  let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();
  let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();let mut runtime=SourceRuntime::new(guard.root());let scope=Scope::new(scope.principal,scope.library,true).unwrap();
  let record=match apply(&mut tx,&mut runtime,Opds12RunOperation::Plan{scope,input:Box::new(input)}).await.unwrap(){Opds12RunOutcome::Planned(Some(v))=>v.record,_=>panic!("missing held OPDS plan")};
  let claim=match apply(&mut tx,&mut runtime,Opds12RunOperation::Claim{scope,id:record.id,limits}).await.unwrap(){Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Claimed(v))=>v,_=>panic!("missing held OPDS claim")};
  let cancelled=match apply(&mut tx,&mut runtime,Opds12RunOperation::Cancel{scope,id:record.id}).await.unwrap(){Opds12RunOutcome::Record(Some(v))=>v,_=>panic!("missing held OPDS cancellation")};assert_eq!(cancelled.state,JobState::Cancelling);
  let retired=match apply(&mut tx,&mut runtime,Opds12RunOperation::Reconcile{scope,lease:claim.lease,disposition:Opds12RunFailureDisposition::Fail}).await.unwrap(){Opds12RunOutcome::Stopped(v)=>v,_=>panic!("missing held OPDS retirement")};assert_eq!(retired.state,JobState::Cancelled);
  let rows:(i64,i64,i64,i64,i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM interval_occurrences),(SELECT count(*) FROM discovery_cycles),(SELECT count(*) FROM recurring_cycle_policies),(SELECT count(*) FROM recurring_opds12_runs),(SELECT count(*) FROM recurring_opds12_attempts),(SELECT count(*) FROM recurring_opds12_attempts WHERE active_run_id IS NOT NULL),(SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM discovery_pages)").fetch_one(&mut *tx).await.unwrap();assert_eq!(rows,(1,2,2,1,1,0,0,0));
  assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());assert!(StateAuthority::try_acquire(root.path()).is_err());
  tx.rollback().await.unwrap();drop(runtime);c.close().await.unwrap();
 });
    drop(guard);
    assert_eq!(
        std::fs::read(root.path().join("acquisition.key")).unwrap(),
        before_key
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_interval_schedule(scope.principal, scope.library, true, input.schedule)
                .await
                .unwrap()
                .unwrap()
                .last
                .is_none()
        );
        let planned = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(!planned.replayed);
        assert_eq!(planned.record.id.get(), 1);
        assert_eq!(planned.record.trigger.cycle.id.get(), 2);
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                planned.record.id,
                limits,
            )
            .await
            .unwrap()
        else {
            panic!("missing fresh original claim after caller rollback")
        };
        assert_eq!(claim.lease.attempt().generation.get(), 1);
        owner.shutdown().await.unwrap();
    });
}
