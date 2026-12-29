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
fn opds12_fresh_opds12_ceilings_cover_all_eight_xml_bounds_and_original_configuration_is_used_after_an_edit()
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
        c.revise_opds12_source_configuration(
            f.scope.principal,
            f.scope.library,
            true,
            f.config.source,
            1,
            configuration("future-only"),
        )
        .await
        .unwrap();
        for field in 0..8 {
            let mut bounds = super::configuration("bounds").limits.bounds();
            match field {
                0 => bounds.bytes -= 1,
                1 => bounds.entries -= 1,
                2 => bounds.depth -= 1,
                3 => bounds.text -= 1,
                4 => bounds.links -= 1,
                5 => bounds.events -= 1,
                6 => bounds.attributes -= 1,
                _ => bounds.namespaces -= 1,
            };
            let limits = Opds12RunClaimLimits {
                opds: Opds12Limits::new(bounds).unwrap(),
                ..limits()
            };
            assert!(matches!(
                c.claim_recurring_opds12_run(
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
                c.inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .attempts,
                0
            );
            assert!(
                c.inspect_recurring_opds12_run_lease(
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
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("original configured run missing")
        };
        assert_eq!(claim.configuration.configuration.reference, f.config);
        assert!(!claim.configuration.configuration.current);
        assert_eq!(
            claim.configuration.document.expose_secret(),
            "https://owned.example.test/owned-opds12"
        );
        assert_eq!(claim.record.attempts, 1);
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds12_missing_original_key_refuses_claim_without_consuming_an_attempt_and_ready_cancel_needs_no_key()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let run = block_on(async {
        let record = f
            .owner
            .client()
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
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
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
        ));
        let before = c
            .inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(before, run);
        assert!(
            c.inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        let cancelled = c
            .cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap();
        assert_eq!(cancelled.state, JobState::Cancelled);
        assert_eq!(cancelled.attempts, 0);
        assert_eq!(
            c.cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap(),
            cancelled
        );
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
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds12_fenced_claim_renew_cancel_and_uncertainty_retain_original_attempt_and_capacity_without_an_effect_or_transfer_job()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        let second = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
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
            .claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                first.id,
                limits(),
            )
            .await
            .unwrap()
        {
            Opds12RunClaimDecision::Claimed(v) => *v,
            _ => panic!("due owned feed run was not claimed"),
        };
        assert_eq!(claim.record.id, first.id);
        assert_eq!(claim.record.attempts, 1);
        assert_eq!(claim.record.state, JobState::Running);
        assert_eq!(claim.lease.attempt().run, first.id);
        assert_eq!(claim.lease.attempt().generation.get(), 1);
        assert_eq!(
            claim.configuration.document.expose_secret(),
            "https://owned.example.test/owned-opds12"
        );
        assert!(!format!("{claim:?}").contains("https://owned.example.test"));
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                first.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::AlreadyHeld)
        ));
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::Capacity)
        ));
        let renewed = c
            .renew_recurring_opds12_run(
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
            .cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, first.id)
            .await
            .unwrap();
        assert_eq!(cancelled.state, JobState::Cancelling);
        assert_eq!(cancelled.attempts, 1);
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::Capacity)
        ));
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
            RequestError::Operation(AcquisitionError::StaleAttempt)
        );
        let uncertain = c
            .mark_recurring_opds12_run_uncertain(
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
            .inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, first.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status.lease, claim.lease);
        assert_eq!(status.record.attempts, 1);
        assert_eq!(status.record.max_attempts.get(), 2);
        assert_eq!(status.record.state, uncertain.state);
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::Capacity)
        ));
        assert_eq!(
            c.inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, second.id)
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
