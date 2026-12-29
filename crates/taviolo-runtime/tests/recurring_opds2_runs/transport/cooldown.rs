use super::*;
use taviolo_runtime::persistence::acquisitions::{IntervalSchedulePosition, Opds2RunDeferReason};

#[test]
fn unrepresentable_server_delay_persists_an_explicit_opds2_source_and_host_pause_without_inventing_a_shorter_deadline()
 {
    let network = HttpFixture::new(|_| {
        Reply::Raw(response(503, "Retry-After: 18446744073709551615\r\n", b""))
    });
    let origin = format!("http://owned-opds2-paused.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds2RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    assert!(
        http.observe_opds2_run(&f.owner, input)
            .unwrap_err()
            .record
            .is_some()
    );
    block_on(async {
        let c = f.owner.client();
        let pause = c
            .inspect_recurring_opds2_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                run.configuration.reference.source,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pause.not_before, None);
        assert_eq!(pause.last_status, 503);
        assert_eq!(
            c.inspect_opds2_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                pause.responding_host.unwrap()
            )
            .await
            .unwrap()
            .unwrap()
            .not_before,
            None
        );
        let next = c
            .plan_next_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds2RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: 0,
                    }),
                    configuration: run.configuration.reference,
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            c.claim_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                next.record.id,
                limits()
            )
            .await
            .unwrap(),
            Opds2RunClaimDecision::Deferred(Opds2RunDeferReason::SourceCooldown {
                not_before: None
            })
        ));
    });
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn redirected_opds2_feedback_names_the_actual_responding_hop_and_only_that_host_blocks_existing_downloads()
 {
    use taviolo_runtime::{
        content::{LocalContent, PartialDisposition},
        persistence::acquisitions::{AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest},
        sources::http::{HttpAcquisitionError, HttpError},
    };
    let responding = HttpFixture::new(|request| {
        assert!(request.starts_with(b"GET /catalog "));
        Reply::Raw(response(503, "Retry-After: 120\r\n", b""))
    });
    let responding_origin = format!(
        "http://owned-opds2-responding.test:{}",
        responding.address.port()
    );
    let target = responding_origin.clone();
    let initial = HttpFixture::new(move |request| {
        Reply::Raw(if request.starts_with(b"GET /entry ") {
            response(302, &format!("Location: {target}/catalog\r\n"), b"")
        } else {
            assert!(request.starts_with(b"GET /asset "));
            response(200, "", b"owned initial asset")
        })
    });
    let initial_origin = format!("http://owned-opds2-initial.test:{}", initial.address.port());
    let (f, run, input) = prepare(
        &format!("{initial_origin}/entry"),
        Opds2RunFailureDisposition::Fail,
    );
    let (a, b) = block_on(async {
        let c = f.owner.client();
        for (key, origin) in [
            ("owned-initial-media", &initial_origin),
            ("owned-responding-media", &responding_origin),
        ] {
            c.admit_http_acquisition(
                f.scope.principal,
                f.scope.library,
                true,
                &AcquisitionKey::parse(key).unwrap(),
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
        }
        let capacity = AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 128).unwrap();
        let a = c
            .claim_http_acquisition(true, capacity, NonZeroU16::new(600).unwrap())
            .await
            .unwrap()
            .unwrap();
        let b = c
            .claim_http_acquisition(true, capacity, NonZeroU16::new(600).unwrap())
            .await
            .unwrap()
            .unwrap();
        (a, b)
    });
    let content = LocalContent::open(
        &f.owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap();
    let http = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[initial.address.port(), responding.address.port()],
            vec![
                PinnedOrigin::new(&initial_origin, &[initial.address.ip()]).unwrap(),
                PinnedOrigin::new(&responding_origin, &[responding.address.ip()]).unwrap(),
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
    assert!(
        http.observe_opds2_run(&f.owner, input)
            .unwrap_err()
            .record
            .is_some()
    );
    block_on(async {
        let c = f.owner.client();
        let actual = c
            .inspect_recurring_opds2_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                run.configuration.reference.source,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(actual.last_hop, 1);
        assert_eq!(actual.last_status, 503);
        let host = c
            .inspect_opds2_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                actual.responding_host.unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(host.last_hop, 1);
        assert_eq!(host.last_run, run.id);
    });
    assert_eq!(http.acquire(&content, a).unwrap().byte_length, 19);
    let lease = b.lease;
    assert!(matches!(
        http.acquire(&content, b),
        Err(HttpAcquisitionError::Source(
            HttpError::SourceCooldown { .. }
        ))
    ));
    content
        .reconcile_partial(lease, PartialDisposition::Fail)
        .unwrap();
    assert_eq!(initial.requests().len(), 2);
    assert_eq!(responding.requests().len(), 1);
    http.shutdown().unwrap();
    drop(content);
    initial.close();
    responding.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn actual_download_feedback_gates_an_already_claimed_opds2_catalog_before_connecting() {
    use taviolo_runtime::{
        content::{LocalContent, PartialDisposition},
        persistence::acquisitions::{AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest},
    };
    let network = HttpFixture::new(|request| {
        assert!(request.starts_with(b"GET /asset "));
        Reply::Raw(response(429, "Retry-After: 120\r\n", b""))
    });
    let origin = format!(
        "http://owned-opds2-download-pause.test:{}",
        network.address.port()
    );
    let (f, _run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds2RunFailureDisposition::Fail,
    );
    let claim = block_on(async {
        let c = f.owner.client();
        c.admit_http_acquisition(
            f.scope.principal,
            f.scope.library,
            true,
            &AcquisitionKey::parse("owned-before-opds2-pause").unwrap(),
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
    assert!(http.acquire(&content, claim).is_err());
    content
        .reconcile_partial(lease, PartialDisposition::Fail)
        .unwrap();
    let failure = http.observe_opds2_run(&f.owner, input).unwrap_err();
    assert_eq!(failure.record.unwrap().state, JobState::Failed);
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    drop(content);
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn actual_opds2_rate_limit_keeps_native_source_and_shared_host_restrictions_until_each_exact_clear()
{
    let network =
        HttpFixture::new(|_| Reply::Raw(response(429, "Retry-After: 120\r\n", b"owned pause")));
    let uri = network.url("/catalog");
    let origin = format!("http://{}", network.address);
    let (f, run, input) = prepare(&uri, Opds2RunFailureDisposition::Fail);
    let http = source(&origin, network.address);
    let failure = http.observe_opds2_run(&f.owner, input).unwrap_err();
    assert_eq!(failure.record.unwrap().state, JobState::Failed);
    assert_eq!(network.requests().len(), 1);
    block_on(async {
        let c = f.owner.client();
        assert!(
            c.inspect_recurring_opds2_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                run.id
            )
            .await
            .unwrap()
            .is_none()
        );
        let delay = c
            .inspect_recurring_opds2_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                run.configuration.reference.source,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(delay.last_run, run.id);
        assert_eq!(delay.last_generation.get(), 1);
        assert_eq!(delay.last_hop, 0);
        assert_eq!(delay.last_status, 429);
        assert!(!delay.cleared);
        assert!(delay.not_before.unwrap() > delay.observed_at);
        let host = delay.responding_host.unwrap();
        let shared = c
            .inspect_opds2_host_cooldown(f.scope.principal, f.scope.library, true, host)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(shared.last_run, run.id);
        assert_eq!(shared.last_status, 429);
        let next = c
            .plan_next_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds2RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: 0,
                    }),
                    configuration: run.configuration.reference,
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        assert!(matches!(
            c.claim_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                next.id,
                limits()
            )
            .await
            .unwrap(),
            Opds2RunClaimDecision::Deferred(Opds2RunDeferReason::SourceCooldown { .. })
        ));
        let cleared = c
            .clear_recurring_opds2_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                delay.source,
                delay.revision,
            )
            .await
            .unwrap();
        assert!(!cleared.replayed && cleared.cooldown.cleared);
        assert!(
            c.clear_recurring_opds2_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                delay.source,
                delay.revision
            )
            .await
            .unwrap()
            .replayed
        );
        assert!(matches!(
            c.claim_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                next.id,
                limits()
            )
            .await
            .unwrap(),
            Opds2RunClaimDecision::Deferred(Opds2RunDeferReason::HostCooldown { .. })
        ));
        let clear_host = c
            .clear_opds2_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                host,
                shared.revision,
            )
            .await
            .unwrap();
        assert!(!clear_host.replayed);
        assert!(
            c.clear_opds2_host_cooldown(
                f.scope.principal,
                f.scope.library,
                true,
                host,
                shared.revision
            )
            .await
            .unwrap()
            .replayed
        );
        let Opds2RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_run(f.scope.principal, f.scope.library, true, next.id, limits())
            .await
            .unwrap()
        else {
            panic!("exact clears must release the original known restrictions")
        };
        assert_eq!(claim.record.attempts, 1);
        c.cancel_recurring_opds2_run(f.scope.principal, f.scope.library, true, next.id)
            .await
            .unwrap();
        c.reconcile_recurring_opds2_run(
            f.scope.principal,
            f.scope.library,
            true,
            claim.lease,
            Opds2RunFailureDisposition::Fail,
        )
        .await
        .unwrap();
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
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn newly_received_opds2_host_feedback_gates_an_already_claimed_download_before_connecting() {
    use taviolo_runtime::{
        content::{LocalContent, PartialDisposition},
        persistence::acquisitions::{AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest},
        sources::http::{HttpAcquisitionError, HttpError},
    };
    let network = HttpFixture::new(|_| Reply::Raw(response(503, "Retry-After: 172800\r\n", b"")));
    let origin = format!(
        "http://owned-opds2-active-host.test:{}",
        network.address.port()
    );
    let (f, _run, input) = prepare(
        &format!("{origin}/feed"),
        Opds2RunFailureDisposition::RetryAt { not_before: 0 },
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
    let failure = http.observe_opds2_run(&f.owner, input).unwrap_err();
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
fn opds2_redirect_retry_after_retains_source_deferral_without_creating_a_shared_host_pause() {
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
        "http://owned-opds2-redirect-delay.test:{}",
        network.address.port()
    );
    let (f, run, input) = prepare(
        &format!("{origin}/feed"),
        Opds2RunFailureDisposition::RetryAt { not_before: 0 },
    );
    let http = source(&origin, network.address);
    assert!(
        http.observe_opds2_run(&f.owner, input)
            .unwrap_err()
            .record
            .is_some()
    );
    block_on(async {
        let c = f.owner.client();
        let source = c
            .inspect_recurring_opds2_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap()
            .configuration
            .reference
            .source;
        let cooldown = c
            .inspect_recurring_opds2_cooldown(f.scope.principal, f.scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cooldown.last_status, 302);
        assert!(cooldown.responding_host.is_none());
        let hosts = c
            .list_opds2_host_cooldowns(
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
