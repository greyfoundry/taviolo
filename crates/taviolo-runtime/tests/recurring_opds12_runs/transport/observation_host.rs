use super::*;
use taviolo_runtime::{
    execution::source_observations::{
        ObservationEvent, SourceObservationContext, SourceObservationError,
    },
    persistence::acquisitions::{Opds12RunMode, Opds12RunReadyQuery},
};

fn ready_original(
    uri: &str,
) -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringOpds12RunId,
) {
    let f = Fixture::new(IntervalCatchUp::All);
    let run = block_on(async {
        let c = f.owner.client();
        let configuration = c
            .revise_opds12_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                1,
                Opds12SourceConfigurationInput {
                    document: SourceUri::from_owned(uri.to_owned()).unwrap(),
                    limits: limits().opds,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        c.plan_next_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            RecurringOpds12RunInput {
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
    (f, run)
}

#[test]
fn one_reusable_context_observes_original_due_opds12_once_then_stops_admission_without_new_work() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-opds12-host.test:{}", network.address.port());
    let (f, run) = ready_original(&format!("{origin}/original"));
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
    let query = Opds12RunReadyQuery {
        source: f.config.source,
        mode: Opds12RunMode::Observe,
        due_at: 100,
        after: None,
        limit: NonZeroU8::MIN,
    };
    let page = host
        .observe_opds12_page(query, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap();
    assert!(page.halted.is_none() && page.next.is_none());
    assert_eq!(page.events.len(), 1);
    let ObservationEvent::Observed {
        run: actual,
        observation,
    } = &page.events[0]
    else {
        panic!("the original due source did not produce its joined observation");
    };
    assert_eq!(*actual, run);
    assert_eq!(observation.run.id, run);
    assert_eq!(observation.run.state, JobState::Completed);
    assert_eq!(observation.generation.get(), 1);
    assert_eq!(observation.run.trigger.cycle.admitted, 0);
    let expected = (*observation).clone();
    let empty = host
        .observe_opds12_page(query, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap();
    assert!(empty.events.is_empty() && empty.next.is_none() && empty.halted.is_none());
    assert!(!host.is_halted());
    host.stop();
    assert!(host.is_halted());
    assert_eq!(
        host.observe_opds12_page(query, limits(), Opds12RunFailureDisposition::Fail)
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
    let restored = block_on(cold.client().inspect_recurring_opds12_run_observation(
        f.scope.principal,
        f.scope.library,
        true,
        run,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(restored, expected);
    eprintln!("cold opds12 observation receipt verified");
    block_on(cold.shutdown()).unwrap();
}

fn second_ready(
    f: &Fixture,
    first: taviolo_runtime::persistence::acquisitions::RecurringOpds12RunId,
) -> taviolo_runtime::persistence::acquisitions::RecurringOpds12RunId {
    block_on(async {
        let c = f.owner.client();
        let original = c
            .inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, first)
            .await
            .unwrap()
            .unwrap();
        c.plan_next_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            RecurringOpds12RunInput {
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
fn query(f: &Fixture, limit: u8) -> Opds12RunReadyQuery {
    Opds12RunReadyQuery {
        source: f.config.source,
        mode: Opds12RunMode::Observe,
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
    let (f, first) = ready_original(&format!("{origin}/original"));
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
        .observe_opds12_page(q, limits(), Opds12RunFailureDisposition::Fail)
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
        .observe_opds12_page(
            Opds12RunReadyQuery {
                after: Some(cursor),
                ..q
            },
            limits(),
            Opds12RunFailureDisposition::Fail,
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
    let (f, run) = ready_original(&format!("{origin}/original"));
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
        host.observe_opds12_page(
            Opds12RunReadyQuery {
                mode: Opds12RunMode::PendingDrain,
                ..q
            },
            limits(),
            Opds12RunFailureDisposition::Fail
        )
        .unwrap_err(),
        SourceObservationError::InvalidMode
    );
    assert_eq!(
        host.observe_opds12_page(
            q,
            limits(),
            Opds12RunFailureDisposition::RetryAt { not_before: -1 }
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
        host.observe_opds12_page(q, limits(), Opds12RunFailureDisposition::Fail),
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
    let unchanged = block_on(f.owner.client().inspect_recurring_opds12_run(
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
    let (f, first) = ready_original(&format!("{origin}/original"));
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
        .observe_opds12_page(
            q,
            limits(),
            Opds12RunFailureDisposition::RetryAt { not_before: 0 },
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
        host.observe_opds12_page(q, limits(), Opds12RunFailureDisposition::Fail)
            .unwrap_err(),
        SourceObservationError::Halted
    );
    drop(host);
    let untouched = block_on(f.owner.client().inspect_recurring_opds12_run(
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
    let (f, first) = ready_original(&format!("{origin}/original"));
    let second = second_ready(&f, first);
    let Opds12RunClaimDecision::Claimed(held) =
        block_on(f.owner.client().claim_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            first,
            limits(),
        ))
        .unwrap()
    else {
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
        .observe_opds12_page(query(&f, 2), limits(), Opds12RunFailureDisposition::Fail)
        .unwrap();
    assert!(report.halted.is_none() && report.next.is_none());
    assert_eq!(report.events.len(), 1);
    assert!(
        matches!(&report.events[0], ObservationEvent::Deferred { run, reason }
        if *run == second && *reason == taviolo_runtime::persistence::acquisitions::Opds12RunDeferReason::Capacity)
    );
    assert!(!host.is_halted());
    drop(host);
    let original = block_on(f.owner.client().inspect_recurring_opds12_run_lease(
        f.scope.principal,
        f.scope.library,
        true,
        first,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(original.lease, lease);
    let unclaimed = block_on(f.owner.client().inspect_recurring_opds12_run(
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
    let (f, first) = ready_original(&format!("{origin}/original"));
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
        .observe_opds12_page(query(&f, 2), limits(), Opds12RunFailureDisposition::Fail)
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
        let original = block_on(f.owner.client().inspect_recurring_opds12_run(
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
