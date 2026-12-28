use std::{
    future::Future,
    num::{NonZeroU16, NonZeroU32},
};
use taviolo_core::{
    security::Action,
    subscriptions::intervals::{IntervalCatchUp, IntervalPosition},
};
use taviolo_runtime::persistence::{
    acquisitions::{AcquisitionError, IntervalPolicy, IntervalScheduleKey},
    local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
    store::{RequestError, StoreOwner},
};

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn setup(root: &std::path::Path) -> ProvisionedScope {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("interval-consumer").unwrap()).unwrap();
    let owner = open(root);
    block_on(async {
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    scope
}
fn open(root: &std::path::Path) -> StoreOwner {
    StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap()
}
fn policy(anchor: i64, seconds: u32, catch_up: IntervalCatchUp) -> IntervalPolicy {
    IntervalPolicy::new(
        anchor,
        NonZeroU32::new(seconds).unwrap(),
        catch_up,
        NonZeroU32::new(4).unwrap(),
    )
    .unwrap()
}

#[test]
fn anchored_cycles_commit_once_and_recover_original_successors_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    let expected_policy = policy(100, 10, IntervalCatchUp::All);
    let (reference, first) = block_on(async {
        let saved = owner
            .client()
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("creator-interval").unwrap(),
                0,
                expected_policy,
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(
            (saved.schedule.principal, saved.schedule.library),
            (scope.principal, scope.library)
        );
        assert_eq!(saved.schedule.policy, expected_policy);
        assert_eq!(saved.schedule.reference.revision.get(), 1);
        assert!(saved.schedule.current);
        assert!(saved.schedule.last.is_none());
        let reference = saved.schedule.reference;
        let first = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.occurrence.reference, reference);
        assert_eq!(
            (
                first.occurrence.tick,
                first.occurrence.scheduled_for,
                first.skipped_due
            ),
            (0, 100, 0)
        );
        assert_eq!(first.previous, None);
        assert_eq!(first.observed_at, 135);
        assert_eq!(first.cycle.item_limit.get(), 4);
        assert_eq!(first.cycle.admitted, 0);
        assert!(!first.cycle.closed && !first.replayed);
        owner.shutdown().await.unwrap();
        (reference, first)
    });
    let owner = open(root.path());
    block_on(async {
        let original = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.cycle.id, first.cycle.id);
        assert_eq!(original.occurrence, first.occurrence);
        assert!(original.replayed);
        let after_first = Some(IntervalPosition { reference, tick: 0 });
        let second = owner
            .client()
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                after_first,
                135,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (second.occurrence.tick, second.occurrence.scheduled_for),
            (1, 110)
        );
        assert_ne!(second.cycle.id, first.cycle.id);
        assert_eq!(second.previous, after_first);
        let original_again = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original_again.cycle.id, first.cycle.id);
        let observed = owner
            .client()
            .inspect_interval_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.last, Some(IntervalPosition { reference, tick: 1 }));
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn latest_catch_up_records_omitted_ticks_and_clock_rollback_never_rewinds_progress() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let saved = owner
            .client()
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("latest-interval").unwrap(),
                0,
                policy(100, 10, IntervalCatchUp::Latest),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let latest = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                latest.occurrence.tick,
                latest.occurrence.scheduled_for,
                latest.skipped_due
            ),
            (3, 130, 3)
        );
        let position = Some(IntervalPosition { reference, tick: 3 });
        assert!(
            owner
                .client()
                .plan_next_interval_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    reference,
                    position,
                    120
                )
                .await
                .unwrap()
                .is_none()
        );
        let schedule = owner
            .client()
            .inspect_interval_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(schedule.last, position);
        let next = owner
            .client()
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                position,
                165,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                next.occurrence.tick,
                next.occurrence.scheduled_for,
                next.skipped_due
            ),
            (6, 160, 2)
        );
        assert_eq!(next.previous, position);
        assert_ne!(next.cycle.id, latest.cycle.id);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn explicit_revision_changes_preserve_old_receipts_without_silent_new_planning() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let key = IntervalScheduleKey::parse("revised-interval").unwrap();
        let first_policy = policy(100, 10, IntervalCatchUp::All);
        let first = owner
            .client()
            .revise_interval_schedule(scope.principal, scope.library, true, &key, 0, first_policy)
            .await
            .unwrap();
        let reference = first.schedule.reference;
        let receipt = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        let second_policy = policy(200, 30, IntervalCatchUp::Latest);
        let second = owner
            .client()
            .revise_interval_schedule(scope.principal, scope.library, true, &key, 1, second_policy)
            .await
            .unwrap();
        assert_eq!(second.schedule.reference.schedule, reference.schedule);
        assert_eq!(second.schedule.reference.revision.get(), 2);
        assert_eq!(second.schedule.policy, second_policy);
        assert!(second.schedule.last.is_none() && second.schedule.current);
        assert_eq!(
            owner
                .client()
                .plan_next_interval_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    reference,
                    Some(IntervalPosition { reference, tick: 0 }),
                    300
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::IntervalConflict))
        );
        let original = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.cycle.id, receipt.cycle.id);
        assert!(original.replayed);
        let replayed_revision = owner
            .client()
            .revise_interval_schedule(scope.principal, scope.library, true, &key, 0, first_policy)
            .await
            .unwrap();
        assert!(replayed_revision.replayed && !replayed_revision.schedule.current);
        assert_eq!(replayed_revision.schedule.reference, reference);
        let old = owner
            .client()
            .inspect_interval_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old.policy, first_policy);
        assert!(!old.current);
        assert_eq!(old.last, Some(IntervalPosition { reference, tick: 0 }));
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn an_existing_manual_cycle_is_never_adopted_as_an_interval_successor() {
    use taviolo_runtime::persistence::acquisitions::DiscoveryCycleKey;
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let saved = owner
            .client()
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("collision-interval").unwrap(),
                0,
                policy(100, 10, IntervalCatchUp::All),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let derived = format!(
            "sc.{}.{}.0",
            reference.schedule.get(),
            reference.revision.get()
        );
        let manual = owner
            .client()
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse(&derived).unwrap(),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        assert!(!manual.replayed);
        assert_eq!(
            owner
                .client()
                .plan_next_interval_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    reference,
                    None,
                    135
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::IntervalConflict))
        );
        let schedule = owner
            .client()
            .inspect_interval_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(schedule.last, None);
        let retained = owner
            .client()
            .inspect_discovery_cycle(scope.principal, scope.library, true, manual.cycle.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained, manual.cycle);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn latest_occurrence_at_the_signed_time_boundary_remains_exact_and_exhausted() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let saved = owner
            .client()
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("last-tick").unwrap(),
                0,
                policy(0, 1, IntervalCatchUp::Latest),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let last = owner
            .client()
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                None,
                i64::MAX,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(last.occurrence.tick, i64::MAX as u64);
        assert_eq!(last.occurrence.scheduled_for, i64::MAX);
        assert_eq!(last.skipped_due, i64::MAX as u64);
        assert!(
            owner
                .client()
                .plan_next_interval_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    reference,
                    Some(IntervalPosition {
                        reference,
                        tick: i64::MAX as u64
                    }),
                    i64::MAX
                )
                .await
                .unwrap()
                .is_none()
        );
        let replay = owner
            .client()
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                None,
                i64::MAX,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(replay.cycle.id, last.cycle.id);
        assert_eq!(replay.occurrence, last.occurrence);
        assert!(replay.replayed);
        owner.shutdown().await.unwrap();
    });
}

fn fixture_sql(root: &std::path::Path, sql: &'static str) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
}

#[test]
fn inconsistent_stored_occurrence_blocks_observation_and_new_progress() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    let reference = block_on(async {
        let saved = owner
            .client()
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("stored-observation").unwrap(),
                0,
                policy(100, 10, IntervalCatchUp::All),
            )
            .await
            .unwrap();
        owner
            .client()
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                saved.schedule.reference,
                None,
                135,
            )
            .await
            .unwrap()
            .unwrap();
        owner.shutdown().await.unwrap();
        saved.schedule.reference
    });
    // Owned synthetic damaged metadata, not an externally supplied SQL path.
    fixture_sql(
        root.path(),
        "DROP TRIGGER interval_occurrence_fixed; UPDATE interval_occurrences SET scheduled_for=101;",
    );
    let owner = open(root.path());
    block_on(async {
        assert_eq!(
            owner
                .client()
                .inspect_interval_schedule(scope.principal, scope.library, true, reference)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        assert_eq!(
            owner
                .client()
                .plan_next_interval_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    reference,
                    Some(IntervalPosition { reference, tick: 0 }),
                    135
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        owner.shutdown().await.unwrap();
    });
}

fn interval_counts(root: &std::path::Path) -> (i64, i64, i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let result = sqlx::query_as("SELECT (SELECT count(*) FROM interval_schedules),(SELECT count(*) FROM interval_schedule_revisions),(SELECT count(*) FROM interval_occurrences),(SELECT count(*) FROM discovery_cycles),(SELECT COALESCE(MAX(last_tick),-1) FROM interval_positions)")
            .fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        result
    })
}

#[test]
fn ignored_and_failed_successor_writes_never_acknowledge_or_leave_partial_cycles() {
    for sql in [
        "CREATE TRIGGER interval_fixture BEFORE INSERT ON discovery_cycles BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER interval_fixture BEFORE INSERT ON interval_occurrences BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER interval_fixture BEFORE UPDATE ON interval_positions BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TABLE interval_fixture_effect(value INTEGER); CREATE TRIGGER interval_fixture BEFORE INSERT ON interval_occurrences BEGIN INSERT INTO interval_fixture_effect VALUES(1); SELECT RAISE(FAIL,'owned fixture statement failure'); END;",
    ] {
        let root = tempfile::tempdir().unwrap();
        let scope = setup(root.path());
        let owner = open(root.path());
        let reference = block_on(async {
            let saved = owner
                .client()
                .revise_interval_schedule(
                    scope.principal,
                    scope.library,
                    true,
                    &IntervalScheduleKey::parse("ignored-successor").unwrap(),
                    0,
                    policy(100, 10, IntervalCatchUp::All),
                )
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
            saved.schedule.reference
        });
        fixture_sql(root.path(), sql);
        let owner = open(root.path());
        block_on(async {
            let expected = if sql.contains("RAISE(FAIL") {
                AcquisitionError::Storage
            } else {
                AcquisitionError::Integrity
            };
            assert_eq!(
                owner
                    .client()
                    .plan_next_interval_cycle(
                        scope.principal,
                        scope.library,
                        true,
                        reference,
                        None,
                        135,
                    )
                    .await,
                Err(RequestError::Operation(expected))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(interval_counts(root.path()), (1, 1, 0, 0, -1));
        if sql.contains("interval_fixture_effect") {
            fixture_sql(
                root.path(),
                "CREATE TRIGGER interval_fixture_no_effect BEFORE INSERT ON interval_fixture_effect WHEN (SELECT count(*) FROM interval_fixture_effect)<>0 BEGIN SELECT RAISE(ABORT,'partial effect survived rollback'); END; INSERT INTO interval_fixture_effect VALUES(2);",
            );
        }
        fixture_sql(root.path(), "DROP TRIGGER interval_fixture;");
        let owner = open(root.path());
        block_on(async {
            let result = owner
                .client()
                .plan_next_interval_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    reference,
                    None,
                    135,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!((result.occurrence.tick, result.cycle.id.get()), (0, 1));
            assert!(!result.replayed);
            owner.shutdown().await.unwrap();
        });
        assert_eq!(interval_counts(root.path()), (1, 1, 1, 1, 0));
    }
}

#[test]
fn ignored_schedule_edits_cannot_create_a_header_or_acknowledge_an_absent_revision() {
    for table in ["interval_schedules", "interval_schedule_revisions"] {
        let root = tempfile::tempdir().unwrap();
        let scope = setup(root.path());
        let sql = if table == "interval_schedules" {
            "CREATE TRIGGER interval_fixture BEFORE INSERT ON interval_schedules BEGIN SELECT RAISE(IGNORE); END;"
        } else {
            "CREATE TRIGGER interval_fixture BEFORE INSERT ON interval_schedule_revisions BEGIN SELECT RAISE(IGNORE); END;"
        };
        fixture_sql(root.path(), sql);
        let owner = open(root.path());
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .revise_interval_schedule(
                        scope.principal,
                        scope.library,
                        true,
                        &IntervalScheduleKey::parse("ignored-revision").unwrap(),
                        0,
                        policy(100, 10, IntervalCatchUp::All)
                    )
                    .await,
                Err(RequestError::Operation(AcquisitionError::Integrity))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(interval_counts(root.path()), (0, 0, 0, 0, -1));
        fixture_sql(root.path(), "DROP TRIGGER interval_fixture;");
        let owner = open(root.path());
        block_on(async {
            let saved = owner
                .client()
                .revise_interval_schedule(
                    scope.principal,
                    scope.library,
                    true,
                    &IntervalScheduleKey::parse("ignored-revision").unwrap(),
                    0,
                    policy(100, 10, IntervalCatchUp::All),
                )
                .await
                .unwrap();
            assert_eq!(
                (
                    saved.schedule.reference.schedule.get(),
                    saved.schedule.reference.revision.get()
                ),
                (1, 1)
            );
            assert!(!saved.replayed);
            owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn abandoned_edit_and_successor_replies_recover_committed_work_after_acknowledged_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let key = IntervalScheduleKey::parse("unobserved-interval").unwrap();
    let p = policy(100, 10, IntervalCatchUp::All);
    let owner = open(root.path());
    block_on(async {
        let client = owner.client();
        let mut reply = Box::pin(client.revise_interval_schedule(
            scope.principal,
            scope.library,
            true,
            &key,
            0,
            p,
        ));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let _ = reply.as_mut().poll(&mut context);
        drop(reply);
        owner.shutdown().await.unwrap();
    });
    let owner = open(root.path());
    let reference = block_on(async {
        let client = owner.client();
        let saved = client
            .revise_interval_schedule(scope.principal, scope.library, true, &key, 0, p)
            .await
            .unwrap();
        assert!(saved.replayed);
        let mut reply = Box::pin(client.plan_next_interval_cycle(
            scope.principal,
            scope.library,
            true,
            saved.schedule.reference,
            None,
            135,
        ));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let _ = reply.as_mut().poll(&mut context);
        drop(reply);
        owner.shutdown().await.unwrap();
        saved.schedule.reference
    });
    let owner = open(root.path());
    block_on(async {
        let stored = owner
            .client()
            .inspect_interval_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.last, Some(IntervalPosition { reference, tick: 0 }));
        let original = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.cycle.id.get(), 1);
        assert!(original.replayed);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn admitted_items_and_closed_cycle_replay_keep_the_original_occurrence_budget() {
    use taviolo_runtime::persistence::acquisitions::{
        AcquisitionKey, DiscoveryHttpItem, DiscoveryItemKey, HttpAcquisitionRequest, SourceUri,
    };
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let saved = owner
            .client()
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("budget-interval").unwrap(),
                0,
                policy(100, 10, IntervalCatchUp::All),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let receipt = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        for n in 1..=6 {
            let result = owner
                .client()
                .admit_discovery_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoveryHttpItem {
                        cycle: receipt.cycle.id,
                        item_key: DiscoveryItemKey::parse(&format!("item-{n}")).unwrap(),
                        request_key: AcquisitionKey::parse(&format!("request-{n}")).unwrap(),
                        request: HttpAcquisitionRequest::new(
                            SourceUri::from_owned(format!("https://fixture.invalid/interval/{n}"))
                                .unwrap(),
                            100,
                            2,
                        )
                        .unwrap(),
                    },
                    NonZeroU32::new(10).unwrap(),
                )
                .await;
            if n <= 4 {
                let result = result.unwrap();
                assert_eq!(result.ordinal.get(), n);
                assert_eq!(result.cycle.admitted, n);
            } else {
                assert_eq!(
                    result,
                    Err(RequestError::Operation(
                        AcquisitionError::CycleBudgetExhausted
                    ))
                );
            }
        }
        owner
            .client()
            .close_discovery_cycle(scope.principal, scope.library, true, receipt.cycle.id)
            .await
            .unwrap();
        let original = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.cycle.id, receipt.cycle.id);
        assert_eq!(original.cycle.admitted, 4);
        assert!(original.cycle.closed && original.replayed);
        let next = owner
            .client()
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                Some(IntervalPosition { reference, tick: 0 }),
                135,
            )
            .await
            .unwrap()
            .unwrap();
        assert_ne!(next.cycle.id, receipt.cycle.id);
        assert_eq!(next.cycle.admitted, 0);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn separate_library_identity_and_current_grant_apply_to_every_interval_operation() {
    let root = tempfile::tempdir().unwrap();
    let original = setup(root.path());
    let second = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("second-interval-library").unwrap(),
    )
    .unwrap();
    let shared = ProvisionedScope {
        principal: original.principal,
        library: second.library,
    };
    assert_ne!(shared.principal.0, shared.library.0);
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        c.grant_local_action(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        let key = IntervalScheduleKey::parse("same-key").unwrap();
        let p = policy(100, 10, IntervalCatchUp::All);
        let saved = c
            .revise_interval_schedule(shared.principal, shared.library, true, &key, 0, p)
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        assert_eq!(
            (saved.schedule.principal, saved.schedule.library),
            (shared.principal, shared.library)
        );
        assert_eq!(
            c.inspect_interval_schedule(original.principal, original.library, true, reference)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.plan_next_interval_cycle(
                original.principal,
                original.library,
                true,
                reference,
                None,
                135
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::IntervalNotFound))
        );
        let own = c
            .revise_interval_schedule(original.principal, original.library, true, &key, 0, p)
            .await
            .unwrap();
        assert_ne!(own.schedule.reference.schedule, reference.schedule);
        let first = c
            .plan_next_interval_cycle(shared.principal, shared.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (first.cycle.principal, first.cycle.library),
            (shared.principal, shared.library)
        );
        c.revoke_local_grant(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_interval_schedule(shared.principal, shared.library, true, reference)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.revise_interval_schedule(shared.principal, shared.library, true, &key, 0, p)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.plan_next_interval_cycle(
                shared.principal,
                shared.library,
                true,
                reference,
                None,
                135
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.grant_local_action(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.plan_next_interval_cycle(
                shared.principal,
                shared.library,
                false,
                reference,
                None,
                135
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        let replay = c
            .plan_next_interval_cycle(shared.principal, shared.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(replay.cycle.id, first.cycle.id);
        assert!(replay.replayed);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn deferred_commit_failure_is_unknown_without_persisted_cycle_or_position() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    let reference = block_on(async {
        let saved = owner
            .client()
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("deferred-interval").unwrap(),
                0,
                policy(100, 10, IntervalCatchUp::All),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        saved.schedule.reference
    });
    fixture_sql(
        root.path(),
        "CREATE TABLE interval_fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE interval_fixture_child(parent_id INTEGER REFERENCES interval_fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER interval_fixture AFTER INSERT ON interval_occurrences BEGIN INSERT INTO interval_fixture_child VALUES(1); END;",
    );
    let owner = open(root.path());
    block_on(async {
        assert_eq!(
            owner
                .client()
                .plan_next_interval_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    reference,
                    None,
                    135
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::OutcomeUnknown))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(interval_counts(root.path()), (1, 1, 0, 0, -1));
    fixture_sql(root.path(), "DROP TRIGGER interval_fixture;");
    let owner = open(root.path());
    block_on(async {
        let first = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((first.occurrence.tick, first.cycle.id.get()), (0, 1));
        assert!(!first.replayed);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn changed_retry_inputs_and_invalid_local_positions_never_mutate_progress() {
    use std::num::NonZeroU64;
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let key = IntervalScheduleKey::parse("exact-interval").unwrap();
        let p = policy(100, 10, IntervalCatchUp::All);
        let saved = c
            .revise_interval_schedule(scope.principal, scope.library, true, &key, 0, p)
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        c.plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            c.plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 136)
                .await,
            Err(RequestError::Operation(AcquisitionError::IntervalConflict))
        );
        assert_eq!(
            c.revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &key,
                0,
                policy(100, 20, IntervalCatchUp::All)
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::IntervalConflict))
        );
        assert_eq!(
            c.plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                Some(IntervalPosition { reference, tick: 1 }),
                135
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::IntervalConflict))
        );
        let outside = taviolo_runtime::persistence::acquisitions::IntervalScheduleRef {
            revision: NonZeroU64::new(u64::MAX).unwrap(),
            ..reference
        };
        assert_eq!(
            c.inspect_interval_schedule(scope.principal, scope.library, true, outside)
                .await,
            Err(RequestError::Operation(AcquisitionError::InvalidId))
        );
        assert_eq!(
            c.plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                Some(IntervalPosition {
                    reference,
                    tick: u64::MAX
                }),
                135
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::InvalidId))
        );
        assert_eq!(
            c.plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                Some(IntervalPosition {
                    reference: outside,
                    tick: 0
                }),
                135
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::IntervalConflict))
        );
        assert_eq!(
            c.plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, -1)
                .await,
            Err(RequestError::Operation(AcquisitionError::Clock))
        );
        let observed = c
            .inspect_interval_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.policy, p);
        assert_eq!(observed.last, Some(IntervalPosition { reference, tick: 0 }));
        owner.shutdown().await.unwrap();
    });
    assert_eq!(interval_counts(root.path()), (1, 1, 1, 1, 0));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
#[ignore = "owned process fixture, invoked only by the bounded interval recovery parent"]
fn interval_committed_child() {
    use taviolo_core::security::{LibraryId, PrincipalId};
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_INTERVAL_TEST_ROOT").unwrap());
    let scope = ProvisionedScope {
        principal: PrincipalId(
            std::env::var("TAVIOLO_INTERVAL_TEST_PRINCIPAL")
                .unwrap()
                .parse()
                .unwrap(),
        ),
        library: LibraryId(
            std::env::var("TAVIOLO_INTERVAL_TEST_LIBRARY")
                .unwrap()
                .parse()
                .unwrap(),
        ),
    };
    let owner = open(&root);
    block_on(async {
        let saved = owner
            .client()
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("killed-interval").unwrap(),
                0,
                policy(100, 10, IntervalCatchUp::All),
            )
            .await
            .unwrap();
        assert_eq!(
            (
                saved.schedule.reference.schedule.get(),
                saved.schedule.reference.revision.get()
            ),
            (1, 1)
        );
        let receipt = owner
            .client()
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                saved.schedule.reference,
                None,
                135,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!((receipt.occurrence.tick, receipt.cycle.id.get()), (0, 1));
    });
    // Fixture IPC only: the SQLite acknowledgement above is the native checkpoint.
    std::fs::write(root.join("interval.pending"), b"INTERVAL_READY").unwrap();
    std::fs::rename(
        root.join("interval.pending"),
        root.join("interval.checkpoint"),
    )
    .unwrap();
    loop {
        std::thread::park();
    }
}

#[test]
fn actual_killed_owner_recovers_the_same_occurrence_and_cycle_before_advancing() {
    use std::{
        num::NonZeroU64,
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_runtime::persistence::acquisitions::{IntervalScheduleId, IntervalScheduleRef};
    use wait_timeout::ChildExt;
    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "interval_committed_child",
                "--nocapture",
            ])
            .env("TAVIOLO_INTERVAL_TEST_ROOT", root.path())
            .env(
                "TAVIOLO_INTERVAL_TEST_PRINCIPAL",
                scope.principal.0.to_string(),
            )
            .env("TAVIOLO_INTERVAL_TEST_LIBRARY", scope.library.0.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !root.path().join("interval.checkpoint").exists() {
        assert!(
            Instant::now() < deadline,
            "owned interval child readiness deadline"
        );
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "interval child exited before its committed checkpoint"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read(root.path().join("interval.checkpoint")).unwrap(),
        b"INTERVAL_READY"
    );
    assert!(child.0.try_wait().unwrap().is_none());
    assert!(matches!(
        taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()),
        Err(taviolo_runtime::persistence::OwnershipError::AlreadyOwned)
    ));
    child.0.kill().unwrap();
    let status = child
        .0
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .expect("owned interval child reap deadline");
    assert!(!status.success());
    let owner = open(root.path());
    block_on(async {
        let reference = IntervalScheduleRef {
            schedule: IntervalScheduleId::from_u64(1).unwrap(),
            revision: NonZeroU64::MIN,
        };
        let observed = owner
            .client()
            .inspect_interval_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.last, Some(IntervalPosition { reference, tick: 0 }));
        let original = owner
            .client()
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((original.occurrence.tick, original.cycle.id.get()), (0, 1));
        assert!(original.replayed);
        let next = owner
            .client()
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                Some(IntervalPosition { reference, tick: 0 }),
                135,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                next.occurrence.tick,
                next.occurrence.scheduled_for,
                next.cycle.id.get()
            ),
            (1, 110, 2)
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(interval_counts(root.path()), (1, 1, 2, 2, 1));
    assert!(!root.path().join("acquisition.key").exists());
}
