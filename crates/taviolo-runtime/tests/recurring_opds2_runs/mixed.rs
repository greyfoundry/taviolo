use super::*;
use taviolo_runtime::persistence::acquisitions::{
    PendingFeedClaimDecision, PendingFeedClaimLimits,
};
use taviolo_runtime::{
    adapters::sources::feeds::FeedLimits,
    persistence::acquisitions::{
        FeedRunAdapter, FeedRunClaimDecision, FeedRunClaimLimits, FeedRunDeferReason,
        FeedSourceConfigurationInput, Opds2RunClaimDecision, Opds2RunClaimLimits,
        Opds2RunDeferReason, RecurringFeedRunInput,
    },
};
#[test]
fn opds2_and_feed_claims_share_one_native_active_ceiling_in_both_directions_without_http_effects() {
    for opds_first in [false, true] {
        let f = Fixture::new(IntervalCatchUp::All);
        block_on(async {
            let c = f.owner.client();
            let source = c
                .register_discovery_source(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    &DiscoverySourceNamespace::parse("owned-mixed-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("owned-distinct-feed").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            let configuration = c
                .revise_feed_source_configuration(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    source,
                    0,
                    FeedSourceConfigurationInput {
                        document: SourceUri::from_owned(
                            "https://owned.example.test/mixed-feed.xml".into(),
                        )
                        .unwrap(),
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
            let opds = c
                .plan_next_recurring_opds2_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.input(100),
                )
                .await
                .unwrap()
                .unwrap()
                .record;
            let feed_limits = FeedRunClaimLimits {
                max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap(),
                feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
            };
            let opds_limits = Opds2RunClaimLimits {
                max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap(),
                opds: OpdsLimits::new(65536, 64, 16, 4096, 4, 4096).unwrap(),
            };
            if opds_first {
                assert!(matches!(
                    c.claim_recurring_opds2_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        opds.id,
                        opds_limits
                    )
                    .await
                    .unwrap(),
                    Opds2RunClaimDecision::Claimed(_)
                ));
                assert!(
                    matches!(
                        c.claim_recurring_feed_run(
                            f.scope.principal,
                            f.scope.library,
                            true,
                            feed.id,
                            feed_limits
                        )
                        .await
                        .unwrap(),
                        FeedRunClaimDecision::Deferred(FeedRunDeferReason::Capacity)
                    ),
                    "an active OPDS lease must also reserve the shared source-run ceiling for feed claims"
                );
            } else {
                assert!(matches!(
                    c.claim_recurring_feed_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        feed.id,
                        feed_limits
                    )
                    .await
                    .unwrap(),
                    FeedRunClaimDecision::Claimed(_)
                ));
                assert!(matches!(
                    c.claim_recurring_opds2_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        opds.id,
                        opds_limits
                    )
                    .await
                    .unwrap(),
                    Opds2RunClaimDecision::Deferred(Opds2RunDeferReason::Capacity)
                ));
            }
            assert_eq!(
                c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, feed.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .attempts,
                u32::from(!opds_first)
            );
            assert_eq!(
                c.inspect_recurring_opds2_run(f.scope.principal, f.scope.library, true, opds.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .attempts,
                u32::from(opds_first)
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
}

#[test]
fn opds2_and_feed_bindings_reserve_the_interest_and_anchored_schedule_exclusively_in_both_directions()
 {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.bind_recurring_feed_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                f.interest.interest.id,
                f.schedule.reference.schedule
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::FeedRunConflict)
        );
        assert!(
            c.inspect_recurring_feed_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                f.interest.interest.id
            )
            .await
            .unwrap()
            .is_none()
        );
        let interest = c
            .revise_recurring_interest(
                f.scope.principal,
                f.scope.library,
                true,
                &RecurringInterestKey::parse("owned-exclusive-feed-interest").unwrap(),
                0,
                &RecurringInterestInput {
                    source: f.config.source,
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
                &IntervalScheduleKey::parse("owned-exclusive-feed-schedule").unwrap(),
                0,
                IntervalPolicy::new(100, n(60), IntervalCatchUp::All, n(4)).unwrap(),
            )
            .await
            .unwrap()
            .schedule;
        assert!(
            !c.bind_recurring_feed_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                interest.interest.id,
                schedule.reference.schedule
            )
            .await
            .unwrap()
            .replayed
        );
        assert_eq!(
            c.bind_recurring_opds2_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                interest.interest.id,
                schedule.reference.schedule
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2RunConflict)
        );
        assert!(
            c.inspect_recurring_opds2_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                interest.interest.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_interval_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                schedule.reference
            )
            .await
            .unwrap()
            .unwrap()
            .last
            .is_none()
        );
        assert!(
            c.inspect_interval_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                f.schedule.reference
            )
            .await
            .unwrap()
            .unwrap()
            .last
            .is_none()
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds2_and_feed_pending_claims_share_one_native_active_ceiling_in_both_directions_without_http_effects()
 {
    for opds_first in [false, true] {
        let f = Fixture::new(IntervalCatchUp::All);
        block_on(async {
            let c = f.owner.client();
            let source = c
                .register_discovery_source(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    &DiscoverySourceNamespace::parse("owned-mixed-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("owned-distinct-feed").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            let configuration = c
                .revise_feed_source_configuration(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    source,
                    0,
                    FeedSourceConfigurationInput {
                        document: SourceUri::from_owned(
                            "https://owned.example.test/mixed-feed.xml".into(),
                        )
                        .unwrap(),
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
                .plan_next_recurring_feed_pending_drain(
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
            let opds = c
                .plan_next_recurring_opds2_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.input(100),
                )
                .await
                .unwrap()
                .unwrap()
                .record;
            let feed_limits = PendingFeedClaimLimits {
                max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap(),
            };
            let opds_limits = Opds2RunClaimLimits {
                max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap(),
                opds: OpdsLimits::new(65536, 64, 16, 4096, 4, 4096).unwrap(),
            };
            if opds_first {
                assert!(matches!(
                    c.claim_recurring_opds2_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        opds.id,
                        opds_limits
                    )
                    .await
                    .unwrap(),
                    Opds2RunClaimDecision::Claimed(_)
                ));
                assert!(
                    matches!(
                        c.claim_recurring_feed_pending_drain(
                            f.scope.principal,
                            f.scope.library,
                            true,
                            feed.id,
                            feed_limits
                        )
                        .await
                        .unwrap(),
                        PendingFeedClaimDecision::Deferred(FeedRunDeferReason::Capacity)
                    ),
                    "an active OPDS lease must also reserve the shared source-run ceiling for feed claims"
                );
            } else {
                assert!(matches!(
                    c.claim_recurring_feed_pending_drain(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        feed.id,
                        feed_limits
                    )
                    .await
                    .unwrap(),
                    PendingFeedClaimDecision::Claimed(_)
                ));
                assert!(matches!(
                    c.claim_recurring_opds2_run(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        opds.id,
                        opds_limits
                    )
                    .await
                    .unwrap(),
                    Opds2RunClaimDecision::Deferred(Opds2RunDeferReason::Capacity)
                ));
            }
            assert_eq!(
                c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, feed.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .attempts,
                u32::from(!opds_first)
            );
            assert_eq!(
                c.inspect_recurring_opds2_run(f.scope.principal, f.scope.library, true, opds.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .attempts,
                u32::from(opds_first)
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
}
