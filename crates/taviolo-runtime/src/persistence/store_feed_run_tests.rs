//! Admitted native commands outlive the caller's abandoned reply, without redispatch.
use super::*;
use crate::{
    adapters::sources::feeds::FeedLimits,
    persistence::acquisitions::{
        self, AcquisitionError, FeedRunClaimDecision, FeedRunClaimLimits, FeedRunDeferReason,
    },
};
use std::{
    future::{Future, poll_fn},
    task::Poll,
    time::Duration,
};
use taviolo_core::jobs::JobState;
#[path = "../../tests/support/http_source.rs"]
#[expect(
    dead_code,
    reason = "The shared fixture's TLS, IPv6 and held-body cases run in integration targets."
)]
pub(in crate::persistence) mod http_source;
fn gate(client: &StoreClient) -> std::sync::mpsc::Sender<()> {
    let (entered, entry) = std::sync::mpsc::channel();
    let (release, resume) = std::sync::mpsc::channel();
    client
        .enqueue::<AcquisitionError>(Command::NativeProbe(NativeProbe {
            entered,
            release: resume,
            mode: ProbeMode::Close,
        }))
        .unwrap();
    if entry.recv_timeout(Duration::from_secs(20)).is_err() {
        let _ = release.send(());
        panic!("owned feed-run queue gate deadline");
    }
    release
}
#[test]
fn accepted_feed_run_plan_and_claim_survive_dropped_replies_with_original_identity_and_consumed_budget()
 {
    let (root, scope, input) = acquisitions::feed_run_26_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let c = owner.client();
            let release = gate(&c);
            let mut pending = Box::pin(c.plan_next_recurring_feed_run(
                scope.principal,
                scope.library,
                true,
                input,
            ));
            let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
            drop(pending);
            release.send(()).unwrap();
            assert!(matches!(readiness, Poll::Pending));
            let replay = c
                .plan_next_recurring_feed_run(scope.principal, scope.library, true, input)
                .await
                .unwrap()
                .unwrap();
            assert!(replay.replayed);
            assert_eq!(replay.record.trigger.occurrence.tick, 0);
            assert_eq!(replay.record.attempts, 0);
            let limits = FeedRunClaimLimits {
                max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap(),
                feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
            };
            let release = gate(&c);
            let mut pending = Box::pin(c.claim_recurring_feed_run(
                scope.principal,
                scope.library,
                true,
                replay.record.id,
                limits,
            ));
            let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
            drop(pending);
            release.send(()).unwrap();
            assert!(matches!(readiness, Poll::Pending));
            let held = c
                .inspect_recurring_feed_run_lease(
                    scope.principal,
                    scope.library,
                    true,
                    replay.record.id,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(held.record.attempts, 1);
            assert_eq!(held.record.state, JobState::Running);
            assert!(matches!(
                c.claim_recurring_feed_run(
                    scope.principal,
                    scope.library,
                    true,
                    replay.record.id,
                    limits
                )
                .await
                .unwrap(),
                FeedRunClaimDecision::Deferred(FeedRunDeferReason::AlreadyHeld)
            ));
            assert!(
                c.list_http_acquisitions(
                    scope.principal,
                    scope.library,
                    true,
                    None,
                    std::num::NonZeroU8::MIN
                )
                .await
                .unwrap()
                .entries
                .is_empty()
            );
            owner.shutdown().await.unwrap();
        });
}

#[test]
fn actual_stopped_feed_observation_survives_an_abandoned_native_reply_without_redispatch() {
    use crate::{
        persistence::acquisitions::{
            DiscoveryEligibility, FeedSourceConfigurationInput, SourceUri,
        },
        sources::http::{
            FeedRunExecutionInput, FeedRunFailureDisposition, HttpDns, HttpLimits, HttpSourceOwner,
            HttpTrust, NetworkPolicy, PinnedOrigin,
        },
    };
    let network = http_source::Fixture::new(|_| {
        http_source::Reply::Raw(http_source::response(200,"",br#"<rss version="2.0"><channel><item><guid>owned-reply-item</guid></item></channel></rss>"#))
    });
    let origin = format!("http://owned-feed-reply.test:{}", network.address.port());
    let (root, scope, mut planned) = acquisitions::feed_run_26_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let limits = FeedRunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
    };
    let (run, input) = rt.block_on(async {
        let c = owner.client();
        planned.configuration = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                planned.configuration.source,
                1,
                FeedSourceConfigurationInput {
                    document: SourceUri::from_owned(format!("{origin}/feed")).unwrap(),
                    limits: limits.feed,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let run = c
            .plan_next_recurring_feed_run(scope.principal, scope.library, true, planned)
            .await
            .unwrap()
            .unwrap()
            .record;
        let FeedRunClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_run(scope.principal, scope.library, true, run.id, limits)
            .await
            .unwrap()
        else {
            panic!("missing original lease")
        };
        (
            run,
            FeedRunExecutionInput {
                principal: scope.principal,
                library: scope.library,
                lease: claim.lease,
                limits,
                on_failure: FeedRunFailureDisposition::Fail,
            },
        )
    });
    let http = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[network.address.port()],
            vec![PinnedOrigin::new(&origin, &[network.address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::MIN,
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(10),
            4,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap();
    // This private test entry uses the real reader, EOF and stopped acknowledgement.
    let proof = http
        .observe_feed_stopped_for_test(&owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap();
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    let observed = rt.block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_recurring_feed_run_observation(scope.principal, scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            c.inspect_recurring_feed_run_lease(scope.principal, scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap()
                .record
                .attempts,
            1
        );
        let release = gate(&c);
        let mut pending = Box::pin(c.record_feed_run_stopped_for_test(proof));
        let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
        drop(pending);
        assert!(matches!(readiness, Poll::Pending));
        assert!(crate::persistence::StateAuthority::try_acquire(root.path()).is_err());
        release.send(()).unwrap();
        // The FIFO inspection follows the accepted command whose reply was discarded.
        let observed = c
            .inspect_recurring_feed_run_observation(scope.principal, scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.run.id, run.id);
        assert_eq!(observed.run.state, JobState::Completed);
        assert_eq!(observed.generation.get(), 1);
        assert_eq!(observed.run.attempts, 1);
        assert_eq!(observed.run.trigger.cycle.admitted, 0);
        assert_eq!(observed.page.page.observations.len(), 1);
        assert!(
            c.inspect_recurring_feed_run_lease(scope.principal, scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        observed
    });
    assert!(
        http.observe_feed(&owner, input, |_| DiscoveryEligibility::Eligible)
            .is_err()
    );
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    rt.block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_feed_run_observation(scope.principal, scope.library, true, run.id)
                .await
                .unwrap(),
            Some(observed)
        );
        let replay = c
            .plan_next_recurring_feed_run(scope.principal, scope.library, true, planned)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, run.id);
        assert_eq!(replay.record.attempts, 1);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn accepted_pending_finish_survives_abandoned_native_reply_and_reopen_without_a_feed_observation() {
    use crate::{
        execution::recurring::{PendingFeedExecutionInput, PendingFeedRun},
        persistence::acquisitions::{
            PendingFeedClaimDecision, PendingFeedClaimLimits, PendingFeedCommand,
        },
        sources::http::FeedRunFailureDisposition,
    };
    let (root, scope, input) = acquisitions::feed_run_26_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let claim = rt.block_on(async {
        let c = owner.client();
        let run = c
            .plan_next_recurring_feed_pending_drain(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let PendingFeedClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_pending_drain(
                scope.principal,
                scope.library,
                true,
                run.id,
                PendingFeedClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("pending claim unavailable")
        };
        claim
    });
    let work = PendingFeedRun::begin(
        &owner,
        PendingFeedExecutionInput {
            principal: scope.principal,
            library: scope.library,
            lease: claim.lease,
            on_failure: FeedRunFailureDisposition::Fail,
        },
    )
    .unwrap();
    let receipt = rt.block_on(async {
        let c = owner.client();
        let release = gate(&c);
        let mut pending = Box::pin(c.pending_feed_for_test(
            scope.principal,
            scope.library,
            PendingFeedCommand::Finish { lease: claim.lease },
        ));
        let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
        drop(pending);
        assert!(matches!(readiness, Poll::Pending));
        assert!(crate::persistence::StateAuthority::try_acquire(root.path()).is_err());
        release.send(()).unwrap();
        let receipt = c
            .inspect_recurring_feed_pending_result(
                scope.principal,
                scope.library,
                true,
                claim.record.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(receipt.run.state, JobState::Completed);
        assert_eq!(receipt.generation.get(), 1);
        assert!(receipt.run.trigger.cycle.closed);
        assert!(
            c.inspect_recurring_feed_run_observation(
                scope.principal,
                scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_recurring_feed_pending_lease(
                scope.principal,
                scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        receipt
    });
    drop(work);
    rt.block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_feed_pending_result(
                scope.principal,
                scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap(),
            Some(receipt)
        );
        assert!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                NonZeroU8::new(8).unwrap()
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        let replay = c
            .plan_next_recurring_feed_pending_drain(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, claim.record.id);
        assert_eq!(replay.record.attempts, 1);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn actual_stopped_opds2_observation_survives_an_abandoned_native_reply_without_redispatch() {
    use crate::{
        persistence::acquisitions::{
            Opds2RunClaimDecision, Opds2RunClaimLimits, Opds2RunFailureDisposition,
            Opds2SourceConfigurationInput, SourceUri,
        },
        sources::http::{
            HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy, Opds2RunExecutionInput,
            PinnedOrigin,
        },
    };
    let network = http_source::Fixture::new(|_| {
        http_source::Reply::Raw(http_source::response(200,"",br#"{"metadata":{"title":"Owned reply catalog"},"links":[{"rel":"self","href":"/catalog","type":"application/opds+json"}],"publications":[{"metadata":{"title":"owned","identifier":"urn:owned:reply:one"},"links":[]}]}"#))
    });
    let origin = format!("http://owned-feed-reply.test:{}", network.address.port());
    let (root, scope, mut planned) = acquisitions::opds_run_31_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let limits = Opds2RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: crate::adapters::sources::opds::OpdsLimits::new(65536, 64, 16, 4096, 4, 4096)
            .unwrap(),
    };
    let (run, input) = rt.block_on(async {
        let c = owner.client();
        planned.configuration = c
            .revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                planned.configuration.source,
                1,
                Opds2SourceConfigurationInput {
                    document: SourceUri::from_owned(format!("{origin}/feed")).unwrap(),
                    limits: limits.opds,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let run = c
            .plan_next_recurring_opds2_run(scope.principal, scope.library, true, planned)
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds2RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_run(scope.principal, scope.library, true, run.id, limits)
            .await
            .unwrap()
        else {
            panic!("missing original lease")
        };
        (
            run,
            Opds2RunExecutionInput {
                principal: scope.principal,
                library: scope.library,
                lease: claim.lease,
                limits,
                on_failure: Opds2RunFailureDisposition::Fail,
            },
        )
    });
    let http = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[network.address.port()],
            vec![PinnedOrigin::new(&origin, &[network.address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::MIN,
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(10),
            4,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap();
    // This private test entry uses the real reader, EOF and stopped acknowledgement.
    let proof = http.observe_opds2_stopped_for_test(&owner, input).unwrap();
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    let observed = rt.block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_recurring_opds2_run_observation(scope.principal, scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            c.inspect_recurring_opds2_run_lease(scope.principal, scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap()
                .record
                .attempts,
            1
        );
        let release = gate(&c);
        let mut pending = Box::pin(c.record_opds2_run_stopped_for_test(proof));
        let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
        drop(pending);
        assert!(matches!(readiness, Poll::Pending));
        assert!(crate::persistence::StateAuthority::try_acquire(root.path()).is_err());
        release.send(()).unwrap();
        // The FIFO inspection follows the accepted command whose reply was discarded.
        let observed = c
            .inspect_recurring_opds2_run_observation(scope.principal, scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.run.id, run.id);
        assert_eq!(observed.run.state, JobState::Completed);
        assert_eq!(observed.generation.get(), 1);
        assert_eq!(observed.run.attempts, 1);
        assert_eq!(observed.run.trigger.cycle.admitted, 0);
        assert_eq!(observed.catalog.publications, 1);
        assert!(
            c.inspect_recurring_opds2_run_lease(scope.principal, scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        observed
    });
    assert_eq!(http.observe_opds2_run(&owner, input).unwrap(), observed);
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    rt.block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_opds2_run_observation(scope.principal, scope.library, true, run.id)
                .await
                .unwrap(),
            Some(observed)
        );
        let replay = c
            .plan_next_recurring_opds2_run(scope.principal, scope.library, true, planned)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, run.id);
        assert_eq!(replay.record.attempts, 1);
        owner.shutdown().await.unwrap();
    });
}

#[path = "store_opds12_observation_tests.rs"]
mod opds12;
