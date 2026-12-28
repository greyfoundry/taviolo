use super::*;

#[test]
fn a_ready_claimed_or_stopped_failed_run_cannot_substitute_for_a_complete_source_observation() {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::acquisitions::{
        DiscoveryCycleId, DiscoveryPageRef, RecurringObservationRef, SourceRepresentationRef,
    };
    let network =
        HttpFixture::new(|_| panic!("unobserved native admission must not dispatch HTTP"));
    let origin = format!("http://owned-not-observed.test:{}", network.address.port());
    let f = Setup::new(format!("{origin}/feed"));
    fn input(cycle: DiscoveryCycleId) -> RecurringSourceHttpItem {
        RecurringSourceHttpItem {
            cycle,
            representation: SourceRepresentationRef {
                observation: RecurringObservationRef {
                    page: DiscoveryPageRef {
                        cycle,
                        sequence: NonZeroU64::MIN,
                    },
                    ordinal: NonZeroU16::MIN,
                },
                ordinal: NonZeroU8::MIN,
            },
            request_key: AcquisitionKey::parse("owned-before-observation").unwrap(),
            max_bytes: 1024,
            max_attempts: 2,
        }
    }
    let (run, lease) = block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, f.plan)
            .await
            .unwrap()
            .unwrap()
            .record;
        assert_eq!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                input(run.trigger.cycle.id),
                admission_limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::FeedRunObservationRequired)
        );
        let FeedRunClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("missing ordinary original claim")
        };
        assert_eq!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                input(run.trigger.cycle.id),
                admission_limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::FeedRunObservationRequired)
        );
        (run, claim.lease)
    });
    let stopped = taviolo_runtime::sources::http::reconcile_feed_run(
        &f.owner,
        f.scope.principal,
        f.scope.library,
        true,
        lease,
        FeedRunFailureDisposition::Fail,
    )
    .unwrap();
    assert_eq!(stopped.state, JobState::Failed);
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                input(run.trigger.cycle.id),
                admission_limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::FeedRunObservationRequired)
        );
        assert!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            1
        );
    });
    assert!(network.requests().is_empty());
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn completed_source_context_cannot_admit_against_another_anchored_cycle() {
    use taviolo_runtime::persistence::acquisitions::IntervalSchedulePosition;
    let feed = body("http://owned-managed-media.test");
    let network = HttpFixture::new(move |_| Reply::Raw(response(200, "", &feed)));
    let origin = format!("http://owned-cycle-context.test:{}", network.address.port());
    let f = Setup::new(format!("{origin}/feed"));
    let observed = f.observe(&network, &origin);
    block_on(async {
        let c = f.owner.client();
        let next = c
            .plan_next_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringFeedRunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.plan.schedule,
                        tick: 0,
                    }),
                    observed_at: 160,
                    ..f.plan
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let mut input = item(&observed, 0);
        input.cycle = next.trigger.cycle.id;
        assert_eq!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.id,
                input,
                admission_limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleConflict)
        );
        let pending = c
            .inspect_recurring_pending(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.policy.interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 6);
        assert!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, next.id)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            0
        );
    });
    assert_eq!(network.requests().len(), 1);
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn current_disable_and_hard_ceiling_stop_new_admissions_without_recharging_the_original_item() {
    let feed = body("http://owned-managed-media.test");
    let network = HttpFixture::new(move |_| Reply::Raw(response(200, "", &feed)));
    let origin = format!(
        "http://owned-managed-enable.test:{}",
        network.address.port()
    );
    let f = Setup::new(format!("{origin}/feed"));
    let observed = f.observe(&network, &origin);
    block_on(async {
        let c = f.owner.client();
        let tight = RecurringAdmissionLimits {
            parallelism_ceiling: NonZeroU16::MIN,
            ..admission_limits()
        };
        assert_eq!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.id,
                item(&observed, 0),
                tight
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidRecurringPolicy)
        );
        assert!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        let first = c
            .admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.id,
                item(&observed, 0),
                admission_limits(),
            )
            .await
            .unwrap();
        let disabled = RecurringInterestInput {
            source: observed.run.configuration.reference.source,
            profile: observed.run.policy.interest.profile.clone(),
            enabled: false,
            discovery: DiscoveryPatch::default(),
        };
        c.revise_recurring_interest(
            f.scope.principal,
            f.scope.library,
            true,
            &RecurringInterestKey::parse("managed-feed-interest").unwrap(),
            1,
            &disabled,
        )
        .await
        .unwrap();
        let original = c
            .admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.id,
                item(&observed, 0),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(original.admission.replayed);
        assert_eq!(original.admission.charge, first.admission.charge);
        assert_eq!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.id,
                item(&observed, 1),
                admission_limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        let pending = c
            .inspect_recurring_pending(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.policy.interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 5);
        assert_eq!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            1
        );
        c.revise_recurring_interest(
            f.scope.principal,
            f.scope.library,
            true,
            &RecurringInterestKey::parse("managed-feed-interest").unwrap(),
            2,
            &RecurringInterestInput {
                enabled: true,
                ..disabled
            },
        )
        .await
        .unwrap();
        let second = c
            .admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.id,
                item(&observed, 1),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(!second.admission.replayed);
        assert_eq!(second.admission.charge.ordinal.get(), 2);
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, observed.run.id)
                .await
                .unwrap()
                .unwrap()
                .trigger
                .cycle
                .admitted,
            2
        );
    });
    assert_eq!(network.requests().len(), 1);
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
