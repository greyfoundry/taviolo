//! Owned temporary native transactions; no external source or production state.
use super::*;
use crate::persistence::{StateAuthority, local_authority::ProvisionedScope};
use sqlx::{ConnectOptions, Connection};
pub(super) fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
pub(super) async fn open(root: &std::path::Path) -> SqliteConnection {
    sqlx::sqlite::SqliteConnectOptions::new()
        .filename(root.join("state.sqlite3"))
        .foreign_keys(true)
        .pragma("trusted_schema", "OFF")
        .connect()
        .await
        .unwrap()
}
pub(super) fn scope(s: &ProvisionedScope) -> Scope {
    Scope::new(s.principal, s.library, true).unwrap()
}
pub(super) async fn begin(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    s: Scope,
    input: RecurringOpds12RunInput,
) -> PendingOpds12Claim {
    let run = planning::plan_mode(c, runtime, s, input, Opds12RunMode::PendingDrain)
        .await
        .unwrap()
        .unwrap()
        .record;
    let PendingOpds12ClaimDecision::Claimed(claim) = super::super::claim(
        c,
        runtime,
        s,
        run.id,
        PendingOpds12ClaimLimits {
            max_active: NonZeroU16::MIN,
            lease_seconds: NonZeroU16::new(600).unwrap(),
        },
    )
    .await
    .unwrap() else {
        panic!("native claim")
    };
    assert!(matches!(
        apply(
            c,
            runtime,
            s,
            PendingOpds12Command::Begin {
                lease: claim.lease,
                on_failure: Opds12RunFailureDisposition::Fail
            }
        )
        .await
        .unwrap(),
        PendingOpds12Reply::Begun
    ));
    *claim
}
async fn native_counts(c: &mut SqliteConnection) -> (i64, i64, i64, i64, i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds12_runs),(SELECT count(*) FROM recurring_opds12_attempts WHERE active_run_id IS NOT NULL),(SELECT count(*) FROM recurring_opds12_pending_results),(SELECT count(*) FROM recurring_opds12_observations),(SELECT count(*) FROM recurring_selections),(SELECT count(*) FROM acquisition_jobs)").fetch_one(c).await.unwrap()
}
#[test]
fn opds12_pending_window_result_cycle_and_stopped_attempt_share_the_held_transaction() {
    let (root, s, input) = crate::persistence::acquisitions::opds12_run_37_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = open(guard.root()).await;
        let mut runtime = SourceRuntime::new(guard.root());
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let claim = begin(&mut tx, &mut runtime, scope(&s), input).await;
        assert!(
            matches!(apply(&mut tx,&mut runtime,scope(&s),PendingOpds12Command::Finish {lease:claim.lease}).await.unwrap(),PendingOpds12Reply::Finished(Some(v)) if v.state==JobState::Completed)
        );
        assert_eq!(native_counts(&mut tx).await, (1, 0, 1, 0, 1, 0));
        assert!(
            super::super::read_result(&mut tx, &mut runtime, scope(&s), claim.record.id)
                .await
                .unwrap()
                .is_some()
        );
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut *tx)
                .await
                .unwrap()
                .is_empty()
        );
        tx.rollback().await.unwrap();
        assert_eq!(native_counts(&mut c).await, (0, 0, 0, 0, 0, 0));
        c.close().await.unwrap();
    });
}
#[test]
fn opds12_pending_ignored_or_failed_native_completion_writes_rollback_window_closure_and_positive_receipt()
 {
    for (table, timing, condition) in [
        ("discovery_cycles", "UPDATE", "NEW.closed=1"),
        ("recurring_opds12_pending_results", "INSERT", "1"),
        ("recurring_opds12_pending_links", "INSERT", "1"),
        (
            "recurring_opds12_attempts",
            "UPDATE",
            "NEW.stopped_at IS NOT NULL",
        ),
        ("recurring_opds12_runs", "UPDATE", "NEW.phase=4"),
    ] {
        for action in ["IGNORE", "ABORT,'owned pending fixture rejection'"] {
            let (root, s, input) = crate::persistence::acquisitions::opds12_run_37_fixture();
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = open(guard.root()).await;
                let mut runtime = SourceRuntime::new(guard.root());
                let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
                let claim = begin(&mut tx, &mut runtime, scope(&s), input).await;
                tx.commit().await.unwrap();
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("CREATE TEMP TRIGGER owned_pending_reject BEFORE {timing} ON {table} WHEN {condition} BEGIN SELECT RAISE({action}); END;")).build().execute(&mut c).await.unwrap();
                let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
                assert!(
                    apply(
                        &mut tx,
                        &mut runtime,
                        scope(&s),
                        PendingOpds12Command::Finish { lease: claim.lease }
                    )
                    .await
                    .is_err()
                );
                tx.rollback().await.unwrap();
                assert_eq!(native_counts(&mut c).await, (1, 1, 0, 0, 1, 0));
                let record = planning::read(&mut c, &mut runtime, scope(&s), claim.record.id)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(record.state, JobState::Running);
                assert!(!record.trigger.cycle.closed);
                assert_eq!(record.attempts, 1);
                c.close().await.unwrap();
            });
        }
    }
}
#[test]
fn opds12_pending_deferred_native_commit_failure_never_persists_a_drain_or_false_stopped_acknowledgement()
 {
    let (root, s, input) = crate::persistence::acquisitions::opds12_run_37_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = open(guard.root()).await;
        let mut runtime = SourceRuntime::new(guard.root());
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let claim = begin(&mut tx, &mut runtime, scope(&s), input).await;
        tx.commit().await.unwrap();
        sqlx::raw_sql("CREATE TABLE owned_pending_commit_failure(id INTEGER REFERENCES authority_principals(id) DEFERRABLE INITIALLY DEFERRED) STRICT;").execute(&mut c).await.unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        assert!(
            matches!(apply(&mut tx,&mut runtime,scope(&s),PendingOpds12Command::Finish {lease:claim.lease}).await.unwrap(),PendingOpds12Reply::Finished(Some(v)) if v.state==JobState::Completed)
        );
        sqlx::query("INSERT INTO owned_pending_commit_failure VALUES(9223372036854775807)")
            .execute(&mut *tx)
            .await
            .unwrap();
        assert!(tx.commit().await.is_err());
        assert_eq!(native_counts(&mut c).await, (1, 1, 0, 0, 1, 0));
        let record = planning::read(&mut c, &mut runtime, scope(&s), claim.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.state, JobState::Running);
        assert!(!record.trigger.cycle.closed);
        c.close().await.unwrap();
    });
}
