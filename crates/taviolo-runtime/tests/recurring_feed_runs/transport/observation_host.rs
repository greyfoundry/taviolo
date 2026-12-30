use super::*;
use taviolo_runtime::{
    execution::source_observations::{
        ObservationEvent, SourceObservationContext, SourceObservationError,
    },
    persistence::acquisitions::{FeedRunMode, FeedRunReadyQuery},
};

#[test]
fn one_reusable_context_observes_original_due_feed_once_then_stops_admission_without_new_work() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-observation-host.test:{}",
        network.address.port()
    );
    let (f, run) = prepare_plan(&format!("{origin}/original.xml"));
    let http = source(&origin, network.address);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let query = FeedRunReadyQuery {
        source: f.config.source,
        mode: FeedRunMode::Observe,
        due_at: 100,
        after: None,
        limit: NonZeroU8::MIN,
    };
    let page = host
        .observe_feed_page(query, limits(), FeedRunFailureDisposition::Fail, |_| {
            DiscoveryEligibility::Undetermined
        })
        .unwrap();
    assert!(page.halted.is_none());
    assert!(page.next.is_none());
    assert_eq!(page.events.len(), 1);
    let ObservationEvent::Observed {
        run: actual,
        observation,
    } = &page.events[0]
    else {
        panic!("the original due feed did not produce its joined observation");
    };
    assert_eq!(*actual, run);
    assert_eq!(observation.run.id, run);
    assert_eq!(observation.run.state, JobState::Completed);
    assert_eq!(observation.generation.get(), 1);
    assert_eq!(observation.run.trigger.cycle.admitted, 0);
    let expected = (*observation).clone();
    let empty = host
        .observe_feed_page(query, limits(), FeedRunFailureDisposition::Fail, |_| {
            DiscoveryEligibility::Undetermined
        })
        .unwrap();
    assert!(empty.events.is_empty() && empty.next.is_none() && empty.halted.is_none());
    assert!(!host.is_halted());
    host.stop();
    assert!(host.is_halted());
    assert_eq!(
        host.observe_feed_page(query, limits(), FeedRunFailureDisposition::Fail, |_| {
            DiscoveryEligibility::Undetermined
        })
        .unwrap_err(),
        SourceObservationError::Halted
    );
    drop(host);
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
    let cold = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let restored = block_on(cold.client().inspect_recurring_feed_run_observation(
        f.scope.principal,
        f.scope.library,
        true,
        run,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(restored, expected);
    eprintln!("cold feed observation receipt verified");
    block_on(cold.shutdown()).unwrap();
}

fn second_ready(
    f: &Fixture,
    first: taviolo_runtime::persistence::acquisitions::RecurringFeedRunId,
) -> taviolo_runtime::persistence::acquisitions::RecurringFeedRunId {
    block_on(async {
        let c = f.owner.client();
        let original = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, first)
            .await
            .unwrap()
            .unwrap();
        c.plan_next_recurring_feed_run(
            f.scope.principal,
            f.scope.library,
            true,
            RecurringFeedRunInput {
                previous: Some(
                    taviolo_runtime::persistence::acquisitions::IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: 0,
                    },
                ),
                configuration: original.configuration.reference,
                ..f.input(160)
            },
        )
        .await
        .unwrap()
        .unwrap()
        .record
        .id
    })
}
fn query(f: &Fixture, limit: u8) -> FeedRunReadyQuery {
    FeedRunReadyQuery {
        source: f.config.source,
        mode: FeedRunMode::Observe,
        due_at: 200,
        after: None,
        limit: NonZeroU8::new(limit).unwrap(),
    }
}

#[test]
fn bounded_original_pages_reuse_the_same_context_and_native_positions_without_skipping_the_second_run()
 {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-pages.test:{}", network.address.port());
    let (f, first) = prepare_plan(&format!("{origin}/original"));
    let second = second_ready(&f, first);
    let http = source(&origin, network.address);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let q = query(&f, 1);
    let first_page = host
        .observe_feed_page(q, limits(), FeedRunFailureDisposition::Fail, |_| {
            DiscoveryEligibility::Undetermined
        })
        .unwrap();
    assert!(first_page.halted.is_none());
    assert_eq!(first_page.events.len(), 1);
    assert!(
        matches!(&first_page.events[0], ObservationEvent::Observed { run, .. } if *run == first)
    );
    let cursor = first_page.next.unwrap();
    assert_eq!(cursor.run(), first);
    assert_eq!(cursor.not_before(), 100);
    let second_page = host
        .observe_feed_page(
            FeedRunReadyQuery {
                after: Some(cursor),
                ..q
            },
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| DiscoveryEligibility::Undetermined,
        )
        .unwrap();
    assert!(second_page.halted.is_none() && second_page.next.is_none());
    assert_eq!(second_page.events.len(), 1);
    assert!(
        matches!(&second_page.events[0], ObservationEvent::Observed { run, observation }
        if *run == second && observation.run.id == second && observation.run.state == JobState::Completed)
    );
    assert!(!host.is_halted());
    drop(host);
    assert_eq!(network.requests().len(), 2);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn negative_retry_and_pending_mode_are_rejected_before_claim_and_current_grant_loss_halts_without_io()
 {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-preclaim.test:{}", network.address.port());
    let (f, run) = prepare_plan(&format!("{origin}/original"));
    let http = source(&origin, network.address);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let q = query(&f, 1);
    assert_eq!(
        host.observe_feed_page(
            FeedRunReadyQuery {
                mode: FeedRunMode::PendingDrain,
                ..q
            },
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| DiscoveryEligibility::Undetermined
        )
        .unwrap_err(),
        SourceObservationError::InvalidMode
    );
    assert_eq!(
        host.observe_feed_page(
            q,
            limits(),
            FeedRunFailureDisposition::RetryAt { not_before: -1 },
            |_| DiscoveryEligibility::Undetermined
        )
        .unwrap_err(),
        SourceObservationError::InvalidFailureDisposition
    );
    assert!(!host.is_halted());
    block_on(f.owner.client().revoke_local_grant(
        f.scope.principal,
        f.scope.library,
        Action::CreateJob,
    ))
    .unwrap();
    assert!(matches!(
        host.observe_feed_page(q, limits(), FeedRunFailureDisposition::Fail, |_| {
            DiscoveryEligibility::Undetermined
        }),
        Err(SourceObservationError::Request(_))
    ));
    assert!(host.is_halted());
    drop(host);
    block_on(f.owner.client().grant_local_action(
        f.scope.principal,
        f.scope.library,
        Action::CreateJob,
    ))
    .unwrap();
    let unchanged = block_on(f.owner.client().inspect_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        run,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(unchanged.state, JobState::Ready { not_before: 100 });
    assert_eq!(unchanged.attempts, 0);
    assert!(network.requests().is_empty());
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn definitive_first_read_failure_returns_partial_outcome_and_halts_without_advancing_or_claiming_the_next_run()
 {
    let network = HttpFixture::new(|_| Reply::Raw(response(500, "", b"owned source unavailable")));
    let origin = format!("http://owned-partial.test:{}", network.address.port());
    let (f, first) = prepare_plan(&format!("{origin}/original"));
    let second = second_ready(&f, first);
    let http = source(&origin, network.address);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let q = query(&f, 2);
    let report = host
        .observe_feed_page(
            q,
            limits(),
            FeedRunFailureDisposition::RetryAt { not_before: 0 },
            |_| DiscoveryEligibility::Undetermined,
        )
        .unwrap();
    assert_eq!(
        report.halted,
        Some(taviolo_runtime::execution::source_observations::ObservationHalt::ExecutionFailed)
    );
    assert!(report.next.is_none());
    assert_eq!(report.events.len(), 1);
    let ObservationEvent::ExecutionFailed { run, error } = &report.events[0] else {
        panic!("original stopped failure missing")
    };
    assert_eq!(*run, first);
    let stopped = error.record.as_ref().unwrap();
    assert_eq!(stopped.state, JobState::Ready { not_before: 0 });
    assert_eq!(stopped.attempts, 1);
    assert!(host.is_halted());
    assert_eq!(
        host.observe_feed_page(q, limits(), FeedRunFailureDisposition::Fail, |_| {
            DiscoveryEligibility::Undetermined
        })
        .unwrap_err(),
        SourceObservationError::Halted
    );
    drop(host);
    let untouched = block_on(f.owner.client().inspect_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        second,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(untouched.state, JobState::Ready { not_before: 160 });
    assert_eq!(untouched.attempts, 0);
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn capacity_deferral_is_an_original_typed_outcome_and_never_dispatches_or_retires_an_existing_claim()
 {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-capacity.test:{}", network.address.port());
    let (f, first) = prepare_plan(&format!("{origin}/original"));
    let second = second_ready(&f, first);
    let FeedRunClaimDecision::Claimed(held) = block_on(f.owner.client().claim_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        first,
        limits(),
    ))
    .unwrap() else {
        panic!("original claim missing")
    };
    let lease = held.lease;
    drop(held);
    let http = source(&origin, network.address);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let report = host
        .observe_feed_page(
            query(&f, 2),
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| DiscoveryEligibility::Undetermined,
        )
        .unwrap();
    assert!(report.halted.is_none() && report.next.is_none());
    assert_eq!(report.events.len(), 1);
    assert!(
        matches!(&report.events[0], ObservationEvent::Deferred { run, reason }
        if *run == second && *reason == taviolo_runtime::persistence::acquisitions::FeedRunDeferReason::Capacity)
    );
    assert!(!host.is_halted());
    drop(host);
    let original = block_on(f.owner.client().inspect_recurring_feed_run_lease(
        f.scope.principal,
        f.scope.library,
        true,
        first,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(original.lease, lease);
    let unclaimed = block_on(f.owner.client().inspect_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        second,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(unclaimed.attempts, 0);
    assert_eq!(unclaimed.state, JobState::Ready { not_before: 160 });
    assert!(network.requests().is_empty());
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn disabled_current_intent_is_visible_metadata_but_the_original_claim_fails_and_halts_without_a_request()
 {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-disabled.test:{}", network.address.port());
    let (f, first) = prepare_plan(&format!("{origin}/original"));
    let second = second_ready(&f, first);
    block_on(f.owner.client().revise_recurring_interest(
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
    ))
    .unwrap();
    let http = source(&origin, network.address);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let report = host
        .observe_feed_page(
            query(&f, 2),
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| DiscoveryEligibility::Undetermined,
        )
        .unwrap();
    assert_eq!(
        report.halted,
        Some(taviolo_runtime::execution::source_observations::ObservationHalt::ClaimFailed)
    );
    assert!(report.next.is_none());
    assert_eq!(report.events.len(), 1);
    assert!(
        matches!(&report.events[0], ObservationEvent::ClaimFailed { run, .. } if *run == first)
    );
    assert!(host.is_halted());
    drop(host);
    for id in [first, second] {
        let original = block_on(f.owner.client().inspect_recurring_feed_run(
            f.scope.principal,
            f.scope.library,
            true,
            id,
        ))
        .unwrap()
        .unwrap();
        assert_eq!(original.attempts, 0);
        assert!(matches!(original.state, JobState::Ready { .. }));
    }
    assert!(network.requests().is_empty());
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn callback_unwind_keeps_the_context_stopped_and_never_turns_an_unfinished_original_into_success() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-unwind.test:{}", network.address.port());
    let (f, run) = prepare_plan(&format!("{origin}/original"));
    let http = source(&origin, network.address);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let q = query(&f, 1);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        host.observe_feed_page(q, limits(), FeedRunFailureDisposition::Fail, |_| {
            panic!("owned eligibility callback stopped")
        })
    }));
    assert!(unwound.is_err());
    assert!(host.is_halted());
    assert_eq!(
        host.observe_feed_page(q, limits(), FeedRunFailureDisposition::Fail, |_| {
            DiscoveryEligibility::Undetermined
        })
        .unwrap_err(),
        SourceObservationError::Halted
    );
    drop(host);
    let original = block_on(f.owner.client().inspect_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        run,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(original.attempts, 1);
    assert_ne!(original.state, JobState::Completed);
    assert!(
        block_on(f.owner.client().inspect_recurring_feed_run_observation(
            f.scope.principal,
            f.scope.library,
            true,
            run
        ))
        .unwrap()
        .is_none()
    );
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn nested_runtime_context_is_refused_before_claim_and_does_not_poison_later_native_use() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-native-context.test:{}",
        network.address.port()
    );
    let (f, run) = prepare_plan(&format!("{origin}/original"));
    let http = source(&origin, network.address);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    {
        let entered = runtime.enter();
        assert_eq!(
            SourceObservationContext::new(
                &f.owner,
                &http,
                &runtime,
                f.scope.principal,
                f.scope.library,
                true
            )
            .unwrap_err(),
            SourceObservationError::InvalidContext
        );
        assert_eq!(
            host.observe_feed_page(
                query(&f, 1),
                limits(),
                FeedRunFailureDisposition::Fail,
                |_| DiscoveryEligibility::Undetermined
            )
            .unwrap_err(),
            SourceObservationError::InvalidContext
        );
        drop(entered);
    }
    assert!(!host.is_halted());
    let original = block_on(f.owner.client().inspect_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        run,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(original.attempts, 0);
    assert!(network.requests().is_empty());
    let page = host
        .observe_feed_page(
            query(&f, 1),
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| DiscoveryEligibility::Undetermined,
        )
        .unwrap();
    assert!(
        matches!(&page.events[0], ObservationEvent::Observed { run: actual, .. } if *actual == run)
    );
    drop(host);
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
