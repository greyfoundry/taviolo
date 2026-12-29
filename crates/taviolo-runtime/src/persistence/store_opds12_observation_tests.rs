//! The real XML reader proof and admitted native command outlive a discarded reply.
use super::*;
#[test]
fn actual_stopped_opds12_observation_survives_an_abandoned_native_reply_without_redispatch() {
    use crate::{
        persistence::acquisitions::{
            Opds12RunClaimDecision, Opds12RunClaimLimits, Opds12RunFailureDisposition,
            Opds12SourceConfigurationInput, SourceUri,
        },
        sources::http::{
            HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy,
            Opds12RunExecutionInput, PinnedOrigin,
        },
    };
    let network = http_source::Fixture::new(|_| {
        http_source::Reply::Raw(http_source::response(200,"",br#"<feed xmlns="http://www.w3.org/2005/Atom"><id>urn:owned:reply:feed</id><title>Owned reply feed</title><entry><id>urn:owned:reply:one</id><title>Owned entry</title><link rel="http://opds-spec.org/acquisition/open-access" href="owned.epub" type="application/epub+zip"/></entry></feed>"#))
    });
    let origin = format!("http://owned-feed-reply.test:{}", network.address.port());
    let (root, scope, mut planned) = acquisitions::opds12_run_37_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let limits = Opds12RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: crate::adapters::sources::opds::Opds12Limits::new(
            crate::adapters::sources::opds::Opds12Bounds {
                bytes: 65536,
                entries: 64,
                depth: 16,
                text: 4096,
                links: 4,
                events: 4096,
                attributes: 32,
                namespaces: 128,
            },
        )
        .unwrap(),
    };
    let (run, input) = rt.block_on(async {
        let c = owner.client();
        planned.configuration = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                planned.configuration.source,
                1,
                Opds12SourceConfigurationInput {
                    document: SourceUri::from_owned(format!("{origin}/feed")).unwrap(),
                    limits: limits.opds,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let run = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, planned)
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(scope.principal, scope.library, true, run.id, limits)
            .await
            .unwrap()
        else {
            panic!("missing original lease")
        };
        (
            run,
            Opds12RunExecutionInput {
                principal: scope.principal,
                library: scope.library,
                lease: claim.lease,
                limits,
                on_failure: Opds12RunFailureDisposition::Fail,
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
    let proof = http.observe_opds12_stopped_for_test(&owner, input).unwrap();
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    let observed = rt.block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_recurring_opds12_run_observation(
                scope.principal,
                scope.library,
                true,
                run.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.inspect_recurring_opds12_run_lease(scope.principal, scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap()
                .record
                .attempts,
            1
        );
        let release = gate(&c);
        let mut pending = Box::pin(c.record_opds12_run_stopped_for_test(proof));
        let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
        drop(pending);
        assert!(matches!(readiness, Poll::Pending));
        assert!(crate::persistence::StateAuthority::try_acquire(root.path()).is_err());
        release.send(()).unwrap();
        // The FIFO inspection follows the accepted command whose reply was discarded.
        let observed = c
            .inspect_recurring_opds12_run_observation(scope.principal, scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.run.id, run.id);
        assert_eq!(observed.run.state, JobState::Completed);
        assert_eq!(observed.generation.get(), 1);
        assert_eq!(observed.run.attempts, 1);
        assert_eq!(observed.run.trigger.cycle.admitted, 0);
        assert_eq!(observed.document.entries, 1);
        assert!(
            c.inspect_recurring_opds12_run_lease(scope.principal, scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        observed
    });
    assert_eq!(http.observe_opds12_run(&owner, input).unwrap(), observed);
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    rt.block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_opds12_run_observation(
                scope.principal,
                scope.library,
                true,
                run.id
            )
            .await
            .unwrap(),
            Some(observed)
        );
        let replay = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, planned)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, run.id);
        assert_eq!(replay.record.attempts, 1);
        owner.shutdown().await.unwrap();
    });
}
