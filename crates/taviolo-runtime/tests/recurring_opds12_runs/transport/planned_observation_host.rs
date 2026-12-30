use super::*;
use taviolo_runtime::execution::source_observations::{
    ObservationEvent, PlannedObservationOutcome, SourceObservationContext, SourceObservationError,
};

#[test]
fn one_explicit_opds12_plan_observes_original_once_and_replays_complete_receipt_without_new_io() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-planned-opds12.test:{}",
        network.address.port()
    );
    let f = Fixture::new(IntervalCatchUp::All);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let configuration = runtime
        .block_on(f.owner.client().revise_opds12_source_configuration(
            f.scope.principal,
            f.scope.library,
            true,
            f.config.source,
            1,
            Opds12SourceConfigurationInput {
                document: SourceUri::from_owned(format!("{origin}/original")).unwrap(),
                limits: limits().opds,
            },
        ))
        .unwrap()
        .configuration
        .reference;
    let input = RecurringOpds12RunInput {
        configuration,
        ..f.input(100)
    };
    let http = source(&origin, network.address);
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    assert!(
        host.plan_and_observe_opds12(
            RecurringOpds12RunInput {
                observed_at: 99,
                ..input
            },
            limits(),
            Opds12RunFailureDisposition::Fail,
        )
        .unwrap()
        .is_none()
    );
    assert!(!host.is_halted());
    assert!(network.requests().is_empty());
    let first = host
        .plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    assert!(!first.plan.replayed);
    let original = first.plan.record.id;
    assert_eq!(first.plan.record.trigger.cycle.admitted, 0);
    let PlannedObservationOutcome::Attempted(ObservationEvent::Observed { run, observation }) =
        first.outcome.unwrap()
    else {
        panic!("the acknowledged original plan was not observed");
    };
    assert_eq!(run, original);
    assert_eq!(observation.run.id, original);
    assert_eq!(observation.run.state, JobState::Completed);
    assert_eq!(observation.run.attempts, 1);
    assert_eq!(observation.generation.get(), 1);
    let replay = host
        .plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    assert!(replay.plan.replayed);
    assert_eq!(replay.plan.record.id, original);
    let PlannedObservationOutcome::Replayed(retained) = replay.outcome.unwrap() else {
        panic!("the complete original receipt was not replayed");
    };
    assert_eq!(retained, observation);
    assert!(!host.is_halted());
    assert_eq!(network.requests().len(), 1);
    host.stop();
    drop(host);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
    let cold = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let restored = runtime
        .block_on(cold.client().inspect_recurring_opds12_run_observation(
            f.scope.principal,
            f.scope.library,
            true,
            original,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(restored, observation);
    block_on(cold.shutdown()).unwrap();
}

fn configured(uri: &str) -> (Fixture, RecurringOpds12RunInput) {
    let f = Fixture::new(IntervalCatchUp::All);
    let configuration = block_on(f.owner.client().revise_opds12_source_configuration(
        f.scope.principal,
        f.scope.library,
        true,
        f.config.source,
        1,
        Opds12SourceConfigurationInput {
            document: SourceUri::from_owned(uri.to_owned()).unwrap(),
            limits: limits().opds,
        },
    ))
    .unwrap()
    .configuration
    .reference;
    let input = RecurringOpds12RunInput {
        configuration,
        ..f.input(100)
    };
    (f, input)
}

#[test]
fn opds12_planned_selection_does_not_claim_an_earlier_ready_original() {
    use taviolo_runtime::persistence::acquisitions::IntervalSchedulePosition;
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-planned-selection.test:{}",
        network.address.port()
    );
    let (f, input) = configured(&format!("{origin}/original"));
    let earlier = block_on(f.owner.client().plan_next_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let http = source(&origin, network.address);
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let later = RecurringOpds12RunInput {
        observed_at: 160,
        previous: Some(IntervalSchedulePosition {
            reference: f.schedule.reference,
            tick: 0,
        }),
        ..input
    };
    let result = host
        .plan_and_observe_opds12(later, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    assert!(!result.plan.replayed);
    assert_ne!(result.plan.record.id, earlier);
    assert_eq!(result.plan.record.trigger.occurrence.tick, 1);
    let selected = result.plan.record.id;
    assert!(
        matches!(result.outcome.unwrap(), PlannedObservationOutcome::Attempted(ObservationEvent::Observed { run, observation }) if run == selected && observation.run.id == selected)
    );
    let untouched = runtime
        .block_on(f.owner.client().inspect_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            earlier,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(untouched.attempts, 0);
    assert_eq!(untouched.state, JobState::Ready { not_before: 100 });
    assert_eq!(network.requests().len(), 1);
    drop(host);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn opds12_cold_acknowledged_plan_resumes_its_original_before_observation() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-cold-planned.test:{}", network.address.port());
    let (f, input) = configured(&format!("{origin}/original"));
    let original = block_on(f.owner.client().plan_next_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap()
    .unwrap();
    let id = original.record.id;
    block_on(f.owner.shutdown()).unwrap();
    let cold = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let http = source(&origin, network.address);
    let mut host = SourceObservationContext::new(
        &cold,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let result = host
        .plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    assert!(result.plan.replayed);
    assert_eq!(result.plan.record.id, id);
    assert_eq!(
        result.plan.record.trigger.occurrence,
        original.record.trigger.occurrence
    );
    assert!(
        matches!(result.outcome.unwrap(), PlannedObservationOutcome::Attempted(ObservationEvent::Observed { run, observation }) if run == id && observation.run.attempts == 1 && observation.generation.get() == 1)
    );
    assert_eq!(network.requests().len(), 1);
    drop(host);
    http.shutdown().unwrap();
    network.close();
    block_on(cold.shutdown()).unwrap();
}

#[test]
fn opds12_acknowledged_plan_retains_stopped_failure_and_halt_prevents_another_occurrence() {
    let network = HttpFixture::new(|_| Reply::Raw(response(500, "", b"owned unavailable source")));
    let origin = format!(
        "http://owned-planned-failure.test:{}",
        network.address.port()
    );
    let (f, input) = configured(&format!("{origin}/original"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let http = source(&origin, network.address);
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let result = host
        .plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    let id = result.plan.record.id;
    assert!(!result.plan.replayed);
    let PlannedObservationOutcome::Attempted(ObservationEvent::ExecutionFailed { run, error }) =
        result.outcome.unwrap()
    else {
        panic!("failed source did not retain its acknowledged plan and exact failure");
    };
    assert_eq!(run, id);
    assert_eq!(error.record.unwrap().state, JobState::Failed);
    assert!(host.is_halted());
    let before = runtime
        .block_on(f.owner.client().inspect_interval_schedule(
            f.scope.principal,
            f.scope.library,
            true,
            f.schedule.reference,
        ))
        .unwrap();
    assert_eq!(
        host.plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail)
            .unwrap_err(),
        SourceObservationError::Halted
    );
    let after = runtime
        .block_on(f.owner.client().inspect_interval_schedule(
            f.scope.principal,
            f.scope.library,
            true,
            f.schedule.reference,
        ))
        .unwrap();
    assert_eq!(before, after);
    let record = runtime
        .block_on(f.owner.client().inspect_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            id,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(record.state, JobState::Failed);
    assert_eq!(record.attempts, 1);
    assert_eq!(record.trigger.cycle.admitted, 0);
    assert_eq!(network.requests().len(), 1);
    drop(host);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn opds12_fresh_bounds_refusal_keeps_acknowledged_plan_for_exact_explicit_recovery() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-planned-bounds.test:{}",
        network.address.port()
    );
    let (f, input) = configured(&format!("{origin}/original"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let http = source(&origin, network.address);
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let mut tighter = limits();
    tighter.opds = Opds12Limits::new(Opds12Bounds {
        bytes: 65535,
        entries: 64,
        depth: 16,
        text: 4096,
        links: 4,
        events: 4096,
        attributes: 32,
        namespaces: 128,
    })
    .unwrap();
    let refused = host
        .plan_and_observe_opds12(input, tighter, Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    let id = refused.plan.record.id;
    assert!(
        matches!(refused.outcome.unwrap(), PlannedObservationOutcome::Attempted(ObservationEvent::ClaimFailed { run, .. }) if run == id)
    );
    assert!(host.is_halted());
    assert!(network.requests().is_empty());
    let ready = runtime
        .block_on(f.owner.client().inspect_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            id,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(ready.attempts, 0);
    assert_eq!(ready.state, JobState::Ready { not_before: 100 });
    drop(host);
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let recovered = host
        .plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    assert!(recovered.plan.replayed);
    assert_eq!(recovered.plan.record.id, id);
    assert!(
        matches!(recovered.outcome.unwrap(), PlannedObservationOutcome::Attempted(ObservationEvent::Observed { run, .. }) if run == id)
    );
    assert_eq!(network.requests().len(), 1);
    drop(host);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn opds12_retry_prevalidation_and_current_grants_prevent_unacknowledged_new_work() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-planned-grants.test:{}",
        network.address.port()
    );
    let (f, input) = configured(&format!("{origin}/original"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let http = source(&origin, network.address);
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    assert_eq!(
        host.plan_and_observe_opds12(
            input,
            limits(),
            Opds12RunFailureDisposition::RetryAt { not_before: -1 }
        )
        .unwrap_err(),
        SourceObservationError::InvalidFailureDisposition
    );
    assert!(!host.is_halted());
    runtime
        .block_on(f.owner.client().revoke_local_grant(
            f.scope.principal,
            f.scope.library,
            Action::CreateJob,
        ))
        .unwrap();
    assert!(matches!(
        host.plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail),
        Err(SourceObservationError::Request(_))
    ));
    assert!(host.is_halted());
    assert!(network.requests().is_empty());
    runtime
        .block_on(f.owner.client().grant_local_action(
            f.scope.principal,
            f.scope.library,
            Action::CreateJob,
        ))
        .unwrap();
    assert_eq!(
        host.plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail)
            .unwrap_err(),
        SourceObservationError::Halted
    );
    drop(host);
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let fresh = host
        .plan_and_observe_opds12(input, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    assert!(!fresh.plan.replayed);
    assert!(matches!(
        fresh.outcome.unwrap(),
        PlannedObservationOutcome::Attempted(ObservationEvent::Observed { .. })
    ));
    assert_eq!(network.requests().len(), 1);
    drop(host);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn opds12_planned_capacity_deferral_retains_original_plan_without_retiring_live_ownership() {
    use taviolo_runtime::persistence::acquisitions::{
        IntervalSchedulePosition, Opds12RunDeferReason,
    };
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-planned-capacity.test:{}",
        network.address.port()
    );
    let (f, input) = configured(&format!("{origin}/original"));
    let first = block_on(f.owner.client().plan_next_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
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
        panic!("the first original claim was refused");
    };
    let lease = held.lease;
    drop(held);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let http = source(&origin, network.address);
    let mut host = SourceObservationContext::new(
        &f.owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let later = RecurringOpds12RunInput {
        observed_at: 160,
        previous: Some(IntervalSchedulePosition {
            reference: f.schedule.reference,
            tick: 0,
        }),
        ..input
    };
    let result = host
        .plan_and_observe_opds12(later, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    assert!(!result.plan.replayed);
    let second = result.plan.record.id;
    assert_ne!(second, first);
    assert!(
        matches!(result.outcome.unwrap(), PlannedObservationOutcome::Attempted(ObservationEvent::Deferred { run, reason: Opds12RunDeferReason::Capacity }) if run == second)
    );
    assert!(!host.is_halted());
    let replay = host
        .plan_and_observe_opds12(later, limits(), Opds12RunFailureDisposition::Fail)
        .unwrap()
        .unwrap();
    assert!(replay.plan.replayed);
    assert_eq!(replay.plan.record.id, second);
    assert!(
        matches!(replay.outcome.unwrap(), PlannedObservationOutcome::Attempted(ObservationEvent::Deferred { run, reason: Opds12RunDeferReason::Capacity }) if run == second)
    );
    assert!(!host.is_halted());
    let original = runtime
        .block_on(f.owner.client().inspect_recurring_opds12_run_lease(
            f.scope.principal,
            f.scope.library,
            true,
            first,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(original.lease, lease);
    let unclaimed = runtime
        .block_on(f.owner.client().inspect_recurring_opds12_run(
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
    drop(host);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
