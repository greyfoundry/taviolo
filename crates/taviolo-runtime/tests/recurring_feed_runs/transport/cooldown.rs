use super::*;

#[test]
fn newly_received_feed_host_feedback_gates_an_already_claimed_download_before_connecting() {
    use taviolo_runtime::{
        content::{LocalContent, PartialDisposition},
        persistence::acquisitions::{AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest},
        sources::http::{HttpAcquisitionError, HttpError},
    };
    let network = HttpFixture::new(|_| Reply::Raw(response(503, "Retry-After: 172800\r\n", b"")));
    let origin = format!(
        "http://owned-feed-active-host.test:{}",
        network.address.port()
    );
    let (f, _run, input) = prepare(
        &format!("{origin}/feed"),
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    );
    let claim = block_on(async {
        let c = f.owner.client();
        c.admit_http_acquisition(
            f.scope.principal,
            f.scope.library,
            true,
            &AcquisitionKey::parse("already-claimed-feed-host").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned(format!("{origin}/asset")).unwrap(),
                64,
                2,
            )
            .unwrap(),
            n(16),
        )
        .await
        .unwrap();
        c.claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::MIN, 1024).unwrap(),
            NonZeroU16::new(600).unwrap(),
        )
        .await
        .unwrap()
        .unwrap()
    });
    let lease = claim.lease;
    let content = LocalContent::open(&f.owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let http = source(&origin, network.address);
    let failure = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap_err();
    assert!(failure.record.is_some());
    assert!(matches!(
        http.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::SourceCooldown {
            not_before: Some(_)
        }))
    ));
    assert_eq!(network.requests().len(), 1);
    assert!(network.requests()[0].starts_with(b"GET /feed "));
    content
        .reconcile_partial(lease, PartialDisposition::Fail)
        .unwrap();
    http.shutdown().unwrap();
    drop(content);
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn redirect_retry_after_retains_source_deferral_without_creating_a_shared_host_pause() {
    use taviolo_runtime::persistence::acquisitions::{
        AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest,
    };
    let network = HttpFixture::new(|request| {
        assert!(request.starts_with(b"GET /feed "));
        Reply::Raw(response(
            302,
            "Location: /later\r\nRetry-After: 172800\r\n",
            b"",
        ))
    });
    let origin = format!(
        "http://owned-feed-redirect-delay.test:{}",
        network.address.port()
    );
    let (f, run, input) = prepare(
        &format!("{origin}/feed"),
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    );
    let http = source(&origin, network.address);
    assert!(
        http.observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
            .unwrap_err()
            .record
            .is_some()
    );
    block_on(async {
        let c = f.owner.client();
        let source = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
            .await
            .unwrap()
            .unwrap()
            .configuration
            .reference
            .source;
        let cooldown = c
            .inspect_recurring_feed_cooldown(f.scope.principal, f.scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cooldown.last_status, 302);
        assert!(cooldown.responding_host.is_none());
        let hosts = c
            .list_feed_host_cooldowns(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::MIN,
            )
            .await
            .unwrap();
        assert!(hosts.entries.is_empty());
        assert!(hosts.last_examined.is_none());
        c.admit_http_acquisition(
            f.scope.principal,
            f.scope.library,
            true,
            &AcquisitionKey::parse("redirect-unrelated-media").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned(format!("{origin}/asset")).unwrap(),
                64,
                2,
            )
            .unwrap(),
            n(16),
        )
        .await
        .unwrap();
        assert!(
            c.claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::MIN, 1024).unwrap(),
                NonZeroU16::new(600).unwrap()
            )
            .await
            .unwrap()
            .is_some()
        );
    });
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn feed_retry_after_defers_existing_downloads_until_the_shared_host_revision_is_explicitly_cleared()
{
    use taviolo_runtime::persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionError, AcquisitionKey, FeedRunDeferReason,
            HttpAcquisitionRequest,
        },
        store::RequestError,
    };
    let network = HttpFixture::new(|_| Reply::Raw(response(429, "Retry-After: 172800\r\n", b"")));
    let origin = format!("http://owned-feed-shared.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/feed"),
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    );
    let job = block_on(
        f.owner.client().admit_http_acquisition(
            f.scope.principal,
            f.scope.library,
            true,
            &AcquisitionKey::parse("pending-feed-host-asset").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned(format!("{origin}/media")).unwrap(),
                64,
                2,
            )
            .unwrap(),
            n(16),
        ),
    )
    .unwrap()
    .record;
    let http = source(&origin, network.address);
    let failure = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap_err();
    assert_eq!(
        failure.record.unwrap().state,
        JobState::Ready { not_before: 0 }
    );
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::MIN, 1024).unwrap(),
                NonZeroU16::new(600).unwrap()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceCooling)
        );
        assert_eq!(
            c.inspect_acquisition(f.scope.principal, f.scope.library, true, job.id)
                .await
                .unwrap()
                .unwrap()
                .snapshot
                .attempts,
            0
        );
        let source = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
            .await
            .unwrap()
            .unwrap()
            .configuration
            .reference
            .source;
        let cooldown = c
            .inspect_recurring_feed_cooldown(f.scope.principal, f.scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        let host_id = cooldown.responding_host.unwrap();
        let host = c
            .inspect_feed_host_cooldown(f.scope.principal, f.scope.library, true, host_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(host.last_run, run);
        assert_eq!(host.last_source, source);
        assert_eq!(host.last_status, 429);
        assert_eq!(host.last_generation.get(), 1);
        c.clear_recurring_feed_cooldown(
            f.scope.principal,
            f.scope.library,
            true,
            source,
            cooldown.revision,
        )
        .await
        .unwrap();
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run, limits())
                .await
                .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::HostCooldown { .. })
        ));
        assert_eq!(
            c.claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::MIN, 1024).unwrap(),
                NonZeroU16::new(600).unwrap()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceCooling)
        );
        let cleared = c
            .clear_feed_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                host_id,
                host.revision,
            )
            .await
            .unwrap();
        assert!(!cleared.replayed);
        assert_eq!(cleared.cooldown.not_before, Some(0));
        let repeated = c
            .clear_feed_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                host_id,
                host.revision,
            )
            .await
            .unwrap();
        assert!(repeated.replayed);
        assert_eq!(repeated.cooldown, cleared.cooldown);
        let claim = c
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::MIN, 1024).unwrap(),
                NonZeroU16::new(600).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.record.id, job.id);
        assert_eq!(claim.record.snapshot.attempts, 1);
    });
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn existing_acquisition_host_restrictions_defer_a_feed_before_its_first_attempt() {
    use taviolo_runtime::{
        content::{LocalContent, PartialDisposition},
        persistence::acquisitions::{
            AcquisitionCapacity, AcquisitionKey, FeedRunDeferReason, HttpAcquisitionRequest,
        },
        sources::http::{HttpAcquisitionError, HttpError},
    };
    let network = HttpFixture::new(|_| Reply::Raw(response(429, "Retry-After: 172800\r\n", b"")));
    let origin = format!("http://owned-shared-host.test:{}", network.address.port());
    let (f, run) = prepare_plan(&format!("{origin}/feed"));
    let claim = block_on(async {
        let c = f.owner.client();
        c.admit_http_acquisition(
            f.scope.principal,
            f.scope.library,
            true,
            &AcquisitionKey::parse("owned-shared-host-asset").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned(format!("{origin}/asset")).unwrap(),
                64,
                2,
            )
            .unwrap(),
            n(16),
        )
        .await
        .unwrap();
        c.claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::MIN, 1024).unwrap(),
            NonZeroU16::new(600).unwrap(),
        )
        .await
        .unwrap()
        .unwrap()
    });
    let lease = claim.lease;
    let content = LocalContent::open(&f.owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let http = source(&origin, network.address);
    assert!(matches!(
        http.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::HttpStatus {
            status: 429,
            ..
        }))
    ));
    block_on(async {
        let c = f.owner.client();
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run, limits())
                .await
                .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::HostCooldown {
                not_before: Some(_)
            })
        ));
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            0
        );
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .is_none()
        );
    });
    assert_eq!(network.requests().len(), 1);
    content
        .reconcile_partial(lease, PartialDisposition::Fail)
        .unwrap();
    http.shutdown().unwrap();
    drop(content);
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn actual_retry_after_survives_reopen_and_configuration_edits_and_defers_attempts_until_checked_clear()
 {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use taviolo_runtime::persistence::acquisitions::{
        AcquisitionError, FeedRunDeferReason, IntervalSchedulePosition,
    };
    use taviolo_runtime::persistence::store::RequestError;
    let count = Arc::new(AtomicUsize::new(0));
    let requests = count.clone();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(if requests.fetch_add(1, Ordering::SeqCst) == 0 {
            response(429, "Retry-After: 172800\r\n", b"")
        } else {
            response(200, "", BODY)
        })
    });
    let origin = format!("http://owned-cooldown.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/feed"),
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    );
    let http = source(&origin, network.address);
    let failure = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap_err();
    assert_eq!(
        failure.record.unwrap().state,
        JobState::Ready { not_before: 0 }
    );
    let (restriction, source_id, next) = block_on(async {
        let c = f.owner.client();
        let original = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
            .await
            .unwrap()
            .unwrap();
        let source_id = original.configuration.reference.source;
        let restriction = c
            .inspect_recurring_feed_cooldown(f.scope.principal, f.scope.library, true, source_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(restriction.last_status, 429);
        assert_eq!(restriction.last_run, run);
        assert!(restriction.not_before.unwrap() >= restriction.observed_at + 172800);
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run, limits())
                .await
                .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::SourceCooldown {
                not_before: Some(_)
            })
        ));
        let configuration = c
            .revise_feed_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                source_id,
                2,
                FeedSourceConfigurationInput {
                    document: SourceUri::from_owned(format!("{origin}/future")).unwrap(),
                    limits: limits().feed,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let next = c
            .plan_next_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringFeedRunInput {
                    configuration,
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
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, next.id, limits())
                .await
                .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::SourceCooldown { .. })
        ));
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            1
        );
        assert_eq!(next.attempts, 0);
        (restriction, source_id, next.id)
    });
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("saved-owned.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_feed_cooldown(f.scope.principal, f.scope.library, true, source_id)
                .await
                .unwrap(),
            Some(restriction)
        );
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, next, limits())
                .await
                .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::SourceCooldown { .. })
        ));
        assert_eq!(
            c.clear_recurring_feed_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                source_id,
                std::num::NonZeroU64::new(restriction.revision.get() + 1).unwrap()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::FeedRunConflict)
        );
        let cleared = c
            .clear_recurring_feed_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                source_id,
                restriction.revision,
            )
            .await
            .unwrap();
        assert!(!cleared.replayed);
        assert_eq!(cleared.cooldown.not_before, Some(0));
        let replay = c
            .clear_recurring_feed_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                source_id,
                restriction.revision,
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.cooldown, cleared.cooldown);
        let host_id = restriction.responding_host.unwrap();
        let host = c
            .inspect_feed_host_cooldown(f.scope.principal, f.scope.library, true, host_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(host.last_run, run);
        assert_eq!(host.last_status, 429);
        let cleared_host = c
            .clear_feed_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                host_id,
                host.revision,
            )
            .await
            .unwrap();
        assert_eq!(cleared_host.cooldown.not_before, Some(0));
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(
        f.root.path().join("saved-owned.key"),
        f.root.path().join("acquisition.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let retry = block_on(async {
        let FeedRunClaimDecision::Claimed(claim) = owner
            .client()
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run, limits())
            .await
            .unwrap()
        else {
            panic!("checked clear did not permit explicit retry")
        };
        assert_eq!(claim.record.attempts, 2);
        assert!(!claim.record.configuration.current);
        FeedRunExecutionInput {
            lease: claim.lease,
            ..input
        }
    });
    let http = source(&origin, network.address);
    let observed = http
        .observe_feed(&owner, retry, |_| DiscoveryEligibility::Eligible)
        .unwrap();
    assert_eq!(observed.run.state, JobState::Completed);
    assert_eq!(network.requests().len(), 2);
    assert!(network.requests()[1].starts_with(b"GET /feed "));
    http.shutdown().unwrap();
    network.close();
    block_on(owner.shutdown()).unwrap();
}
