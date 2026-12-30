//! Actual original reviewed XML and native pending effects share the held transaction.
use super::tests::{begin, block_on, open, scope};
use super::*;
use crate::persistence::StateAuthority;
use sqlx::Connection;

fn item(cycle: DiscoveryCycleId, reference: Opds12RepresentationRef) -> RecurringOpds12HttpItem {
    RecurringOpds12HttpItem {
        cycle,
        representation: reference,
        request_key: AcquisitionKey::parse("held-native-pending-xml").unwrap(),
        max_bytes: 4096,
        max_attempts: 2,
    }
}
fn limits(input: RecurringOpds12RunInput) -> RecurringAdmissionLimits {
    RecurringAdmissionLimits {
        max_pending: NonZeroU32::new(16).unwrap(),
        discovery_bounds: input.context.discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}
async fn counts(c: &mut SqliteConnection) -> [i64; 10] {
    let row:(i64,i64,i64,i64,i64,i64,i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM recurring_opds12_pending_modes),(SELECT count(*) FROM recurring_opds12_pending_charges),(SELECT count(*) FROM recurring_item_charges),(SELECT count(*) FROM discovery_cycle_items),(SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM acquisition_inputs),(SELECT pending_jobs FROM acquisition_state WHERE id=1),(SELECT coalesce(sum(admitted),0) FROM discovery_cycles),(SELECT count(*) FROM recurring_opds12_identity_reviews),(SELECT count(*) FROM recurring_opds12_observations)").fetch_one(c).await.unwrap();
    [
        row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9,
    ]
}

#[test]
fn opds12_pending_original_review_destination_job_charge_and_counter_roll_back_together_on_the_held_connection()
 {
    let (root, s, input, reference) =
        crate::persistence::acquisitions::opds12_pending_item_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = open(guard.root()).await;
        let mut runtime = SourceRuntime::new(guard.root());
        let before = counts(&mut c).await;
        assert_eq!(before, [0, 0, 0, 0, 0, 0, 0, 0, 1, 1]);
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let claim = begin(&mut tx, &mut runtime, scope(&s), input).await;
        let PendingOpds12Reply::Admitted(saved) = apply(
            &mut tx,
            &mut runtime,
            scope(&s),
            PendingOpds12Command::Admit {
                lease: claim.lease,
                input: Box::new(item(claim.record.trigger.cycle.id, reference)),
                limits: limits(input),
            },
        )
        .await
        .unwrap() else {
            panic!("native pending admission missing");
        };
        assert!(!saved.admission.replayed);
        assert_eq!(saved.admission.charge.observation, reference.observation);
        assert_ne!(
            saved.admission.charge.cycle,
            reference.observation.page.cycle
        );
        assert_eq!(counts(&mut tx).await, [1; 10]);
        assert!(StateAuthority::try_acquire(root.path()).is_err());
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut *tx)
                .await
                .unwrap()
                .is_empty()
        );
        tx.rollback().await.unwrap();
        assert_eq!(counts(&mut c).await, before);
        c.close().await.unwrap();
    });
}

#[test]
fn opds12_pending_ignored_and_aborted_admission_writes_leave_no_partial_mode_charge_or_job_before_exact_retry()
 {
    for table in [
        "recurring_opds12_pending_modes",
        "recurring_opds12_pending_charges",
        "recurring_item_charges",
        "discovery_cycle_items",
        "acquisition_inputs",
    ] {
        for action in ["IGNORE", "ABORT,'owned pending admission rejection'"] {
            let (root, s, input, reference) =
                crate::persistence::acquisitions::opds12_pending_item_fixture();
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = open(guard.root()).await;
                let mut runtime = SourceRuntime::new(guard.root());
                let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
                let claim = begin(&mut tx, &mut runtime, scope(&s), input).await;
                tx.commit().await.unwrap();
                let before = counts(&mut c).await;
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("CREATE TEMP TRIGGER owned_pending_admission_reject BEFORE INSERT ON {table} BEGIN SELECT RAISE({action}); END;")).build().execute(&mut c).await.unwrap();
                let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
                assert!(
                    apply(
                        &mut tx,
                        &mut runtime,
                        scope(&s),
                        PendingOpds12Command::Admit {
                            lease: claim.lease,
                            input: Box::new(item(claim.record.trigger.cycle.id, reference)),
                            limits: limits(input)
                        }
                    )
                    .await
                    .is_err(),
                    "stage {table} action {action}"
                );
                tx.rollback().await.unwrap();
                assert_eq!(counts(&mut c).await, before);
                sqlx::query("DROP TRIGGER owned_pending_admission_reject")
                    .execute(&mut c)
                    .await
                    .unwrap();
                let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
                assert!(
                    matches!(apply(&mut tx, &mut runtime, scope(&s), PendingOpds12Command::Admit { lease: claim.lease,
                    input: Box::new(item(claim.record.trigger.cycle.id, reference)), limits: limits(input) }).await.unwrap(), PendingOpds12Reply::Admitted(v) if !v.admission.replayed)
                );
                assert_eq!(counts(&mut tx).await, [1; 10]);
                tx.rollback().await.unwrap();
                assert_eq!(counts(&mut c).await, before);
                c.close().await.unwrap();
            });
        }
    }
}

#[test]
fn opds12_pending_real_deferred_admission_commit_failure_preserves_original_review_and_running_lease()
 {
    let (root, s, input, reference) =
        crate::persistence::acquisitions::opds12_pending_item_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = open(guard.root()).await;
        let mut runtime = SourceRuntime::new(guard.root());
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let claim = begin(&mut tx, &mut runtime, scope(&s), input).await;
        tx.commit().await.unwrap();
        let before = counts(&mut c).await;
        sqlx::raw_sql("CREATE TABLE owned_pending_admission_failure(id INTEGER REFERENCES authority_principals(id) DEFERRABLE INITIALLY DEFERRED) STRICT;").execute(&mut c).await.unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        assert!(matches!(
            apply(
                &mut tx,
                &mut runtime,
                scope(&s),
                PendingOpds12Command::Admit {
                    lease: claim.lease,
                    input: Box::new(item(claim.record.trigger.cycle.id, reference)),
                    limits: limits(input)
                }
            )
            .await
            .unwrap(),
            PendingOpds12Reply::Admitted(_)
        ));
        assert_eq!(counts(&mut tx).await, [1; 10]);
        sqlx::query("INSERT INTO owned_pending_admission_failure VALUES(9223372036854775807)")
            .execute(&mut *tx)
            .await
            .unwrap();
        assert!(tx.commit().await.is_err());
        assert_eq!(counts(&mut c).await, before);
        let record = planning::read(&mut c, &mut runtime, scope(&s), claim.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.state, JobState::Running);
        assert!(!record.trigger.cycle.closed);
        c.close().await.unwrap();
    });
}
