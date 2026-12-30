use super::*;
#[path = "transport/cooldown.rs"]
mod cooldown;
#[path = "transport/native.rs"]
mod native;
#[path = "transport/observation_host.rs"]
mod observation_host;
#[path = "transport/planned_observation_host.rs"]
mod planned_observation_host;
#[path = "transport/platform.rs"]
mod platform;
#[path = "transport/process.rs"]
mod process;
#[path = "transport/shared_host.rs"]
mod shared_host;
use std::{net::SocketAddr, time::Duration};
use taviolo_runtime::{
    persistence::acquisitions::{DiscoveryEligibility, FeedRunClaimDecision, FeedRunClaimLimits},
    sources::http::{
        FeedRunExecutionInput, FeedRunFailureDisposition, HttpDns, HttpLimits, HttpSourceOwner,
        HttpTrust, NetworkPolicy, PinnedOrigin,
    },
};
#[path = "../support/http_source.rs"]
mod support;
use support::{Fixture as HttpFixture, Reply, response};

fn source(origin: &str, address: SocketAddr) -> HttpSourceOwner {
    HttpSourceOwner::new(
        NetworkPolicy::new(
            &[address.port()],
            vec![PinnedOrigin::new(origin, &[address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::new(2).unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(10),
            4,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap()
}
fn limits() -> FeedRunClaimLimits {
    FeedRunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
    }
}
fn prepare_plan(
    uri: &str,
) -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringFeedRunId,
) {
    let f = Fixture::new(IntervalCatchUp::All);
    let id = block_on(async {
        let c = f.owner.client();
        let configuration = c
            .revise_feed_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                1,
                FeedSourceConfigurationInput {
                    document: SourceUri::from_owned(uri.into()).unwrap(),
                    limits: limits().feed,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        c.plan_next_recurring_feed_run(
            f.scope.principal,
            f.scope.library,
            true,
            RecurringFeedRunInput {
                configuration,
                ..f.input(100)
            },
        )
        .await
        .unwrap()
        .unwrap()
        .record
        .id
    });
    (f, id)
}
fn prepare(
    uri: &str,
    on_failure: FeedRunFailureDisposition,
) -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringFeedRunId,
    FeedRunExecutionInput,
) {
    let (f, id) = prepare_plan(uri);
    let input = block_on(async {
        let FeedRunClaimDecision::Claimed(claim) = f
            .owner
            .client()
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, id, limits())
            .await
            .unwrap()
        else {
            panic!("original feed run claim missing")
        };
        FeedRunExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: claim.lease,
            limits: limits(),
            on_failure,
        }
    });
    (f, id, input)
}
const BODY:&[u8]=br#"<rss version="2.0"><channel><item><guid>owned-feed-item</guid><enclosure url="/media" type="audio/ogg" length="4"/></item></channel></rss>"#;

#[test]
fn stopped_failure_allows_only_an_explicit_bounded_retry_and_never_repeats_a_completed_attempt() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use taviolo_runtime::sources::http::{FeedRunFailure, HttpError};
    let seen = Arc::new(AtomicUsize::new(0));
    let request = seen.clone();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(if request.fetch_add(1, Ordering::SeqCst) == 0 {
            response(500, "", b"owned temporary failure")
        } else {
            response(200, "", BODY)
        })
    });
    let origin = format!("http://owned-retry.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/feed"),
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    );
    let http = source(&origin, network.address);
    let failed = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap_err();
    assert!(matches!(
        failed.failure,
        FeedRunFailure::Source(HttpError::HttpStatus { status: 500, .. })
    ));
    let record = failed.record.unwrap();
    assert_eq!(record.state, JobState::Ready { not_before: 0 });
    assert_eq!(record.attempts, 1);
    assert_eq!(record.max_attempts.get(), 2);
    let next = block_on(async {
        let c = f.owner.client();
        assert!(
            c.inspect_recurring_feed_run_observation(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .is_none()
        );
        let FeedRunClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run, limits())
            .await
            .unwrap()
        else {
            panic!("explicit retry missing")
        };
        assert_eq!(claim.lease.attempt().generation.get(), 2);
        assert_eq!(claim.record.attempts, 2);
        FeedRunExecutionInput {
            lease: claim.lease,
            ..input
        }
    });
    let observed = http
        .observe_feed(&f.owner, next, |_| DiscoveryEligibility::Eligible)
        .unwrap();
    assert_eq!(observed.generation.get(), 2);
    assert_eq!(observed.run.state, JobState::Completed);
    assert!(
        http.observe_feed(&f.owner, next, |_| DiscoveryEligibility::Eligible)
            .is_err()
    );
    assert!(
        http.observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
            .is_err()
    );
    assert_eq!(network.requests().len(), 2);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn unresolved_identity_refuses_the_whole_document_without_an_empty_checkpoint_or_admission() {
    use taviolo_runtime::sources::http::FeedRunFailure;
    let network = HttpFixture::new(|_| {
        Reply::Raw(response(200,"",br#"<rss version="2.0"><channel><item><guid>valid</guid></item><item><title>No declared ID</title></item></channel></rss>"#))
    });
    let origin = format!("http://owned-unresolved.test:{}", network.address.port());
    let (f, run, input) = prepare(&format!("{origin}/feed"), FeedRunFailureDisposition::Fail);
    let http = source(&origin, network.address);
    let failed = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap_err();
    assert_eq!(failed.failure, FeedRunFailure::UnresolvedIdentity);
    assert_eq!(failed.record.unwrap().state, JobState::Failed);
    block_on(async {
        let c = f.owner.client();
        assert!(
            c.inspect_recurring_feed_run_observation(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                f.scope.principal,
                f.scope.library,
                true,
                c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
                    .await
                    .unwrap()
                    .unwrap()
                    .trigger
                    .cycle
                    .id
            )
            .await
            .unwrap()
            .is_none()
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
    });
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn one_native_dispatch_prevents_duplicate_reads_and_cancellation_retains_capacity_until_request_stop()
 {
    use taviolo_runtime::persistence::acquisitions::{
        FeedRunDeferReason, IntervalSchedulePosition,
    };
    let (_release, gate) = tokio::sync::watch::channel(false);
    let network = HttpFixture::new(move |_| Reply::Hold {
        prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n<rss".to_vec(),
        suffix: Vec::new(),
        gate: gate.clone(),
    });
    let origin = format!("http://owned-held.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/feed"),
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    );
    let http = source(&origin, network.address);
    std::thread::scope(|scope| {
        let owner = &f.owner;
        let source = &http;
        let work = scope
            .spawn(move || source.observe_feed(owner, input, |_| DiscoveryEligibility::Eligible));
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while network.requests().is_empty() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(network.active(), 1);
        assert!(
            taviolo_runtime::sources::http::reconcile_feed_run(
                &f.owner,
                f.scope.principal,
                f.scope.library,
                true,
                input.lease,
                FeedRunFailureDisposition::RetryAt { not_before: 0 }
            )
            .is_err()
        );
        assert!(
            http.observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
                .is_err()
        );
        assert_eq!(network.requests().len(), 1);
        assert!(taviolo_runtime::persistence::StateAuthority::try_acquire(f.root.path()).is_err());
        block_on(async {
            let c = f.owner.client();
            assert_eq!(
                c.cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
                    .await
                    .unwrap()
                    .state,
                JobState::Cancelling
            );
            assert!(
                c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run)
                    .await
                    .unwrap()
                    .is_some()
            );
            let next = c
                .plan_next_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    RecurringFeedRunInput {
                        previous: Some(IntervalSchedulePosition {
                            reference: f.schedule.reference,
                            tick: 0,
                        }),
                        configuration: c
                            .inspect_recurring_feed_run(
                                f.scope.principal,
                                f.scope.library,
                                true,
                                run,
                            )
                            .await
                            .unwrap()
                            .unwrap()
                            .configuration
                            .reference,
                        ..f.input(160)
                    },
                )
                .await
                .unwrap()
                .unwrap();
            assert!(matches!(
                c.claim_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    next.record.id,
                    limits()
                )
                .await
                .unwrap(),
                FeedRunClaimDecision::Deferred(FeedRunDeferReason::Capacity)
            ));
        });
        http.stop();
        let failed = work.join().unwrap().unwrap_err();
        assert_eq!(failed.record.unwrap().state, JobState::Cancelled);
    });
    block_on(async {
        let c = f.owner.client();
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            1
        );
    });
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn revocation_after_complete_http_read_refuses_page_commit_but_records_stopped_capacity_without_a_key_or_future_grant()
 {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-revoked.test:{}", network.address.port());
    let (f, run, input) = prepare(&format!("{origin}/feed"), FeedRunFailureDisposition::Fail);
    let http = source(&origin, network.address);
    let c = f.owner.client();
    let failed = http
        .observe_feed(&f.owner, input, |_| {
            block_on(c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob))
                .unwrap();
            DiscoveryEligibility::Eligible
        })
        .unwrap_err();
    assert_eq!(failed.record.unwrap().state, JobState::Failed);
    block_on(async {
        c.grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_feed_run_observation(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .is_none()
        );
    });
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn configured_feed_observation_uses_owned_ipv6_transport_and_retains_explicit_continuation() {
    let network = HttpFixture::ipv6(|_| {
        Reply::Raw(response(200,"",br#"<feed xmlns="http://www.w3.org/2005/Atom"><link rel="next" href="/next"/><entry><id>owned-atom-id</id></entry></feed>"#))
    });
    let origin = format!("http://{}", network.address);
    let (f, run, input) = prepare(&network.url("/feed"), FeedRunFailureDisposition::Fail);
    let http = source(&origin, network.address);
    let observed = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Undetermined)
        .unwrap();
    assert!(observed.page.has_continuation);
    assert_eq!(observed.run.state, JobState::Completed);
    assert_eq!(
        observed.page.page.observations[0].eligibility,
        DiscoveryEligibility::Undetermined
    );
    block_on(async {
        let original = f
            .owner
            .client()
            .resolve_recurring_source_document(
                f.scope.principal,
                f.scope.library,
                true,
                observed.page.page.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            original.continuation.unwrap().expose_secret(),
            format!("{origin}/next")
        );
        assert_eq!(observed.run.id, run);
    });
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn owned_feed_read_commits_complete_original_page_and_stopped_generation_without_a_transfer_job() {
    let network = HttpFixture::new(|_| {
        Reply::Raw(response(200,"",br#"<rss version="2.0"><channel><item><guid>owned-feed-item</guid><enclosure url="/media" type="audio/ogg" length="4"/></item></channel></rss>"#))
    });
    let origin = format!("http://owned-feed.test:{}", network.address.port());
    let f = Fixture::new(IntervalCatchUp::All);
    let (run, claim) = block_on(async {
        let c = f.owner.client();
        let config = c
            .revise_feed_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                1,
                FeedSourceConfigurationInput {
                    document: SourceUri::from_owned(format!("{origin}/feed")).unwrap(),
                    limits: limits().feed,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let run = c
            .plan_next_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringFeedRunInput {
                    configuration: config,
                    ..f.input(100)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let FeedRunClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("due configured run missing")
        };
        (run, *claim)
    });
    let http = source(&origin, network.address);
    let observed = http
        .observe_feed(
            &f.owner,
            FeedRunExecutionInput {
                principal: f.scope.principal,
                library: f.scope.library,
                lease: claim.lease,
                limits: limits(),
                on_failure: FeedRunFailureDisposition::Fail,
            },
            |_| DiscoveryEligibility::Eligible,
        )
        .unwrap();
    assert_eq!(observed.run.id, run.id);
    assert_eq!(observed.run.state, JobState::Completed);
    assert_eq!(observed.run.attempts, 1);
    assert_eq!(observed.page.page.observations.len(), 1);
    assert_eq!(
        observed.page.page.observations[0]
            .identifier
            .expose_identifier(),
        "owned-feed-item"
    );
    assert_eq!(observed.generation.get(), 1);
    assert_eq!(observed.http.status, 200);
    assert!(observed.http.byte_length > 0);
    assert!(!observed.page.has_continuation);
    assert_eq!(network.requests().len(), 1);
    assert!(!format!("{observed:?}").contains("http://owned-feed.test"));
    block_on(async {
        let c = f.owner.client();
        let original = c
            .inspect_recurring_feed_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original, observed);
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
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
    });
    http.shutdown().unwrap();
    drop(network);
    block_on(f.owner.shutdown()).unwrap();
}

#[path = "transport/original_observation_host.rs"]
mod original_observation_host;
