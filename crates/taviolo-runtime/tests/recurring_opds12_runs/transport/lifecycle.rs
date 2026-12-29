use super::*;
use taviolo_runtime::persistence::acquisitions::{IntervalSchedulePosition, Opds12RunDeferReason};

#[test]
fn grant_or_intent_loss_during_the_actual_read_prevents_catalog_commit_and_only_positive_stop_retires_the_original_attempt()
 {
    for revoke in [false, true] {
        let (release, gate) = tokio::sync::watch::channel(false);
        let split = BODY.len() / 2;
        let mut prefix = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            BODY.len()
        )
        .into_bytes();
        prefix.extend_from_slice(&BODY[..split]);
        let network = HttpFixture::new(move |_| Reply::Hold {
            prefix: prefix.clone(),
            suffix: BODY[split..].to_vec(),
            gate: gate.clone(),
        });
        let origin = format!(
            "http://owned-opds12-authority.test:{}",
            network.address.port()
        );
        let (f, run, input) = prepare(
            &format!("{origin}/catalog"),
            Opds12RunFailureDisposition::RetryAt { not_before: 0 },
        );
        let http = source(&origin, network.address);
        std::thread::scope(|threads| {
            let owner = &f.owner;
            let source = &http;
            let task = threads.spawn(move || source.observe_opds12_run(owner, input));
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while network.requests().is_empty() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "owned OPDS 1.2 held-read readiness"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            block_on(async {
                let c = f.owner.client();
                if revoke {
                    c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
                        .await
                        .unwrap();
                } else {
                    c.revise_recurring_interest(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        &RecurringInterestKey::parse("interest").unwrap(),
                        1,
                        &RecurringInterestInput {
                            source: f.config.source,
                            profile: f.interest.profile.clone(),
                            enabled: false,
                            discovery: DiscoveryPatch::default(),
                        },
                    )
                    .await
                    .unwrap();
                }
            });
            release.send(true).unwrap();
            let result = task.join().unwrap().unwrap_err();
            assert_eq!(
                result.record.unwrap().state,
                JobState::Ready { not_before: 0 }
            );
        });
        assert_eq!(network.requests().len(), 1);
        assert_eq!(http.health().active_requests, 0);
        block_on(async {
            let c = f.owner.client();
            if revoke {
                c.grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
                    .await
                    .unwrap();
            }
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
            assert!(
                c.inspect_opds12_document_head(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.configuration.reference.source
                )
                .await
                .unwrap()
                .is_none()
            );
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
            let record = c
                .inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(record.attempts, 1);
            assert_eq!(record.state, JobState::Ready { not_before: 0 });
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
}

#[test]
fn dispatched_opds12_work_refuses_duplicate_io_and_retains_capacity_through_cancellation_until_positive_stop()
 {
    let (_release, gate) = tokio::sync::watch::channel(false);
    let network = HttpFixture::new(move |_| {
        Reply::Hold {
        prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n<feed xmlns=\"http://www.w3.org/2005/Atom\">".to_vec(),
        suffix: vec![],
        gate: gate.clone(),
    }
    });
    let origin = format!("http://owned-opds12-held.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds12RunFailureDisposition::RetryAt { not_before: 0 },
    );
    let http = source(&origin, network.address);
    std::thread::scope(|threads| {
        let owner = &f.owner;
        let source = &http;
        let work = threads.spawn(move || source.observe_opds12_run(owner, input));
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while network.requests().is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "owned OPDS 1.2 read readiness"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(network.active(), 1);
        assert!(http.observe_opds12_run(&f.owner, input).is_err());
        assert_eq!(network.requests().len(), 1);
        assert!(taviolo_runtime::persistence::StateAuthority::try_acquire(f.root.path()).is_err());
        block_on(async {
            let c = f.owner.client();
            assert!(
                c.reconcile_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    input.lease,
                    Opds12RunFailureDisposition::Fail
                )
                .await
                .is_err()
            );
            assert_eq!(
                c.cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
                    .await
                    .unwrap()
                    .state,
                JobState::Cancelling
            );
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
                .unwrap()
                .record;
            assert!(matches!(
                c.claim_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    next.id,
                    limits()
                )
                .await
                .unwrap(),
                Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::Capacity)
            ));
        });
        http.stop();
        let stopped = work.join().unwrap().unwrap_err();
        assert_eq!(stopped.record.unwrap().state, JobState::Cancelled);
    });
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
        assert!(
            c.inspect_opds12_document_head(
                f.scope.principal,
                f.scope.library,
                true,
                run.configuration.reference.source
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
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
