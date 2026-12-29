use super::*;
use taviolo_runtime::persistence::acquisitions::{IntervalSchedulePosition, Opds12RunDeferReason};

#[test]
fn unrepresentable_server_delay_persists_an_explicit_opds12_source_and_host_pause_without_inventing_a_shorter_deadline()
 {
    let network = HttpFixture::new(|_| {
        Reply::Raw(response(503, "Retry-After: 18446744073709551615\r\n", b""))
    });
    let origin = format!("http://owned-opds12-paused.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds12RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    assert!(
        http.observe_opds12_run(&f.owner, input)
            .unwrap_err()
            .record
            .is_some()
    );
    block_on(async {
        let c = f.owner.client();
        let pause = c
            .inspect_recurring_opds12_cooldown(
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
            c.inspect_opds12_host_cooldown(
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
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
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
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                next.record.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::SourceCooldown {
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
fn redirected_opds12_feedback_names_the_actual_responding_hop_and_only_that_host_blocks_existing_downloads()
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
        "http://owned-opds12-responding.test:{}",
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
    let initial_origin = format!(
        "http://owned-opds12-initial.test:{}",
        initial.address.port()
    );
    let (f, run, input) = prepare(
        &format!("{initial_origin}/entry"),
        Opds12RunFailureDisposition::Fail,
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
        http.observe_opds12_run(&f.owner, input)
            .unwrap_err()
            .record
            .is_some()
    );
    block_on(async {
        let c = f.owner.client();
        let actual = c
            .inspect_recurring_opds12_cooldown(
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
            .inspect_opds12_host_cooldown(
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
fn actual_download_feedback_gates_an_already_claimed_opds12_catalog_before_connecting() {
    use taviolo_runtime::{
        content::{LocalContent, PartialDisposition},
        persistence::acquisitions::{AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest},
    };
    let network = HttpFixture::new(|request| {
        assert!(request.starts_with(b"GET /asset "));
        Reply::Raw(response(429, "Retry-After: 120\r\n", b""))
    });
    let origin = format!(
        "http://owned-opds12-download-pause.test:{}",
        network.address.port()
    );
    let (f, _run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds12RunFailureDisposition::Fail,
    );
    let claim = block_on(async {
        let c = f.owner.client();
        c.admit_http_acquisition(
            f.scope.principal,
            f.scope.library,
            true,
            &AcquisitionKey::parse("owned-before-opds12-pause").unwrap(),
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
    let failure = http.observe_opds12_run(&f.owner, input).unwrap_err();
    assert_eq!(failure.record.unwrap().state, JobState::Failed);
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    drop(content);
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[path = "cooldown_restrictions.rs"]
mod restrictions;
