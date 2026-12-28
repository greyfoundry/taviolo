use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, FeedRunClaimDecision, FeedRunClaimLimits, FeedRunDeferReason,
        IntervalSchedulePosition,
    },
    store::RequestError,
};

fn limits() -> FeedRunClaimLimits {
    FeedRunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
    }
}

#[test]
fn disabling_intent_blocks_new_claims_and_renewal_while_cancellation_keeps_active_capacity() {
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, false, run.id, limits())
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            0
        );
        let FeedRunClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id, limits())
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
            c.renew_recurring_feed_run(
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
            .cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap();
        assert_eq!(cancelled.state, JobState::Cancelling);
        assert_eq!(cancelled.attempts, 1);
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .is_some()
        );
        c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.recover_recurring_feed_runs(f.scope.principal, f.scope.library, true, NonZeroU8::MIN)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id, limits())
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn a_prior_owner_is_reconciled_in_bounded_batches_without_key_access_budget_refund_or_redispatch() {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let next_input = RecurringFeedRunInput {
        previous: Some(IntervalSchedulePosition {
            reference: f.schedule.reference,
            tick: 0,
        }),
        ..f.input(160)
    };
    let (first, second, first_lease) = block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let second = c
            .plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, next_input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let capacity = FeedRunClaimLimits {
            max_active: NonZeroU16::new(2).unwrap(),
            ..limits()
        };
        let FeedRunClaimDecision::Claimed(first_claim) = c
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, first.id, capacity)
            .await
            .unwrap()
        else {
            panic!("first claim missing")
        };
        assert!(matches!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                capacity
            )
            .await
            .unwrap(),
            FeedRunClaimDecision::Claimed(_)
        ));
        c.cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, second.id)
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
            c.renew_recurring_feed_run(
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
                .recover_recurring_feed_runs(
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
                .inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(status.record, batch[0]);
            assert_eq!(status.lease.attempt().generation.get(), 1);
            assert!(matches!(
                c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, id, limits())
                    .await
                    .unwrap(),
                FeedRunClaimDecision::Deferred(FeedRunDeferReason::AlreadyHeld)
            ));
        }
        assert!(
            c.recover_recurring_feed_runs(f.scope.principal, f.scope.library, true, NonZeroU8::MIN)
                .await
                .unwrap()
                .is_empty()
        );
        let replay = c
            .plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, input)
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

#[test]
fn fresh_feed_ceilings_cover_all_five_bounds_and_original_configuration_is_used_after_an_edit() {
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        c.revise_feed_source_configuration(
            f.scope.principal,
            f.scope.library,
            true,
            f.config.source,
            1,
            configuration("future-only"),
        )
        .await
        .unwrap();
        for (bytes, entries, depth, text, representations) in [
            (65535, 64, 16, 4096, 4),
            (65536, 63, 16, 4096, 4),
            (65536, 64, 15, 4096, 4),
            (65536, 64, 16, 4095, 4),
            (65536, 64, 16, 4096, 3),
        ] {
            let limits = FeedRunClaimLimits {
                feed: FeedLimits::new(bytes, entries, depth, text, representations).unwrap(),
                ..limits()
            };
            assert!(matches!(
                c.claim_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id,
                    limits
                )
                .await,
                Err(RequestError::Operation(AcquisitionError::InvalidLimits))
            ));
            assert_eq!(
                c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .attempts,
                0
            );
            assert!(
                c.inspect_recurring_feed_run_lease(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .is_none()
            );
        }
        let FeedRunClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("original configured run missing")
        };
        assert_eq!(claim.configuration.configuration.reference, f.config);
        assert!(!claim.configuration.configuration.current);
        assert_eq!(
            claim.configuration.document.expose_secret(),
            "https://owned.example.test/owned-feed"
        );
        assert_eq!(claim.record.attempts, 1);
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn missing_original_key_refuses_claim_without_consuming_an_attempt_and_ready_cancel_needs_no_key() {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let run = block_on(async {
        let record = f
            .owner
            .client()
            .plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        f.owner.shutdown().await.unwrap();
        record
    });
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("saved-owned.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id, limits())
                .await,
            Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
        ));
        let before = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(before, run);
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        let cancelled = c
            .cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap();
        assert_eq!(cancelled.state, JobState::Cancelled);
        assert_eq!(cancelled.attempts, 0);
        assert_eq!(
            c.cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap(),
            cancelled
        );
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id, limits())
                .await
                .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::Terminal)
        ));
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn fenced_claim_renew_cancel_and_uncertainty_retain_original_attempt_and_capacity_without_an_effect_or_transfer_job()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        let second = c
            .plan_next_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringFeedRunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: 0,
                    }),
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let claim = match c
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, first.id, limits())
            .await
            .unwrap()
        {
            FeedRunClaimDecision::Claimed(v) => *v,
            _ => panic!("due owned feed run was not claimed"),
        };
        assert_eq!(claim.record.id, first.id);
        assert_eq!(claim.record.attempts, 1);
        assert_eq!(claim.record.state, JobState::Running);
        assert_eq!(claim.lease.attempt().run, first.id);
        assert_eq!(claim.lease.attempt().generation.get(), 1);
        assert_eq!(
            claim.configuration.document.expose_secret(),
            "https://owned.example.test/owned-feed"
        );
        assert!(!format!("{claim:?}").contains("https://owned.example.test"));
        assert!(matches!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                first.id,
                limits()
            )
            .await
            .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::AlreadyHeld)
        ));
        assert!(matches!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                limits()
            )
            .await
            .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::Capacity)
        ));
        let renewed = c
            .renew_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                claim.lease,
                NonZeroU16::MIN,
            )
            .await
            .unwrap();
        assert!(renewed.lease_until >= claim.lease_until);
        assert_eq!(renewed.lease, claim.lease);
        let cancelled = c
            .cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, first.id)
            .await
            .unwrap();
        assert_eq!(cancelled.state, JobState::Cancelling);
        assert_eq!(cancelled.attempts, 1);
        assert!(matches!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                limits()
            )
            .await
            .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::Capacity)
        ));
        assert_eq!(
            c.renew_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                claim.lease,
                NonZeroU16::MIN
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::StaleAttempt)
        );
        let uncertain = c
            .mark_recurring_feed_run_uncertain(
                f.scope.principal,
                f.scope.library,
                true,
                claim.lease,
            )
            .await
            .unwrap();
        assert_eq!(
            uncertain.state,
            JobState::Reconciling {
                cancel_requested: true
            }
        );
        let status = c
            .inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, first.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status.lease, claim.lease);
        assert_eq!(status.record.attempts, 1);
        assert_eq!(status.record.max_attempts.get(), 2);
        assert_eq!(status.record.state, uncertain.state);
        assert!(matches!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                limits()
            )
            .await
            .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::Capacity)
        ));
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, second.id)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            0
        );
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
