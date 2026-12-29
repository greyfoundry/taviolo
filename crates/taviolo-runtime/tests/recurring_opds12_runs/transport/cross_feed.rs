//! Real XML feedback shares restrictions with an independently typed existing consumer.
use super::*;
use taviolo_runtime::{
    adapters::sources::feeds::FeedLimits,
    persistence::acquisitions::*,
    sources::http::{FeedRunExecutionInput, FeedRunFailureDisposition, reconcile_feed_run},
};
fn other(
    f: &Fixture,
    origin: &str,
    same_source: bool,
) -> (RecurringFeedRunRecord, FeedRunClaimLimits) {
    block_on(async {
        let c = f.owner.client();
        let source = if same_source {
            f.config.source
        } else {
            c.register_discovery_source(
                f.scope.principal,
                f.scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-cross-account").unwrap(),
                &DiscoverySourceIdentifier::parse("other-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id
        };
        let configuration = c
            .revise_feed_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                source,
                0,
                FeedSourceConfigurationInput {
                    document: SourceUri::from_owned(format!("{origin}/other")).unwrap(),
                    limits: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let interest = c
            .revise_recurring_interest(
                f.scope.principal,
                f.scope.library,
                true,
                &RecurringInterestKey::parse("mixed-feed-interest").unwrap(),
                0,
                &RecurringInterestInput {
                    source,
                    profile: f.interest.profile.clone(),
                    enabled: true,
                    discovery: DiscoveryPatch::default(),
                },
            )
            .await
            .unwrap()
            .snapshot;
        let schedule = c
            .revise_interval_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                &IntervalScheduleKey::parse("mixed-feed-schedule").unwrap(),
                0,
                IntervalPolicy::new(100, n(60), IntervalCatchUp::All, n(4)).unwrap(),
            )
            .await
            .unwrap()
            .schedule;
        c.bind_recurring_feed_schedule(
            f.scope.principal,
            f.scope.library,
            true,
            interest.interest.id,
            schedule.reference.schedule,
        )
        .await
        .unwrap();
        let feed = c
            .plan_next_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringFeedRunInput {
                    schedule: schedule.reference,
                    previous: None,
                    observed_at: 100,
                    interest_revision: 1,
                    configuration,
                    alias: None,
                    context: f.context,
                    adapter: FeedRunAdapter::RssAtomV1,
                    max_attempts: n(2),
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;

        (
            feed,
            FeedRunClaimLimits {
                max_active: NonZeroU16::new(2).unwrap(),
                lease_seconds: NonZeroU16::new(600).unwrap(),
                feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
            },
        )
    })
}
#[test]
fn real_xml_feedback_gates_feed_source_and_host_until_both_original_clears() {
    for same_source in [true, false] {
        let network = HttpFixture::new(|_| Reply::Raw(response(429, "Retry-After: 120\r\n", b"")));
        let origin = format!("http://owned-cross-feed.test:{}", network.address.port());
        let (f, _run, input) = prepare(&format!("{origin}/xml"), Opds12RunFailureDisposition::Fail);
        let (partner, ceiling) = other(&f, &origin, same_source);
        let http = source(&origin, network.address);
        assert_eq!(
            http.observe_opds12_run(&f.owner, input)
                .unwrap_err()
                .record
                .unwrap()
                .state,
            JobState::Failed
        );
        let lease = block_on(async {
            let c = f.owner.client();
            let first = c
                .claim_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    partner.id,
                    ceiling,
                )
                .await
                .unwrap();
            assert!(matches!(
                (same_source, first),
                (
                    true,
                    FeedRunClaimDecision::Deferred(FeedRunDeferReason::SourceCooldown { .. })
                ) | (
                    false,
                    FeedRunClaimDecision::Deferred(FeedRunDeferReason::HostCooldown { .. })
                )
            ));
            let pause = c
                .inspect_recurring_opds12_cooldown(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.config.source,
                )
                .await
                .unwrap()
                .unwrap();
            c.clear_recurring_opds12_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                pause.source,
                pause.revision,
            )
            .await
            .unwrap();
            assert!(matches!(
                c.claim_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    partner.id,
                    ceiling
                )
                .await
                .unwrap(),
                FeedRunClaimDecision::Deferred(FeedRunDeferReason::HostCooldown { .. })
            ));
            let host = pause.responding_host.unwrap();
            let metadata = c
                .inspect_opds12_host_cooldown(f.scope.principal, f.scope.library, true, host)
                .await
                .unwrap()
                .unwrap();
            c.clear_opds12_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                host,
                metadata.revision,
            )
            .await
            .unwrap();
            let FeedRunClaimDecision::Claimed(claim) = c
                .claim_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    partner.id,
                    ceiling,
                )
                .await
                .unwrap()
            else {
                panic!("cleared original source and host must release the existing consumer")
            };
            assert_eq!(claim.record.attempts, 1);
            c.cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, partner.id)
                .await
                .unwrap();
            claim.lease
        });
        reconcile_feed_run(
            &f.owner,
            f.scope.principal,
            f.scope.library,
            true,
            lease,
            FeedRunFailureDisposition::Fail,
        )
        .unwrap();
        assert_eq!(network.requests().len(), 1);
        http.shutdown().unwrap();
        network.close();
        block_on(f.owner.shutdown()).unwrap();
    }
}
#[test]
fn real_feed_feedback_blocks_already_claimed_xml_before_any_xml_request() {
    for same_source in [true, false] {
        let network = HttpFixture::new(|request| {
            assert!(request.starts_with(b"GET /other "));
            Reply::Raw(response(503, "Retry-After: 120\r\n", b""))
        });
        let origin = format!(
            "http://owned-cross-feed-reverse.test:{}",
            network.address.port()
        );
        let (f, run, input) = prepare(&format!("{origin}/xml"), Opds12RunFailureDisposition::Fail);
        let (partner, ceiling) = other(&f, &origin, same_source);
        let claim = block_on(async {
            let c = f.owner.client();
            let FeedRunClaimDecision::Claimed(claim) = c
                .claim_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    partner.id,
                    ceiling,
                )
                .await
                .unwrap()
            else {
                panic!("both independent claims fit before feedback")
            };
            claim
        });
        let http = source(&origin, network.address);
        let failure = http
            .observe_feed(
                &f.owner,
                FeedRunExecutionInput {
                    principal: f.scope.principal,
                    library: f.scope.library,
                    lease: claim.lease,
                    limits: ceiling,
                    on_failure: FeedRunFailureDisposition::Fail,
                },
                |_| DiscoveryEligibility::Undetermined,
            )
            .unwrap_err();
        assert_eq!(failure.record.unwrap().state, JobState::Failed);
        let blocked = http.observe_opds12_run(&f.owner, input).unwrap_err();
        assert_eq!(network.requests().len(), 1);
        block_on(async {
            let c = f.owner.client();
            assert!(
                c.inspect_recurring_opds12_run_observation(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .is_none()
            );
            if same_source {
                // A source pause rejected Begin before a dispatch existed.
                assert!(blocked.record.is_none());
                assert!(
                    c.inspect_recurring_opds12_run_lease(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        run.id
                    )
                    .await
                    .unwrap()
                    .is_some()
                );
                c.cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
                    .await
                    .unwrap();
                let retired = c
                    .reconcile_recurring_opds12_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        input.lease,
                        Opds12RunFailureDisposition::Fail,
                    )
                    .await
                    .unwrap();
                assert_eq!(retired.state, JobState::Cancelled);
                assert_eq!(retired.attempts, 1);
            } else {
                // The actual host check stopped the dispatched reader and retired failure.
                let stopped = blocked.record.unwrap();
                assert_eq!(stopped.state, JobState::Failed);
                assert_eq!(stopped.attempts, 1);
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
                let retained = c
                    .inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(retained.state, JobState::Failed);
                assert_eq!(retained.attempts, 1);
                assert_eq!(
                    c.reconcile_recurring_opds12_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        input.lease,
                        Opds12RunFailureDisposition::Fail
                    )
                    .await
                    .unwrap_err(),
                    taviolo_runtime::persistence::store::RequestError::Operation(
                        AcquisitionError::StaleAttempt
                    )
                );
            }
        });
        http.shutdown().unwrap();
        network.close();
        block_on(f.owner.shutdown()).unwrap();
    }
}
