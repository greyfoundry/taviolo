use super::*;
use taviolo_runtime::persistence::acquisitions::FeedRunMode;

#[test]
fn native_pending_and_observe_claims_share_capacity_and_cancellation_does_not_release_it() {
    use taviolo_runtime::persistence::acquisitions::{
        FeedRunDeferReason, IntervalSchedulePosition, PendingFeedClaimDecision,
        PendingFeedClaimLimits,
    };
    let f = Setup::new("https://owned-shared-run-capacity.test/feed".into());
    let (pending, observe) = block_on(async {
        let c = f.owner.client();
        let pending = c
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
        let observe = c
            .plan_next_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringFeedRunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.plan.schedule,
                        tick: 0,
                    }),
                    observed_at: 160,
                    ..f.plan
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        (pending, observe)
    });
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f._root.path().join("acquisition.key"),
        f._root.path().join("owned-saved-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f._root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let pending_limits = PendingFeedClaimLimits {
            max_active: NonZeroU16::MIN,
            lease_seconds: NonZeroU16::new(600).unwrap(),
        };
        assert!(matches!(
            c.claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                pending.id,
                pending_limits
            )
            .await
            .unwrap(),
            PendingFeedClaimDecision::Claimed(_)
        ));
        assert!(matches!(
            c.claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                pending.id,
                pending_limits
            )
            .await
            .unwrap(),
            PendingFeedClaimDecision::Deferred(FeedRunDeferReason::AlreadyHeld)
        ));
        assert!(matches!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                observe.id,
                limits()
            )
            .await
            .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::Capacity)
        ));
        assert_eq!(
            c.cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, pending.id)
                .await
                .unwrap()
                .state,
            JobState::Cancelling
        );
        assert!(matches!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                observe.id,
                limits()
            )
            .await
            .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::Capacity)
        ));
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, observe.id)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            0
        );
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, pending.id)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            1
        );
        assert!(!f._root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(
        f._root.path().join("owned-saved-key"),
        f._root.path().join("acquisition.key"),
    )
    .unwrap();
}

#[test]
fn pending_native_claim_uses_the_existing_journal_without_opening_the_initial_feed_key() {
    use taviolo_runtime::persistence::acquisitions::{
        PendingFeedClaimDecision, PendingFeedClaimLimits,
    };
    let f = Setup::new("https://owned-pending-claim.test/feed".into());
    let run = block_on(f.owner.client().plan_next_recurring_feed_pending_drain(
        f.scope.principal,
        f.scope.library,
        true,
        f.plan,
    ))
    .unwrap()
    .unwrap()
    .record;
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f._root.path().join("acquisition.key"),
        f._root.path().join("owned-saved-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f._root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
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
            panic!("missing native pending claim")
        };
        assert_eq!(claim.record.mode, FeedRunMode::PendingDrain);
        assert_eq!(claim.record.state, JobState::Running);
        assert_eq!(claim.record.attempts, 1);
        assert_eq!(claim.lease.attempt().run, run.id);
        assert_eq!(claim.lease.attempt().generation.get(), 1);
        assert!(
            c.inspect_recurring_feed_run_observation(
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
        assert!(!f._root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(
        f._root.path().join("owned-saved-key"),
        f._root.path().join("acquisition.key"),
    )
    .unwrap();
}

#[test]
fn native_mode_cannot_change_alongside_an_otherwise_valid_ready_cancellation() {
    use sqlx::{ConnectOptions, Connection};
    use taviolo_runtime::persistence::StateAuthority;
    let f = Setup::new("https://owned-mode-update.test/feed".into());
    let run = block_on(f.owner.client().plan_next_recurring_feed_pending_drain(
        f.scope.principal,
        f.scope.library,
        true,
        f.plan,
    ))
    .unwrap()
    .unwrap()
    .record;
    block_on(f.owner.shutdown()).unwrap();
    let guard = StateAuthority::try_acquire(f._root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        assert!(
            sqlx::query(
                "UPDATE recurring_feed_runs SET mode=0,phase=5,cancel_requested=1 WHERE id=?"
            )
            .bind(run.id.get() as i64)
            .execute(&mut c)
            .await
            .is_err()
        );
        let state: (i64, i64, bool) = sqlx::query_as(
            "SELECT mode,phase,cancel_requested FROM recurring_feed_runs WHERE id=?",
        )
        .bind(run.id.get() as i64)
        .fetch_one(&mut c)
        .await
        .unwrap();
        assert_eq!(state, (1, 0, false));
        c.close().await.unwrap();
    });
}

#[test]
fn pending_mode_is_immutable_keyless_metadata_and_cannot_claim_a_feed_request() {
    let network = HttpFixture::new(|_| panic!("pending-only planning must not fetch a document"));
    let origin = format!("http://owned-pending-mode.test:{}", network.address.port());
    let f = Setup::new(format!("{origin}/feed"));
    let planned = block_on(f.owner.client().plan_next_recurring_feed_pending_drain(
        f.scope.principal,
        f.scope.library,
        true,
        f.plan,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(planned.record.mode, FeedRunMode::PendingDrain);
    assert_eq!(planned.record.state, JobState::Ready { not_before: 100 });
    assert_eq!(planned.record.attempts, 0);
    assert!(!planned.replayed);
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f._root.path().join("acquisition.key"),
        f._root.path().join("owned-saved-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f._root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let replay = c
            .plan_next_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                f.plan,
            )
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, planned.record);
        assert_eq!(
            c.claim_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                planned.record.id,
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::FeedRunModeMismatch)
        );
        assert_eq!(
            c.plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, f.plan)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::FeedRunConflict)
        );
        assert!(
            c.inspect_recurring_feed_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                planned.record.id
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
                planned.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.inspect_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                planned.record.id
            )
            .await
            .unwrap()
            .unwrap()
            .attempts,
            0
        );
        assert!(!f._root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(
        f._root.path().join("owned-saved-key"),
        f._root.path().join("acquisition.key"),
    )
    .unwrap();
    assert!(network.requests().is_empty());
    network.close();
}

#[test]
fn two_pending_runs_share_capacity_and_undispatched_cancellation_needs_a_stopped_boundary() {
    use taviolo_runtime::persistence::acquisitions::{
        FeedRunDeferReason, PendingFeedClaimDecision, PendingFeedClaimLimits,
    };
    let pending_limits = || PendingFeedClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
    };
    use taviolo_runtime::execution::recurring::reconcile_pending_feed_run;
    let f = Setup::new("https://owned.example.test/pending-capacity".into());
    let (first, second) = block_on(async {
        let c = f.owner.client();
        let first = c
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
        let mut plan = f.plan;
        plan.previous = Some(
            taviolo_runtime::persistence::acquisitions::IntervalSchedulePosition {
                reference: plan.schedule,
                tick: 0,
            },
        );
        plan.observed_at = 160;
        let second = c
            .plan_next_recurring_feed_pending_drain(f.scope.principal, f.scope.library, true, plan)
            .await
            .unwrap()
            .unwrap()
            .record;
        let PendingFeedClaimDecision::Claimed(first) = c
            .claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                first.id,
                pending_limits(),
            )
            .await
            .unwrap()
        else {
            panic!("pending original claim")
        };
        assert!(matches!(
            c.claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                pending_limits()
            )
            .await
            .unwrap(),
            PendingFeedClaimDecision::Deferred(FeedRunDeferReason::Capacity)
        ));
        c.cancel_recurring_feed_run(f.scope.principal, f.scope.library, true, first.record.id)
            .await
            .unwrap();
        assert!(matches!(
            c.claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                pending_limits()
            )
            .await
            .unwrap(),
            PendingFeedClaimDecision::Deferred(FeedRunDeferReason::Capacity)
        ));
        (first, second)
    });
    assert_eq!(
        reconcile_pending_feed_run(
            &f.owner,
            f.scope.principal,
            f.scope.library,
            first.lease,
            FeedRunFailureDisposition::Fail
        )
        .unwrap()
        .state,
        JobState::Cancelled
    );
    block_on(async {
        let PendingFeedClaimDecision::Claimed(second) = f
            .owner
            .client()
            .claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                second.id,
                pending_limits(),
            )
            .await
            .unwrap()
        else {
            panic!("capacity after acknowledged native stop")
        };
        assert_eq!(second.lease.attempt().generation.get(), 1);
        f.owner.shutdown().await.unwrap();
    });
}
