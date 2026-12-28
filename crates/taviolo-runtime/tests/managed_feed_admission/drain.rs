use super::*;
use taviolo_runtime::{
    execution::recurring::{PendingFeedExecutionInput, PendingFeedRun},
    persistence::acquisitions::{PendingFeedClaimDecision, PendingFeedClaimLimits},
};

#[test]
fn empty_native_window_finishes_without_an_http_observation_and_releases_capacity() {
    let f = Setup::new("https://owned.example.test/unavailable-feed".into());
    let claim = block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                f.plan,
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let PendingFeedClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                PendingFeedClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("missing pending lease")
        };
        claim
    });
    let mut work = PendingFeedRun::begin(
        &f.owner,
        PendingFeedExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: claim.lease,
            on_failure: FeedRunFailureDisposition::Fail,
        },
    )
    .unwrap();
    let stopped = work.try_finish().unwrap().unwrap();
    assert_eq!(stopped.state, JobState::Completed);
    drop(work);
    block_on(async {
        let c = f.owner.client();
        let receipt = c
            .inspect_recurring_feed_pending_result(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(receipt.generation.get(), 1);
        assert_eq!(receipt.run.trigger.cycle.admitted, 0);
        assert!(receipt.run.trigger.cycle.closed);
        assert!(
            c.inspect_recurring_feed_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_recurring_feed_run_lease(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id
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
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
    });
}

fn pending_claim(
    f: &Setup,
    plan: RecurringFeedRunInput,
) -> taviolo_runtime::persistence::acquisitions::PendingFeedClaim {
    block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_feed_pending_drain(f.scope.principal, f.scope.library, true, plan)
            .await
            .unwrap()
            .unwrap()
            .record;
        let PendingFeedClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                PendingFeedClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("pending claim unavailable")
        };
        *claim
    })
}
fn execution_input(
    f: &Setup,
    claim: &taviolo_runtime::persistence::acquisitions::PendingFeedClaim,
) -> PendingFeedExecutionInput {
    PendingFeedExecutionInput {
        principal: f.scope.principal,
        library: f.scope.library,
        lease: claim.lease,
        on_failure: FeedRunFailureDisposition::Fail,
    }
}
pub(super) fn observe_six() -> (Setup, FeedRunObserved) {
    let feed = body("https://owned.example.test");
    let source = HttpFixture::new(move |_| Reply::Raw(response(200, "", &feed)));
    let origin = format!("http://owned-managed-feed.test:{}", source.address.port());
    let f = Setup::new(format!("{origin}/feed"));
    let observed = f.observe(&source, &origin);
    assert_eq!(source.requests().len(), 1);
    source.close();
    (f, observed)
}
pub(super) fn next_plan(f: &Setup, observed: &FeedRunObserved) -> RecurringFeedRunInput {
    let mut plan = f.plan;
    plan.previous = Some(
        taviolo_runtime::persistence::acquisitions::IntervalSchedulePosition {
            reference: plan.schedule,
            tick: observed.run.trigger.occurrence.tick,
        },
    );
    plan.observed_at = 160;
    plan
}
#[test]
fn queue_pressure_and_stopped_retry_preserve_unused_native_budget_and_original_charges() {
    let (f, observed) = observe_six();
    let plan = next_plan(&f, &observed);
    let claim = pending_claim(&f, plan);
    let mut input = execution_input(&f, &claim);
    input.on_failure = FeedRunFailureDisposition::RetryAt { not_before: 0 };
    let mut work = PendingFeedRun::begin(&f.owner, input).unwrap();
    assert!(work.try_finish().unwrap().is_none());
    let mut first = item(&observed, 0);
    first.cycle = claim.record.trigger.cycle.id;
    let mut tight = admission_limits();
    tight.max_pending = NonZeroU32::MIN;
    let admitted = work.admit(first, tight).unwrap();
    let mut second = item(&observed, 1);
    second.cycle = claim.record.trigger.cycle.id;
    assert!(matches!(
        work.admit(second, tight),
        Err(RequestError::Operation(AcquisitionError::Capacity))
    ));
    assert!(work.try_finish().unwrap().is_none());
    let stopped = work.stop().unwrap();
    assert_eq!(stopped.state, JobState::Ready { not_before: 0 });
    let retried = pending_claim(&f, plan);
    assert_eq!(retried.record.id, claim.record.id);
    assert_eq!(retried.record.attempts, 2);
    let mut work = PendingFeedRun::begin(&f.owner, execution_input(&f, &retried)).unwrap();
    let mut original = item(&observed, 0);
    original.cycle = retried.record.trigger.cycle.id;
    let replay = work.admit(original, tight).unwrap();
    assert!(replay.admission.replayed);
    assert_eq!(replay.admission.charge, admitted.admission.charge);
    for index in 1..4 {
        let mut next = item(&observed, index);
        next.cycle = retried.record.trigger.cycle.id;
        let admitted = work.admit(next, admission_limits()).unwrap();
        assert_eq!(admitted.admission.charge.ordinal.get(), (index + 1) as u32);
    }
    assert_eq!(
        work.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
}

#[test]
fn dropping_native_owner_records_only_the_original_negative_result() {
    let (f, observed) = observe_six();
    let claim = pending_claim(&f, next_plan(&f, &observed));
    let work = PendingFeedRun::begin(&f.owner, execution_input(&f, &claim)).unwrap();
    drop(work);
    let record = block_on(f.owner.client().inspect_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        claim.record.id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(record.state, JobState::Failed);
    assert!(
        block_on(f.owner.client().inspect_recurring_feed_run_lease(
            f.scope.principal,
            f.scope.library,
            true,
            claim.record.id
        ))
        .unwrap()
        .is_none()
    );
}

#[test]
fn cancellation_keeps_capacity_until_native_stop_and_cannot_acknowledge_completion() {
    let (f, observed) = observe_six();
    let claim = pending_claim(&f, next_plan(&f, &observed));
    let mut work = PendingFeedRun::begin(&f.owner, execution_input(&f, &claim)).unwrap();
    work.renew(NonZeroU16::new(600).unwrap()).unwrap();
    block_on(f.owner.client().cancel_recurring_feed_run(
        f.scope.principal,
        f.scope.library,
        true,
        claim.record.id,
    ))
    .unwrap();
    assert!(matches!(
        work.try_finish(),
        Err(RequestError::Operation(AcquisitionError::StaleAttempt))
    ));
    assert!(
        block_on(f.owner.client().inspect_recurring_feed_pending_lease(
            f.scope.principal,
            f.scope.library,
            true,
            claim.record.id
        ))
        .unwrap()
        .is_some()
    );
    assert!(matches!(
        taviolo_runtime::execution::recurring::reconcile_pending_feed_run(
            &f.owner,
            f.scope.principal,
            f.scope.library,
            claim.lease,
            FeedRunFailureDisposition::Fail
        ),
        Err(RequestError::Operation(AcquisitionError::StaleAttempt))
    ));
    assert_eq!(work.stop().unwrap().state, JobState::Cancelled);
    assert!(
        block_on(f.owner.client().inspect_recurring_feed_pending_lease(
            f.scope.principal,
            f.scope.library,
            true,
            claim.record.id
        ))
        .unwrap()
        .is_none()
    );
}
#[test]
fn prior_owner_pending_claim_requires_bounded_recovery_before_native_reconciliation() {
    let f = Setup::new("https://owned.example.test/unavailable-feed".into());
    let claim = pending_claim(&f, f.plan);
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f._root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let original = block_on(owner.client().inspect_recurring_feed_pending_lease(
        f.scope.principal,
        f.scope.library,
        true,
        claim.record.id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(original.lease, claim.lease);
    assert!(matches!(
        taviolo_runtime::execution::recurring::reconcile_pending_feed_run(
            &owner,
            f.scope.principal,
            f.scope.library,
            original.lease,
            FeedRunFailureDisposition::Fail
        ),
        Err(RequestError::Operation(AcquisitionError::StaleAttempt))
    ));
    let recovered = block_on(owner.client().recover_recurring_feed_runs(
        f.scope.principal,
        f.scope.library,
        true,
        NonZeroU8::new(8).unwrap(),
    ))
    .unwrap();
    assert_eq!(recovered.len(), 1);
    let stopped = taviolo_runtime::execution::recurring::reconcile_pending_feed_run(
        &owner,
        f.scope.principal,
        f.scope.library,
        original.lease,
        FeedRunFailureDisposition::Fail,
    )
    .unwrap();
    assert_eq!(stopped.state, JobState::Failed);
    assert_eq!(
        taviolo_runtime::execution::recurring::reconcile_pending_feed_run(
            &owner,
            f.scope.principal,
            f.scope.library,
            original.lease,
            FeedRunFailureDisposition::Fail
        )
        .unwrap(),
        stopped
    );
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn one_native_pending_window_preserves_both_compiled_feed_formats_and_original_pages() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let requests = Arc::new(AtomicUsize::new(0));
    let received = requests.clone();
    let rss = body("https://owned.example.test");
    let atom=br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>urn:owned:mixed-atom</id><link rel="enclosure" href="https://owned.example.test/atom-media"/></entry></feed>"#;
    let source = HttpFixture::new(move |_| {
        let index = received.fetch_add(1, Ordering::SeqCst);
        Reply::Raw(response(200, "", if index == 0 { &rss } else { atom }))
    });
    let origin = format!("http://owned-managed-feed.test:{}", source.address.port());
    let mut f = Setup::new(format!("{origin}/feed"));
    let rss = f.observe(&source, &origin);
    block_on(async {
        for index in 0..4 {
            f.owner
                .client()
                .admit_recurring_feed_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    rss.run.id,
                    item(&rss, index),
                    admission_limits(),
                )
                .await
                .unwrap();
        }
    });
    f.plan = next_plan(&f, &rss);
    let atom = f.observe(&source, &origin);
    assert_eq!(atom.page.adapter.expose_tag(), "atom1/v1");
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    source.close();
    let mut plan = next_plan(&f, &atom);
    plan.observed_at = 220;
    let claim = pending_claim(&f, plan);
    let mut work = PendingFeedRun::begin(&f.owner, execution_input(&f, &claim)).unwrap();
    for (original, index) in [(&rss, 4), (&rss, 5), (&atom, 0)] {
        let mut input = item(original, index);
        input.request_key =
            AcquisitionKey::parse(&format!("mixed-page-{}-{index}", original.run.id.get()))
                .unwrap();
        input.cycle = claim.record.trigger.cycle.id;
        let admitted = work.admit(input, admission_limits()).unwrap();
        assert_eq!(
            admitted.representation.observation.page,
            original.page.page.reference
        );
    }
    assert_eq!(
        work.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
}

#[test]
fn current_grant_revocation_stops_new_pending_effects_but_not_the_owned_negative_boundary() {
    let (f, observed) = observe_six();
    let claim = pending_claim(&f, next_plan(&f, &observed));
    let mut work = PendingFeedRun::begin(&f.owner, execution_input(&f, &claim)).unwrap();
    let mut first = item(&observed, 0);
    first.cycle = claim.record.trigger.cycle.id;
    let original = work.admit(first, admission_limits()).unwrap();
    block_on(f.owner.client().revoke_local_grant(
        f.scope.principal,
        f.scope.library,
        Action::CreateJob,
    ))
    .unwrap();
    let mut next = item(&observed, 1);
    next.cycle = claim.record.trigger.cycle.id;
    assert!(matches!(
        work.admit(next, admission_limits()),
        Err(RequestError::Operation(AcquisitionError::Denied))
    ));
    assert!(matches!(
        work.try_finish(),
        Err(RequestError::Operation(AcquisitionError::Denied))
    ));
    assert!(matches!(
        work.renew(NonZeroU16::new(600).unwrap()),
        Err(RequestError::Operation(AcquisitionError::Denied))
    ));
    assert_eq!(work.stop().unwrap().state, JobState::Failed);
    drop(work);
    block_on(f.owner.client().grant_local_action(
        f.scope.principal,
        f.scope.library,
        Action::CreateJob,
    ))
    .unwrap();
    block_on(async {
        let c = f.owner.client();
        let current = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, claim.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.trigger.cycle.admitted, 1);
        assert_eq!(current.attempts, 1);
        assert!(
            c.inspect_recurring_feed_pending_result(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        let candidate = c
            .inspect_recurring_candidate(
                f.scope.principal,
                f.scope.library,
                true,
                original.admission.charge.interest,
                original.admission.charge.item,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(candidate.admission, Some(original.admission.charge));
        assert_eq!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            1
        );
    });
}

#[test]
fn native_pending_window_does_not_expand_when_a_later_source_run_adds_candidates() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let requests = Arc::new(AtomicUsize::new(0));
    let received = requests.clone();
    let rss = body("https://owned.example.test");
    let later=br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>urn:owned:after-pending-window</id><link rel="enclosure" href="https://owned.example.test/later-media"/></entry></feed>"#;
    let source = HttpFixture::new(move |_| {
        let index = received.fetch_add(1, Ordering::SeqCst);
        Reply::Raw(response(200, "", if index == 0 { &rss } else { later }))
    });
    let origin = format!("http://owned-managed-feed.test:{}", source.address.port());
    let mut f = Setup::new(format!("{origin}/feed"));
    let first = f.observe(&source, &origin);
    block_on(async {
        for index in 0..4 {
            f.owner
                .client()
                .admit_recurring_feed_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    first.run.id,
                    item(&first, index),
                    admission_limits(),
                )
                .await
                .unwrap();
        }
    });
    let claim = pending_claim(&f, next_plan(&f, &first));
    let mut work = PendingFeedRun::begin(&f.owner, execution_input(&f, &claim)).unwrap();
    f.plan.previous = Some(
        taviolo_runtime::persistence::acquisitions::IntervalSchedulePosition {
            reference: f.plan.schedule,
            tick: 1,
        },
    );
    f.plan.observed_at = 220;
    let later = f.observe_with_limits(
        &source,
        &origin,
        FeedRunClaimLimits {
            max_active: NonZeroU16::new(2).unwrap(),
            ..limits()
        },
    );
    assert_eq!(later.page.page.observations.len(), 1);
    source.close();
    for index in 4..6 {
        let mut input = item(&first, index);
        input.cycle = claim.record.trigger.cycle.id;
        work.admit(input, admission_limits()).unwrap();
    }
    assert_eq!(
        work.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(work);
    block_on(async {
        let c = f.owner.client();
        let receipt = c
            .inspect_recurring_feed_pending_result(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(receipt.run.trigger.cycle.admitted, 2);
        assert_eq!(receipt.run.trigger.cycle.item_limit.get(), 4);
        let pending = c
            .inspect_recurring_pending(
                f.scope.principal,
                f.scope.library,
                true,
                first.run.policy.interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 1);
    });
    assert_eq!(requests.load(Ordering::SeqCst), 2);
}

#[test]
fn completed_pending_result_replays_only_its_original_full_intent_after_later_configuration() {
    let (f, observed) = observe_six();
    let claim = pending_claim(&f, next_plan(&f, &observed));
    let mut work = PendingFeedRun::begin(&f.owner, execution_input(&f, &claim)).unwrap();
    let mut charges = Vec::new();
    for index in 0..4 {
        let mut input = item(&observed, index);
        input.cycle = claim.record.trigger.cycle.id;
        charges.push(
            work.admit(input, admission_limits())
                .unwrap()
                .admission
                .charge,
        );
    }
    assert_eq!(
        work.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(work);
    block_on(async {
        let c = f.owner.client();
        let original = |index| {
            let mut input = item(&observed, index);
            input.cycle = claim.record.trigger.cycle.id;
            input
        };
        let replay = c
            .admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id,
                original(0),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, charges[0]);
        c.revise_feed_source_configuration(
            f.scope.principal,
            f.scope.library,
            true,
            f.plan.configuration.source,
            1,
            FeedSourceConfigurationInput {
                document: SourceUri::from_owned(
                    "https://owned.example.test/later-unfetched-feed".into(),
                )
                .unwrap(),
                limits: limits().feed,
            },
        )
        .await
        .unwrap();
        let replay = c
            .admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id,
                original(1),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, charges[1]);
        let mut changed = original(0);
        changed.max_bytes += 1;
        assert!(matches!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id,
                changed,
                admission_limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Conflict))
        ));
        assert!(matches!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id,
                original(4),
                admission_limits()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringCandidateUnavailable
            ))
        ));
        assert!(matches!(
            c.admit_recurring_source_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                original(0),
                admission_limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::FeedRunInterface))
        ));
        let result = c
            .inspect_recurring_feed_pending_result(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.run.trigger.cycle.admitted, 4);
        assert!(result.run.trigger.cycle.closed);
        assert_eq!(result.generation.get(), 1);
        assert!(!result.run.configuration.current);
        assert_eq!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            4
        );
    });
}
