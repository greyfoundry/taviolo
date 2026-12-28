//! Synthetic in-process ownership and native transaction tests; no source effects.
use super::*;
use crate::persistence::{StateAuthority, local_authority::ProvisionedScope, store::StoreOwner};
use sqlx::{ConnectOptions, Connection};
mod host_cooldown;
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn limits() -> FeedRunClaimLimits {
    FeedRunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(30).unwrap(),
        feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
    }
}
async fn open(root: &std::path::Path) -> SqliteConnection {
    sqlx::sqlite::SqliteConnectOptions::new()
        .filename(root.join("state.sqlite3"))
        .foreign_keys(true)
        .pragma("trusted_schema", "OFF")
        .connect()
        .await
        .unwrap()
}
fn scope(s: &ProvisionedScope) -> Scope {
    Scope::new(s.principal, s.library, true).unwrap()
}
fn claimed(outcome: FeedRunOutcome) -> FeedRunClaim {
    match outcome {
        FeedRunOutcome::Claimed(FeedRunClaimDecision::Claimed(v)) => *v,
        _ => panic!("expected original committed claim"),
    }
}
async fn counts(c: &mut SqliteConnection) -> (i64, i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM recurring_feed_runs),(SELECT count(*) FROM recurring_feed_attempts),(SELECT count(*) FROM acquisition_jobs)").fetch_one(c).await.unwrap()
}
#[test]
fn feed_run_plan_and_claim_share_callers_transaction_and_rollback_every_companion_together() {
    let (root, s, input) = crate::persistence::acquisitions::feed_run_26_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = open(guard.root()).await;
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut runtime = SourceRuntime::new(guard.root());
        let run = planning::plan(&mut tx, &mut runtime, scope(&s), input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let claim = claimed(
            apply_at(
                &mut tx,
                &mut runtime,
                FeedRunOperation::Claim {
                    scope: scope(&s),
                    id: run.id,
                    limits: limits(),
                },
                100,
            )
            .await
            .unwrap(),
        );
        assert_eq!(claim.record.state, JobState::Running);
        assert_eq!(claim.record.attempts, 1);
        assert_eq!(counts(&mut tx).await, (1, 1, 0));
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut *tx)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        tx.rollback().await.unwrap();
        assert_eq!(counts(&mut c).await, (0, 0, 0));
        drop(runtime);
        c.close().await.unwrap();
    });
    drop(guard);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let run = owner
            .client()
            .plan_next_recurring_feed_run(s.principal, s.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(!run.replayed);
        assert_eq!(run.record.attempts, 0);
        assert_eq!(run.record.trigger.occurrence.tick, 0);
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn clock_rollback_expiry_and_recovery_preserve_generation_deadline_and_capacity() {
    let (root, s, input) = crate::persistence::acquisitions::feed_run_26_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = open(guard.root()).await;
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut runtime = SourceRuntime::new(guard.root());
        let run = planning::plan(&mut tx, &mut runtime, scope(&s), input)
            .await
            .unwrap()
            .unwrap()
            .record;
        assert!(matches!(
            apply_at(
                &mut tx,
                &mut runtime,
                FeedRunOperation::Claim {
                    scope: scope(&s),
                    id: run.id,
                    limits: limits()
                },
                99
            )
            .await
            .unwrap(),
            FeedRunOutcome::Claimed(FeedRunClaimDecision::Deferred(FeedRunDeferReason::NotDue))
        ));
        let claim = claimed(
            apply_at(
                &mut tx,
                &mut runtime,
                FeedRunOperation::Claim {
                    scope: scope(&s),
                    id: run.id,
                    limits: limits(),
                },
                100,
            )
            .await
            .unwrap(),
        );
        let renew = |seconds| FeedRunOperation::Renew {
            scope: scope(&s),
            lease: claim.lease,
            seconds: NonZeroU16::new(seconds).unwrap(),
        };
        assert!(
            matches!(apply_at(&mut tx,&mut runtime,renew(5),101).await.unwrap(),FeedRunOutcome::Lease(Some(v)) if v.lease_until==130)
        );
        for now in [-1, 100, 130, 131, i64::MAX] {
            assert!(matches!(
                apply_at(&mut tx, &mut runtime, renew(5), now).await,
                Err(AcquisitionError::Clock | AcquisitionError::StaleAttempt)
            ));
        }
        let before = status(&mut tx, &mut runtime, scope(&s), run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(before.0.lease, claim.lease);
        assert_eq!(before.0.lease_until, 130);
        assert_eq!(before.1, 101);
        assert!(
            matches!(apply_at(&mut tx,&mut runtime,FeedRunOperation::Recover{scope:scope(&s),limit:std::num::NonZeroU8::MIN},130).await.unwrap(),FeedRunOutcome::Recovered(v) if v.len()==1 && v[0].state==JobState::Reconciling{cancel_requested:false} && v[0].attempts==1)
        );
        assert_eq!(counts(&mut tx).await, (1, 1, 0));
        assert_eq!(
            status(&mut tx, &mut runtime, scope(&s), run.id)
                .await
                .unwrap()
                .unwrap()
                .0
                .lease,
            claim.lease
        );
        tx.commit().await.unwrap();
        drop(runtime);
        c.close().await.unwrap();
    });
}
#[test]
fn failed_or_ignored_native_plan_companion_and_claim_writes_never_commit_partial_occurrence_or_attempt()
 {
    for (table, timing) in [
        ("recurring_feed_occurrence_links", "INSERT"),
        ("recurring_feed_runs", "INSERT"),
        ("recurring_feed_attempts", "INSERT"),
        ("recurring_feed_runs", "UPDATE"),
    ] {
        for action in ["IGNORE", "ABORT,'owned fixture write rejection'"] {
            let (root, s, input) = crate::persistence::acquisitions::feed_run_26_fixture();
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = open(guard.root()).await;
                let mut runtime = SourceRuntime::new(guard.root());
                let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
                let claim_stage = table == "recurring_feed_attempts" || timing == "UPDATE";
                let run = if claim_stage {
                    Some(
                        planning::plan(&mut tx, &mut runtime, scope(&s), input)
                            .await
                            .unwrap()
                            .unwrap()
                            .record,
                    )
                } else {
                    None
                };
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("CREATE TEMP TRIGGER owned_feed_write BEFORE {timing} ON {table} BEGIN SELECT RAISE({action}); END;")).build().execute(&mut *tx).await.unwrap();
                if let Some(run) = run {
                    assert!(
                        apply_at(
                            &mut tx,
                            &mut runtime,
                            FeedRunOperation::Claim {
                                scope: scope(&s),
                                id: run.id,
                                limits: limits()
                            },
                            100
                        )
                        .await
                        .is_err()
                    );
                } else {
                    assert!(
                        planning::plan(&mut tx, &mut runtime, scope(&s), input)
                            .await
                            .is_err()
                    );
                }
                tx.rollback().await.unwrap();
                assert_eq!(counts(&mut c).await, (0, 0, 0));
                let occurrences: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM interval_occurrences")
                        .fetch_one(&mut c)
                        .await
                        .unwrap();
                assert_eq!(occurrences, 0);
                drop(runtime);
                c.close().await.unwrap();
            });
        }
    }
}
