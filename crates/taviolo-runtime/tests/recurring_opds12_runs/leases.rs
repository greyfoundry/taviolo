use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, IntervalSchedulePosition, Opds12RunClaimDecision, Opds12RunClaimLimits,
        Opds12RunDeferReason,
    },
    store::RequestError,
};

fn limits() -> Opds12RunClaimLimits {
    Opds12RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: super::configuration("bounds").limits,
    }
}

#[test]
fn opds12_disabling_intent_blocks_new_claims_and_renewal_while_cancellation_keeps_active_capacity()
{
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                false,
                run.id,
                limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        assert_eq!(
            c.inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            0
        );
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("original due claim missing")
        };
        c.revise_recurring_interest(
            f.scope.principal,
            f.scope.library,
            true,
            &RecurringInterestKey::parse("interest").unwrap(),
            1,
            &RecurringInterestInput {
                source: f.config.source,
                profile: f.interest.profile.clone(),
                enabled: false,
                discovery: DiscoveryPatch::default(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            c.renew_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                claim.lease,
                NonZeroU16::MIN
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        let cancelled = c
            .cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap();
        assert_eq!(cancelled.state, JobState::Cancelling);
        assert_eq!(cancelled.attempts, 1);
        assert!(
            c.inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .is_some()
        );
        c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.recover_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                NonZeroU8::MIN
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds12_undispatched_reconciliation_retires_once_and_original_retry_does_not_retire_a_later_generation()
 {
    use taviolo_runtime::persistence::acquisitions::Opds12RunFailureDisposition;
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds12RunClaimDecision::Claimed(first) = c
            .claim_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("missing original owned OPDS claim")
        };
        let original = c
            .reconcile_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                first.lease,
                Opds12RunFailureDisposition::RetryAt { not_before: 0 },
            )
            .await
            .unwrap();
        assert_eq!(original.state, JobState::Ready { not_before: 0 });
        assert_eq!(original.attempts, 1);
        assert_eq!(original.max_attempts.get(), 2);
        assert!(
            c.inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        let Opds12RunClaimDecision::Claimed(second) = c
            .claim_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("missing next owned OPDS claim")
        };
        assert_eq!(second.lease.attempt().generation.get(), 2);
        assert_eq!(
            c.reconcile_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                first.lease,
                Opds12RunFailureDisposition::RetryAt { not_before: 0 }
            )
            .await
            .unwrap(),
            original
        );
        assert_eq!(
            c.inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap()
                .lease,
            second.lease
        );
        assert_eq!(
            c.reconcile_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                first.lease,
                Opds12RunFailureDisposition::Fail
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12RunConflict)
        );
        let terminal = c
            .reconcile_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.lease,
                Opds12RunFailureDisposition::RetryAt { not_before: 0 },
            )
            .await
            .unwrap();
        assert_eq!(terminal.attempts, 2);
        assert_eq!(terminal.state, JobState::Failed);
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::Terminal)
        ));
        let cycle = c
            .inspect_discovery_cycle(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cycle.admitted, 0);
        assert_eq!(cycle.item_limit.get(), 4);
        assert!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::MIN
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds12_a_prior_owner_is_reconciled_in_bounded_batches_without_key_access_budget_refund_or_redispatch()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let next_input = RecurringOpds12RunInput {
        previous: Some(IntervalSchedulePosition {
            reference: f.schedule.reference,
            tick: 0,
        }),
        ..f.input(160)
    };
    let (first, second, first_lease) = block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let second = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, next_input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let capacity = Opds12RunClaimLimits {
            max_active: NonZeroU16::new(2).unwrap(),
            ..limits()
        };
        let Opds12RunClaimDecision::Claimed(first_claim) = c
            .claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                first.id,
                capacity,
            )
            .await
            .unwrap()
        else {
            panic!("first claim missing")
        };
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                capacity
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Claimed(_)
        ));
        c.cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, second.id)
            .await
            .unwrap();
        f.owner.shutdown().await.unwrap();
        (first.id, second.id, first_claim.lease)
    });
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("saved-owned.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.renew_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                first_lease,
                NonZeroU16::MIN
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::StaleAttempt)
        );
        for (id, cancel_requested) in [(first, false), (second, true)] {
            let batch = c
                .recover_recurring_opds12_runs(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    NonZeroU8::MIN,
                )
                .await
                .unwrap();
            assert_eq!(batch.len(), 1);
            assert_eq!(batch[0].id, id);
            assert_eq!(batch[0].attempts, 1);
            assert_eq!(batch[0].state, JobState::Reconciling { cancel_requested });
            let status = c
                .inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(status.record, batch[0]);
            assert_eq!(status.lease.attempt().generation.get(), 1);
            assert!(matches!(
                c.claim_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    id,
                    limits()
                )
                .await
                .unwrap(),
                Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::AlreadyHeld)
            ));
        }
        assert!(
            c.recover_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                NonZeroU8::MIN
            )
            .await
            .unwrap()
            .is_empty()
        );
        let replay = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, first);
        assert_eq!(
            replay.record.state,
            JobState::Reconciling {
                cancel_requested: false
            }
        );
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}
