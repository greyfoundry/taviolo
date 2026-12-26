use std::num::{NonZeroU32, NonZeroU128};
use taviolo_core::jobs::{AttemptKey, Job, JobState, StoppedOutcome, TransitionError};

fn job(id: u128, incarnation: u128, limit: u32, due: i64) -> Job {
    Job::new(
        NonZeroU128::new(id).unwrap(),
        NonZeroU128::new(incarnation).unwrap(),
        NonZeroU32::new(limit).unwrap(),
        due,
    )
    .unwrap()
}

#[test]
fn only_due_work_can_claim_and_invalid_time_does_not_mutate_it() {
    let mut work = job(1, 7, 2, 20);
    let initial = work.snapshot();
    assert_eq!(work.claim(-1), Err(TransitionError::InvalidTime));
    assert_eq!(work.claim(19), Err(TransitionError::NotDue));
    assert_eq!(work.snapshot(), initial);
    let key = work.claim(20).unwrap();
    assert_eq!(key.job.get(), 1);
    assert_eq!(key.incarnation.get(), 7);
    assert_eq!(key.generation.get(), 1);
    assert_eq!(work.snapshot().state, JobState::Running);
    let running = work.snapshot();
    assert_eq!(work.claim(21), Err(TransitionError::NotRunnable));
    assert_eq!(work.snapshot(), running);
    assert_eq!(
        Job::new(initial.id, initial.incarnation, initial.max_attempts, -1).unwrap_err(),
        TransitionError::InvalidTime
    );
}

#[test]
fn job_incarnation_and_generation_all_fence_observations() {
    let mut work = job(1, 7, 3, 0);
    let first = work.claim(0).unwrap();
    let foreign_job = job(2, 7, 3, 0).claim(0).unwrap();
    let foreign_incarnation = job(1, 8, 3, 0).claim(0).unwrap();
    for key in [foreign_job, foreign_incarnation] {
        let before = work.snapshot();
        assert_eq!(
            work.require_reconciliation(key),
            Err(TransitionError::StaleAttempt)
        );
        assert_eq!(
            work.record_stopped(key, StoppedOutcome::Completed),
            Err(TransitionError::StaleAttempt)
        );
        assert_eq!(work.snapshot(), before);
    }
    work.record_stopped(first, StoppedOutcome::RetrySafe { not_before: 10 })
        .unwrap();
    let second = work.claim(10).unwrap();
    assert_eq!(second.generation.get(), 2);
    let current = work.snapshot();
    assert_eq!(
        work.record_stopped(first, StoppedOutcome::Cancelled),
        Err(TransitionError::StaleAttempt)
    );
    assert_eq!(
        work.require_reconciliation(first),
        Err(TransitionError::StaleAttempt)
    );
    assert_eq!(work.snapshot(), current);
    assert_eq!(work.active_attempt(), Some(second));
}

#[test]
fn cancellation_is_a_request_until_the_current_effect_is_resolved() {
    let mut work = job(1, 7, 2, 0);
    let key = work.claim(0).unwrap();
    assert!(work.request_cancel());
    assert!(!work.request_cancel());
    assert_eq!(work.snapshot().state, JobState::Cancelling);
    assert_eq!(work.active_attempt(), Some(key));
    assert_eq!(work.claim(100), Err(TransitionError::NotRunnable));
    work.require_reconciliation(key).unwrap();
    assert_eq!(
        work.snapshot().state,
        JobState::Reconciling {
            cancel_requested: true
        }
    );
    assert!(!work.request_cancel());
    work.record_stopped(key, StoppedOutcome::Cancelled).unwrap();
    assert_eq!(work.snapshot().state, JobState::Cancelled);
    assert_eq!(work.active_attempt(), None);
    assert!(!work.request_cancel());
}

#[test]
fn definitive_completion_survives_both_orders_of_a_cancel_race() {
    for cancel_first in [false, true] {
        let mut work = job(1, 7, 2, 0);
        let key = work.claim(0).unwrap();
        if cancel_first {
            assert!(work.request_cancel());
        }
        work.record_stopped(key, StoppedOutcome::Completed).unwrap();
        assert!(!work.request_cancel());
        assert_eq!(work.snapshot().state, JobState::Completed);
        let completed = work.snapshot();
        assert_eq!(
            work.record_stopped(key, StoppedOutcome::Completed),
            Err(TransitionError::StaleAttempt)
        );
        assert_eq!(work.snapshot(), completed);
    }
}

#[test]
fn unknown_work_never_becomes_runnable_without_definitive_evidence() {
    let mut work = job(1, 7, 3, 0);
    let key = work.claim(0).unwrap();
    work.require_reconciliation(key).unwrap();
    assert_eq!(
        work.snapshot().state,
        JobState::Reconciling {
            cancel_requested: false
        }
    );
    work.require_reconciliation(key).unwrap();
    for clock in [0, 1, i64::MAX] {
        assert_eq!(work.claim(clock), Err(TransitionError::NotRunnable));
    }
    let mut rehydrated = Job::from_snapshot(work.snapshot()).unwrap();
    assert_eq!(
        rehydrated.claim(i64::MAX),
        Err(TransitionError::NotRunnable)
    );
    assert_eq!(rehydrated.active_attempt(), Some(key));
    assert!(rehydrated.request_cancel());
    assert_eq!(
        rehydrated.snapshot().state,
        JobState::Reconciling {
            cancel_requested: true
        }
    );
    rehydrated
        .record_stopped(key, StoppedOutcome::Completed)
        .unwrap();
    assert_eq!(rehydrated.snapshot().state, JobState::Completed);
}

#[test]
fn retry_due_and_consumed_budget_survive_snapshot_roundtrips() {
    let mut work = job(1, 7, 2, 0);
    let first = work.claim(0).unwrap();
    work.record_stopped(first, StoppedOutcome::RetrySafe { not_before: 100 })
        .unwrap();
    let mut work = Job::from_snapshot(work.snapshot()).unwrap();
    assert_eq!(work.snapshot().attempts, 1);
    assert_eq!(work.claim(0), Err(TransitionError::NotDue));
    let second = work.claim(100).unwrap();
    work.record_stopped(second, StoppedOutcome::RetrySafe { not_before: 200 })
        .unwrap();
    assert_eq!(work.snapshot().state, JobState::Failed);
    assert_eq!(work.snapshot().attempts, 2);
    let mut work = Job::from_snapshot(work.snapshot()).unwrap();
    assert_eq!(work.claim(i64::MAX), Err(TransitionError::NotRunnable));
    assert_eq!(work.snapshot().attempts, 2);
}

#[test]
fn the_last_generation_cannot_wrap_or_reset_the_budget() {
    let mut recorded = job(1, 7, u32::MAX, 0).snapshot();
    recorded.attempts = u32::MAX - 1;
    let mut work = Job::from_snapshot(recorded).unwrap();
    let last = work.claim(0).unwrap();
    assert_eq!(last.generation.get(), u32::MAX);
    work.record_stopped(last, StoppedOutcome::RetrySafe { not_before: 0 })
        .unwrap();
    assert_eq!(work.snapshot().state, JobState::Failed);
    assert_eq!(work.snapshot().attempts, u32::MAX);
    assert_eq!(work.claim(0), Err(TransitionError::NotRunnable));
}

#[test]
fn invalid_or_unsolicited_stop_outcomes_leave_active_work_unchanged() {
    let mut work = job(1, 7, 2, 0);
    let key = work.claim(0).unwrap();
    let running = work.snapshot();
    assert_eq!(
        work.record_stopped(key, StoppedOutcome::Cancelled),
        Err(TransitionError::InvalidTransition)
    );
    assert_eq!(
        work.record_stopped(key, StoppedOutcome::RetrySafe { not_before: -1 }),
        Err(TransitionError::InvalidTime)
    );
    assert_eq!(work.snapshot(), running);
    work.record_stopped(key, StoppedOutcome::Failed).unwrap();
    assert_eq!(work.snapshot().state, JobState::Failed);
}

#[test]
fn cancellation_before_dispatch_or_after_a_safe_stop_does_not_retry() {
    let mut queued = job(1, 7, 2, 0);
    assert!(queued.request_cancel());
    assert!(!queued.request_cancel());
    assert_eq!(queued.snapshot().state, JobState::Cancelled);
    assert_eq!(queued.snapshot().attempts, 0);
    assert_eq!(queued.claim(0), Err(TransitionError::NotRunnable));
    Job::from_snapshot(queued.snapshot()).unwrap();

    let mut active = job(2, 7, 2, 0);
    let key = active.claim(0).unwrap();
    active.request_cancel();
    active
        .record_stopped(key, StoppedOutcome::RetrySafe { not_before: 100 })
        .unwrap();
    assert_eq!(active.snapshot().state, JobState::Cancelled);
    assert_eq!(active.snapshot().attempts, 1);
    assert_eq!(active.claim(100), Err(TransitionError::NotRunnable));
}

#[test]
fn inconsistent_persisted_states_are_rejected() {
    let base = job(1, 7, 2, 0).snapshot();
    for state in [
        JobState::Running,
        JobState::Cancelling,
        JobState::Reconciling {
            cancel_requested: false,
        },
        JobState::Completed,
        JobState::Failed,
        JobState::Ready { not_before: -1 },
    ] {
        let mut invalid = base;
        invalid.state = state;
        assert_eq!(
            Job::from_snapshot(invalid).unwrap_err(),
            TransitionError::InvalidSnapshot
        );
    }
    for attempts in [2, 3, u32::MAX] {
        let mut invalid = base;
        invalid.attempts = attempts;
        assert_eq!(
            Job::from_snapshot(invalid).unwrap_err(),
            TransitionError::InvalidSnapshot
        );
    }
    let mut invalid = base;
    invalid.attempts = 3;
    invalid.state = JobState::Cancelled;
    assert_eq!(
        Job::from_snapshot(invalid).unwrap_err(),
        TransitionError::InvalidSnapshot
    );
}

#[test]
fn bounded_event_prefixes_preserve_budget_terminal_and_rejection_invariants() {
    // Exhaust all 8^5 five-event sequences; no random seed or external effects.
    for mut events in 0..8_u32.pow(5) {
        let mut work = job(1, 7, 2, 0);
        for _ in 0..5 {
            let before = work.snapshot();
            let key = work.active_attempt().unwrap_or(AttemptKey {
                job: before.id,
                incarnation: before.incarnation,
                generation: NonZeroU32::new(1).unwrap(),
            });
            let outcome = match events % 8 {
                0 => work.claim(0).map(|_| ()),
                1 => work.claim(100).map(|_| ()),
                2 => {
                    work.request_cancel();
                    Ok(())
                }
                3 => work.require_reconciliation(key),
                4 => work.record_stopped(key, StoppedOutcome::Completed),
                5 => work.record_stopped(key, StoppedOutcome::RetrySafe { not_before: 10 }),
                6 => work.record_stopped(key, StoppedOutcome::Cancelled),
                _ => work.record_stopped(key, StoppedOutcome::Failed),
            };
            events /= 8;
            let after = work.snapshot();
            if outcome.is_err() {
                assert_eq!(after, before, "rejected input changed state");
            }
            assert!(after.attempts >= before.attempts);
            assert!(after.attempts <= after.max_attempts.get());
            if matches!(
                before.state,
                JobState::Completed | JobState::Cancelled | JobState::Failed
            ) {
                assert_eq!(after, before, "terminal job changed");
            }
            assert_eq!(Job::from_snapshot(after).unwrap().snapshot(), after);
        }
    }
}
