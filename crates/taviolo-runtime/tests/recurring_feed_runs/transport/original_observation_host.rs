use super::*;
use taviolo_runtime::{
    execution::source_observations::{
        ObservationEvent, PlannedObservationOutcome, SourceObservationContext,
        SourceObservationError,
    },
    persistence::acquisitions::{FeedRunDeferReason, IntervalSchedulePosition, RecurringFeedRunId},
};

fn configured(uri: &str) -> (Fixture, RecurringFeedRunInput) {
    let f = Fixture::new(IntervalCatchUp::All);
    let configuration = block_on(f.owner.client().revise_feed_source_configuration(
        f.scope.principal,
        f.scope.library,
        true,
        f.config.source,
        1,
        FeedSourceConfigurationInput {
            document: SourceUri::from_owned(uri.to_owned()).unwrap(),
            limits: limits().feed,
        },
    ))
    .unwrap()
    .configuration
    .reference;
    let input = RecurringFeedRunInput {
        configuration,
        ..f.input(100)
    };
    (f, input)
}
fn next(f: &Fixture, input: RecurringFeedRunInput) -> RecurringFeedRunInput {
    RecurringFeedRunInput {
        previous: Some(IntervalSchedulePosition {
            reference: f.schedule.reference,
            tick: 0,
        }),
        observed_at: 160,
        ..input
    }
}

#[test]
fn original_id_feed_cold_resume_selects_only_its_run_and_replays_after_later_heads() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-original-feed.test:{}", network.address.port());
    let (f, input) = configured(&format!("{origin}/original"));
    let client = f.owner.client();
    let earlier = block_on(client.plan_next_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
    let selected = block_on(client.plan_next_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        next(&f, input),
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
    assert_ne!(selected, earlier);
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
        .observe_original_feed(selected, limits(), FeedRunFailureDisposition::Fail, |_| {
            DiscoveryEligibility::Undetermined
        })
        .unwrap()
        .unwrap();
    let PlannedObservationOutcome::Attempted(ObservationEvent::Observed { run, observation }) =
        result
    else {
        panic!("original selected run was not observed")
    };
    assert_eq!(run, selected);
    assert_eq!(observation.run.id, selected);
    assert_eq!(observation.run.configuration.reference, input.configuration);
    assert_eq!(observation.run.state, JobState::Completed);
    assert_eq!(observation.run.attempts, 1);
    assert_eq!(observation.run.trigger.cycle.admitted, 0);
    assert_eq!(network.requests().len(), 1);
    let untouched = runtime
        .block_on(cold.client().inspect_recurring_feed_run(
            f.scope.principal,
            f.scope.library,
            true,
            earlier,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(untouched.attempts, 0);
    assert_eq!(untouched.state, JobState::Ready { not_before: 100 });
    assert!(!host.is_halted());
    drop(host);
    runtime
        .block_on(cold.client().revise_feed_source_configuration(
            f.scope.principal,
            f.scope.library,
            true,
            f.config.source,
            2,
            FeedSourceConfigurationInput {
                document: SourceUri::from_owned(format!("{origin}/later-must-not-read")).unwrap(),
                limits: limits().feed,
            },
        ))
        .unwrap();
    block_on(cold.shutdown()).unwrap();
    let reopened = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let mut host = SourceObservationContext::new(
        &reopened,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let result = host
        .observe_original_feed(selected, limits(), FeedRunFailureDisposition::Fail, |_| {
            panic!("replayed receipt must not reevaluate entries")
        })
        .unwrap()
        .unwrap();
    let PlannedObservationOutcome::Replayed(retained) = result else {
        panic!("completed original receipt was not replayed")
    };
    assert_eq!(retained.run.id, selected);
    assert_eq!(retained.run.configuration.reference, input.configuration);
    assert!(!retained.run.configuration.current);
    assert_eq!(retained.generation, observation.generation);
    assert_eq!(retained.run.attempts, 1);
    assert_eq!(retained.run.trigger.cycle.admitted, 0);
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    assert!(!host.is_halted());
    drop(host);
    http.shutdown().unwrap();
    network.close();
    block_on(reopened.shutdown()).unwrap();
}

#[test]
fn original_id_feed_refuses_pending_stopped_invalid_retry_and_current_denial_without_claims() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-original-guards-feed.test:{}",
        network.address.port()
    );
    let (f, input) = configured(&format!("{origin}/original"));
    let client = f.owner.client();
    let selected = block_on(client.plan_next_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
    let pending = block_on(client.plan_next_recurring_feed_pending_drain(
        f.scope.principal,
        f.scope.library,
        true,
        next(&f, input),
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
    let missing = RecurringFeedRunId::from_u64(i64::MAX as u64).unwrap();
    assert!(
        host.observe_original_feed(
            missing,
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| panic!("refused or deferred run must not inspect entries")
        )
        .unwrap()
        .is_none()
    );
    assert!(!host.is_halted());
    assert_eq!(
        host.observe_original_feed(
            pending,
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| panic!("refused or deferred run must not inspect entries")
        )
        .unwrap_err(),
        SourceObservationError::InvalidMode
    );
    assert!(!host.is_halted());
    assert_eq!(
        host.observe_original_feed(
            selected,
            limits(),
            FeedRunFailureDisposition::RetryAt { not_before: -1 },
            |_| panic!("refused or deferred run must not inspect entries")
        )
        .unwrap_err(),
        SourceObservationError::InvalidFailureDisposition
    );
    assert!(!host.is_halted());
    host.stop();
    assert_eq!(
        host.observe_original_feed(
            selected,
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| panic!("refused or deferred run must not inspect entries")
        )
        .unwrap_err(),
        SourceObservationError::Halted
    );
    drop(host);
    runtime
        .block_on(client.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob))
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
    assert!(matches!(
        host.observe_original_feed(
            selected,
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| panic!("refused or deferred run must not inspect entries")
        ),
        Err(SourceObservationError::Request(_))
    ));
    assert!(host.is_halted());
    runtime
        .block_on(client.grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob))
        .unwrap();
    assert_eq!(
        host.observe_original_feed(
            selected,
            limits(),
            FeedRunFailureDisposition::Fail,
            |_| panic!("refused or deferred run must not inspect entries")
        )
        .unwrap_err(),
        SourceObservationError::Halted
    );
    drop(host);
    for id in [selected, pending] {
        let untouched = runtime
            .block_on(client.inspect_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                id,
            ))
            .unwrap()
            .unwrap();
        assert_eq!(untouched.attempts, 0);
        assert!(matches!(untouched.state, JobState::Ready { .. }));
    }
    assert!(network.requests().is_empty());
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn original_id_feed_capacity_deferral_retains_exact_run_and_existing_live_lease() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-original-capacity-feed.test:{}",
        network.address.port()
    );
    let (f, input) = configured(&format!("{origin}/original"));
    let client = f.owner.client();
    let first = block_on(client.plan_next_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
    let FeedRunClaimDecision::Claimed(held) = block_on(client.claim_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        first,
        limits(),
    ))
    .unwrap() else {
        panic!("first original claim missing")
    };
    let lease = held.lease;
    drop(held);
    let selected = block_on(client.plan_next_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        next(&f, input),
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
    for _ in 0..2 {
        let result = host
            .observe_original_feed(selected, limits(), FeedRunFailureDisposition::Fail, |_| {
                panic!("refused or deferred run must not inspect entries")
            })
            .unwrap()
            .unwrap();
        assert!(
            matches!(result, PlannedObservationOutcome::Attempted(ObservationEvent::Deferred { run, reason: FeedRunDeferReason::Capacity }) if run == selected)
        );
        assert!(!host.is_halted());
    }
    let original = runtime
        .block_on(client.inspect_recurring_feed_run_lease(
            f.scope.principal,
            f.scope.library,
            true,
            first,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(original.lease, lease);
    let untouched = runtime
        .block_on(client.inspect_recurring_feed_run(
            f.scope.principal,
            f.scope.library,
            true,
            selected,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(untouched.attempts, 0);
    assert_eq!(untouched.state, JobState::Ready { not_before: 160 });
    assert!(network.requests().is_empty());
    drop(host);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn native_owned_source_root_reuses_context_and_closes_before_cold_replay() {
    use taviolo_runtime::{
        configuration::BootstrapConfig, execution::native as native_root,
        persistence::StateAuthority,
    };
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-native-feed.test:{}", network.address.port());
    let address = network.address;
    let (f, input) = configured(&format!("{origin}/original"));
    let first = block_on(f.owner.client().plan_next_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
    let second = block_on(f.owner.client().plan_next_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        next(&f, input),
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
    block_on(f.owner.shutdown()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("operator.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "state_root": f.root.path(), "max_parallelism": 8,
        }))
        .unwrap(),
    )
    .unwrap();
    let config = BootstrapConfig::from_file(&path).unwrap();
    let observed =
        native_root::with_source_observations(&config, f.scope, source(&origin, address), |host| {
            let mut observed = Vec::new();
            for original in [first, second] {
                let Some(PlannedObservationOutcome::Attempted(ObservationEvent::Observed {
                    run,
                    observation,
                })) = host.observe_original_feed(
                    original,
                    limits(),
                    FeedRunFailureDisposition::Fail,
                    |_| DiscoveryEligibility::Undetermined,
                )?
                else {
                    panic!("selected original was not observed")
                };
                assert_eq!(run, original);
                observed.push(observation);
            }
            Ok(observed)
        })
        .unwrap();
    assert_eq!(observed.len(), 2);
    for (observation, original) in observed.iter().zip([first, second]) {
        assert_eq!(observation.run.id, original);
        assert_eq!(observation.run.configuration.reference, input.configuration);
        assert_eq!(observation.run.state, JobState::Completed);
        assert_eq!(observation.run.attempts, 1);
        assert_eq!(observation.run.trigger.cycle.admitted, 0);
    }
    assert_eq!(network.requests().len(), 2);
    // The returned receipt follows source shutdown and acknowledged store closure.
    drop(StateAuthority::try_acquire(f.root.path()).unwrap());
    network.close();
    let replay =
        native_root::with_source_observations(&config, f.scope, source(&origin, address), |host| {
            host.observe_original_feed(second, limits(), FeedRunFailureDisposition::Fail, |_| {
                panic!("completed original must not reevaluate eligibility")
            })
        })
        .unwrap()
        .unwrap();
    let PlannedObservationOutcome::Replayed(retained) = replay else {
        panic!("cold completed original must replay without a producer")
    };
    assert_eq!(retained.run.id, second);
    assert_eq!(retained.generation, observed[1].generation);
    assert_eq!(retained.run.attempts, 1);
    assert_eq!(retained.run.trigger.cycle.admitted, 0);
    drop(StateAuthority::try_acquire(f.root.path()).unwrap());
}

#[test]
fn native_owned_source_root_closes_after_typed_callback_error_without_losing_original_receipt() {
    use taviolo_runtime::{
        configuration::BootstrapConfig,
        execution::{native as native_root, native::NativeContentError},
        persistence::StateAuthority,
    };
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-native-error.test:{}", network.address.port());
    let (f, input) = configured(&format!("{origin}/original"));
    let selected = block_on(f.owner.client().plan_next_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        input,
    ))
    .unwrap()
    .unwrap()
    .record
    .id;
    block_on(f.owner.shutdown()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("operator.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "state_root": f.root.path(), "max_parallelism": 8,
        }))
        .unwrap(),
    )
    .unwrap();
    let config = BootstrapConfig::from_file(&path).unwrap();
    let failed: Result<(), _> = native_root::with_source_observations(
        &config,
        f.scope,
        source(&origin, network.address),
        |host| {
            let Some(PlannedObservationOutcome::Attempted(ObservationEvent::Observed {
                run,
                observation,
            })) = host.observe_original_feed(
                selected,
                limits(),
                FeedRunFailureDisposition::Fail,
                |_| DiscoveryEligibility::Undetermined,
            )?
            else {
                panic!("selected original must complete before typed callback error")
            };
            assert_eq!(run, selected);
            assert_eq!(observation.run.state, JobState::Completed);
            Err(SourceObservationError::Halted)
        },
    );
    assert_eq!(
        failed.unwrap_err(),
        NativeContentError::Observation(SourceObservationError::Halted)
    );
    assert_eq!(network.requests().len(), 1);
    drop(StateAuthority::try_acquire(f.root.path()).unwrap());
    network.close();
    let retained = native_root::inspect_recurring_feed_run_observation(&config, f.scope, selected)
        .unwrap()
        .unwrap();
    assert_eq!(retained.run.id, selected);
    assert_eq!(retained.run.attempts, 1);
    assert_eq!(retained.run.state, JobState::Completed);
    assert_eq!(retained.run.trigger.cycle.admitted, 0);
    drop(StateAuthority::try_acquire(f.root.path()).unwrap());
}
