use super::*;
use crate::persistence::{StateAuthority, acquisitions::opds12_run_37_fixture};
use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU8, NonZeroU16};

#[test]
fn xml_exact_expiry_clock_rollback_and_uncertainty_keep_the_shared_reservation_until_retirement() {
    let (root, scope, input) = opds12_run_37_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut runtime = SourceRuntime::new(guard.root());
        let scope = Scope::new(scope.principal, scope.library, true).unwrap();
        let run = match super::super::super::apply(
            &mut tx,
            &mut runtime,
            Opds12RunOperation::Plan {
                scope,
                input: Box::new(input),
            },
        )
        .await
        .unwrap()
        {
            Opds12RunOutcome::Planned(Some(v)) => v.record,
            _ => panic!("missing XML plan"),
        };
        let limits = Opds12RunClaimLimits {
            max_active: NonZeroU16::MIN,
            lease_seconds: NonZeroU16::new(60).unwrap(),
            opds: run.configuration.limits,
        };
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let claim = match apply_at(
            &mut tx,
            &mut runtime,
            Opds12RunOperation::Claim {
                scope,
                id: run.id,
                limits,
            },
            now,
        )
        .await
        .unwrap()
        {
            Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Claimed(v)) => v,
            _ => panic!("missing XML claim"),
        };
        assert_eq!(claim.lease_until, now + 60);
        assert_eq!(claim.record.attempts, 1);
        assert!(matches!(
            apply_at(
                &mut tx,
                &mut runtime,
                Opds12RunOperation::Renew {
                    scope,
                    lease: claim.lease,
                    seconds: NonZeroU16::new(60).unwrap()
                },
                now - 1
            )
            .await,
            Err(AcquisitionError::StaleAttempt)
        ));
        assert!(matches!(
            apply_at(
                &mut tx,
                &mut runtime,
                Opds12RunOperation::Renew {
                    scope,
                    lease: claim.lease,
                    seconds: NonZeroU16::new(60).unwrap()
                },
                now + 60
            )
            .await,
            Err(AcquisitionError::StaleAttempt)
        ));
        let renewed = match apply_at(
            &mut tx,
            &mut runtime,
            Opds12RunOperation::Renew {
                scope,
                lease: claim.lease,
                seconds: NonZeroU16::MIN,
            },
            now + 1,
        )
        .await
        .unwrap()
        {
            Opds12RunOutcome::Lease(Some(v)) => v,
            _ => panic!("missing renewed XML metadata"),
        };
        assert_eq!(renewed.lease_until, now + 60);
        let recovered = match apply_at(
            &mut tx,
            &mut runtime,
            Opds12RunOperation::Recover {
                scope,
                limit: NonZeroU8::MIN,
            },
            now + 60,
        )
        .await
        .unwrap()
        {
            Opds12RunOutcome::Recovered(v) => v,
            _ => panic!("missing bounded recovery"),
        };
        assert_eq!(recovered.len(), 1);
        assert!(matches!(
            recovered[0].state,
            JobState::Reconciling {
                cancel_requested: false
            }
        ));
        assert_eq!(recovered[0].attempts, 1);
        let next = RecurringOpds12RunInput {
            previous: Some(IntervalSchedulePosition {
                reference: input.schedule,
                tick: 0,
            }),
            observed_at: run.trigger.occurrence.scheduled_for
                + i64::from(run.policy.explanation.policy.cadence.interval_seconds.get()),
            ..input
        };
        let second = match super::super::super::apply(
            &mut tx,
            &mut runtime,
            Opds12RunOperation::Plan {
                scope,
                input: Box::new(next),
            },
        )
        .await
        .unwrap()
        {
            Opds12RunOutcome::Planned(Some(v)) => v.record,
            _ => panic!("missing second anchored XML plan"),
        };
        assert!(matches!(
            apply_at(
                &mut tx,
                &mut runtime,
                Opds12RunOperation::Claim {
                    scope,
                    id: second.id,
                    limits
                },
                now + 61
            )
            .await
            .unwrap(),
            Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Deferred(
                Opds12RunDeferReason::Capacity
            ))
        ));
        assert_eq!(
            super::super::super::super::source_capacity::active(&mut tx)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM recurring_opds12_attempts WHERE active_run_id IS NOT NULL"
            )
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
            1
        );
        tx.rollback().await.unwrap();
        drop(runtime);
        c.close().await.unwrap();
    });
}
