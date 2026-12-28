use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{AcquisitionCapacity, AcquisitionError, AcquisitionKey, HttpAcquisitionRequest},
    store::RequestError,
};

#[test]
fn independent_interest_shares_the_host_gate_before_consuming_its_first_attempt() {
    use taviolo_runtime::persistence::acquisitions::FeedRunDeferReason;
    let network = HttpFixture::new(|_| Reply::Raw(response(429, "Retry-After: 172800\r\n", b"")));
    let origin = format!("http://owned-two-feeds.test:{}", network.address.port());
    let (f, _run, input) = prepare(&format!("{origin}/first"), FeedRunFailureDisposition::Fail);
    let other = block_on(async {
        let c = f.owner.client();
        let source = c
            .register_discovery_source(
                f.scope.principal,
                f.scope.library,
                true,
                &DiscoverySourceNamespace::parse("feed-runs-account").unwrap(),
                &DiscoverySourceIdentifier::parse("independent-feed").unwrap(),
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
                    document: SourceUri::from_owned(format!("{origin}/second")).unwrap(),
                    limits: limits().feed,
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
                &RecurringInterestKey::parse("independent-interest").unwrap(),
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
                &IntervalScheduleKey::parse("independent-schedule").unwrap(),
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
        c.plan_next_recurring_feed_run(
            f.scope.principal,
            f.scope.library,
            true,
            RecurringFeedRunInput {
                schedule: schedule.reference,
                configuration,
                ..f.input(100)
            },
        )
        .await
        .unwrap()
        .unwrap()
        .record
    });
    let http = source(&origin, network.address);
    assert!(
        http.observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
            .unwrap_err()
            .record
            .is_some()
    );
    block_on(async {
        let c = f.owner.client();
        assert!(
            c.inspect_recurring_feed_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                other.configuration.reference.source
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(matches!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                other.id,
                limits()
            )
            .await
            .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::HostCooldown {
                not_before: Some(_)
            })
        ));
        let current = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, other.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.attempts, 0);
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, other.id)
                .await
                .unwrap()
                .is_none()
        );
    });
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn redirected_feed_feedback_restricts_the_actual_responding_host_without_restricting_the_origin_host()
 {
    let target = HttpFixture::new(|request| {
        assert!(request.starts_with(b"GET /document "));
        Reply::Raw(response(503, "Retry-After: 172800\r\n", b""))
    });
    let target_origin = format!("http://owned-feed-target.test:{}", target.address.port());
    let location = format!("Location: {target_origin}/document\r\n");
    let origin = HttpFixture::new(move |request| {
        assert!(request.starts_with(b"GET /feed "));
        Reply::Raw(response(302, &location, b""))
    });
    let origin_uri = format!("http://owned-feed-origin.test:{}", origin.address.port());
    let (f, run, input) = prepare(
        &format!("{origin_uri}/feed"),
        FeedRunFailureDisposition::Fail,
    );
    let http = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[origin.address.port(), target.address.port()],
            vec![
                PinnedOrigin::new(&origin_uri, &[origin.address.ip()]).unwrap(),
                PinnedOrigin::new(&target_origin, &[target.address.ip()]).unwrap(),
            ],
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
    .unwrap();
    let stopped = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap_err();
    assert_eq!(stopped.record.unwrap().state, JobState::Failed);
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
        let feedback = c
            .inspect_recurring_feed_cooldown(f.scope.principal, f.scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        let host = c
            .inspect_feed_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                feedback.responding_host.unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(host.last_hop, 1);
        assert_eq!(host.last_status, 503);
        assert_eq!(host.last_run, run);
        let mut jobs = Vec::new();
        for (name, uri) in [
            ("origin-media", &origin_uri),
            ("responding-host-media", &target_origin),
        ] {
            jobs.push(
                c.admit_http_acquisition(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    &AcquisitionKey::parse(name).unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned(format!("{uri}/media")).unwrap(),
                        64,
                        2,
                    )
                    .unwrap(),
                    n(16),
                )
                .await
                .unwrap()
                .record,
            );
        }
        let capacity = AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 1024).unwrap();
        let claim = c
            .claim_http_acquisition(true, capacity, NonZeroU16::new(600).unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.record.id, jobs[0].id);
        assert_eq!(
            c.claim_http_acquisition(true, capacity, NonZeroU16::new(600).unwrap())
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceCooling)
        );
        let deferred = c
            .inspect_acquisition(f.scope.principal, f.scope.library, true, jobs[1].id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(deferred.snapshot.attempts, 0);
    });
    assert_eq!(origin.requests().len(), 1);
    assert_eq!(target.requests().len(), 1);
    http.shutdown().unwrap();
    origin.close();
    target.close();
    block_on(f.owner.shutdown()).unwrap();
}
