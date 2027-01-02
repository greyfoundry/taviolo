//! Durable calendar adoption, bounded decisions and exact replay through the owned store.
use std::{
    future::Future,
    num::{NonZeroU16, NonZeroU32},
};
use taviolo_core::{
    security::Action,
    subscriptions::calendars::{
        CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
        CalendarGap, CalendarMonthOverflow, CalendarResolutionKind, CalendarRules, CalendarTime,
        CalendarWeekdays,
    },
};
use taviolo_runtime::{
    execution::calendar::BundledCalendarRules,
    persistence::{
        acquisitions::{
            AcquisitionError, CalendarDecisionInput, CalendarPolicy, CalendarScheduleKey,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::{RequestError, StoreOwner},
    },
};

fn block_on<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
fn open(root: &std::path::Path) -> StoreOwner {
    StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap()
}
fn setup(root: &std::path::Path) -> ProvisionedScope {
    let scope = provision_local_scope(
        root,
        &ProvisioningKey::parse("calendar-sdk-consumer").unwrap(),
    )
    .unwrap();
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
fn utc(s: &str) -> i64 {
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .unwrap()
        .unix_timestamp()
}
fn policy(
    zone: &str,
    date: (u16, u8, u8),
    time: (u8, u8, u8),
    cadence: CalendarCadence,
    catch_up: CalendarCatchUp,
    gap: CalendarGap,
    fold: CalendarFold,
) -> CalendarPolicy {
    let rules = BundledCalendarRules::load(zone).unwrap();
    CalendarPolicy::new(
        CalendarDefinition {
            anchor: CalendarDate::new(date.0, date.1, date.2).unwrap(),
            time: CalendarTime::new(time.0, time.1, time.2).unwrap(),
            cadence,
            zone: rules.reference().clone(),
            catch_up,
            gap,
            fold,
        },
        rules.snapshot_v1(),
        NonZeroU32::new(4).unwrap(),
    )
    .unwrap()
}
fn daily(catch_up: CalendarCatchUp) -> CalendarPolicy {
    policy(
        "UTC",
        (2024, 1, 1),
        (0, 0, 0),
        CalendarCadence::Daily {
            every: NonZeroU16::MIN,
        },
        catch_up,
        CalendarGap::Skip,
        CalendarFold::Both,
    )
}

#[test]
fn calendar_desired_revisions_roundtrip_full_cadence_rules_and_historical_exact_edit() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        for (key, cadence) in [
            (
                "daily",
                CalendarCadence::Daily {
                    every: NonZeroU16::new(2).unwrap(),
                },
            ),
            (
                "weekly",
                CalendarCadence::Weekly {
                    every: NonZeroU16::new(3).unwrap(),
                    days: CalendarWeekdays::new(0b0101010).unwrap(),
                },
            ),
            (
                "monthly",
                CalendarCadence::Monthly {
                    every: NonZeroU16::new(2).unwrap(),
                    day: 31,
                    missing: CalendarMonthOverflow::LastDay,
                },
            ),
        ] {
            let key = CalendarScheduleKey::parse(key).unwrap();
            let expected = policy(
                "America/New_York",
                (2024, 1, 1),
                (1, 30, 0),
                cadence,
                CalendarCatchUp::All,
                CalendarGap::ShiftForward,
                CalendarFold::Both,
            );
            let first = owner
                .client()
                .revise_calendar_schedule(s.principal, s.library, true, &key, 0, expected.clone())
                .await
                .unwrap();
            assert!(!first.replayed);
            assert_eq!(first.schedule.policy, expected);
            assert_eq!(first.schedule.reference.revision.get(), 1);
            assert_eq!(
                (first.schedule.principal, first.schedule.library),
                (s.principal, s.library)
            );
            assert!(
                first.schedule.current
                    && first.schedule.last.is_none()
                    && first.schedule.position.is_none()
                    && first.schedule.checkpoint.is_none()
            );
            let second = owner
                .client()
                .revise_calendar_schedule(
                    s.principal,
                    s.library,
                    true,
                    &key,
                    1,
                    daily(CalendarCatchUp::Latest),
                )
                .await
                .unwrap();
            assert_eq!(
                second.schedule.reference.schedule,
                first.schedule.reference.schedule
            );
            assert_eq!(second.schedule.reference.revision.get(), 2);
            let historical = owner
                .client()
                .revise_calendar_schedule(s.principal, s.library, true, &key, 0, expected.clone())
                .await
                .unwrap();
            assert!(historical.replayed && !historical.schedule.current);
            assert_eq!(historical.schedule.reference, first.schedule.reference);
            assert_eq!(historical.schedule.policy, expected);
            let read = owner
                .client()
                .inspect_calendar_schedule(s.principal, s.library, true, first.schedule.reference)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(read.policy, expected);
            assert!(!read.current);
        }
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_fold_parts_resume_after_owned_close_with_distinct_cycles_and_original_cutoff() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let (reference, first) = block_on(async {
        let p = policy(
            "America/New_York",
            (2024, 11, 3),
            (1, 30, 0),
            CalendarCadence::Daily {
                every: NonZeroU16::MIN,
            },
            CalendarCatchUp::All,
            CalendarGap::Skip,
            CalendarFold::Both,
        );
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("fold").unwrap(),
                0,
                p,
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let first = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: utc("2024-11-03T07:00:00Z"),
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        let occurrence = first.occurrence.unwrap();
        assert_eq!(occurrence.resolution, CalendarResolutionKind::FoldEarlier);
        assert_eq!(occurrence.scheduled_for, utc("2024-11-03T05:30:00Z"));
        let checkpoint = first.checkpoint.as_ref().unwrap();
        assert_eq!(
            (checkpoint.next, checkpoint.part, checkpoint.cutoff),
            (0, 1, utc("2024-11-03T07:00:00Z"))
        );
        assert_eq!(checkpoint.after, None);
        assert!(!first.replayed);
        assert_eq!(first.cycle.unwrap().item_limit.get(), 4);
        owner.shutdown().await.unwrap();
        (reference, first)
    });
    let owner = open(root.path());
    block_on(async {
        let second = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: Some(first.position),
                    observed_at: first.observed_at,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        let occurrence = second.occurrence.unwrap();
        assert_eq!(
            (
                occurrence.tick,
                occurrence.scheduled_for,
                occurrence.resolution
            ),
            (
                0,
                utc("2024-11-03T06:30:00Z"),
                CalendarResolutionKind::FoldLater
            )
        );
        assert_ne!(second.cycle.unwrap().id, first.cycle.unwrap().id);
        assert_eq!(second.previous, Some(first.position));
        let state = owner
            .client()
            .inspect_calendar_schedule(s.principal, s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.last, Some(occurrence.position()));
        assert_eq!(state.position, Some(second.position));
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_tied_apia_instants_preserve_both_original_civil_occurrences() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let p = policy(
            "Pacific/Apia",
            (2011, 12, 30),
            (12, 0, 0),
            CalendarCadence::Daily {
                every: NonZeroU16::MIN,
            },
            CalendarCatchUp::All,
            CalendarGap::ShiftForward,
            CalendarFold::Both,
        );
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("apia").unwrap(),
                0,
                p,
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let cutoff = utc("2011-12-31T00:00:00Z");
        let first = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        let second = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: Some(first.position),
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        let a = first.occurrence.unwrap();
        let b = second.occurrence.unwrap();
        assert_eq!((a.tick, b.tick), (0, 1));
        assert_ne!(a.date, b.date);
        assert_eq!(a.scheduled_for, utc("2011-12-30T22:00:00Z"));
        assert_eq!(a.scheduled_for, b.scheduled_for);
        assert_eq!(a.resolution, CalendarResolutionKind::GapShifted);
        assert_eq!(b.resolution, CalendarResolutionKind::Exact);
        assert_ne!(first.cycle.unwrap().id, second.cycle.unwrap().id);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_empty_month_search_persists_bounded_progress_without_a_cycle_across_reopen() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let (reference, first) = block_on(async {
        let p = policy(
            "UTC",
            (2024, 4, 30),
            (0, 0, 0),
            CalendarCadence::Monthly {
                every: NonZeroU16::new(12).unwrap(),
                day: 31,
                missing: CalendarMonthOverflow::Skip,
            },
            CalendarCatchUp::All,
            CalendarGap::Skip,
            CalendarFold::Both,
        );
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("empty-month").unwrap(),
                0,
                p,
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let first = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: utc("2050-05-01T00:00:00Z"),
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert!(first.occurrence.is_none() && first.cycle.is_none() && first.last.is_none());
        assert_eq!((first.examined_slots, first.skipped_month_slots), (1, 1));
        assert_eq!(first.checkpoint.as_ref().unwrap().next, 1);
        owner.shutdown().await.unwrap();
        (reference, first)
    });
    let owner = open(root.path());
    block_on(async {
        let state = owner
            .client()
            .inspect_calendar_schedule(s.principal, s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.position, Some(first.position));
        assert_eq!(state.checkpoint, first.checkpoint);
        assert!(state.last.is_none());
        let second = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: Some(first.position),
                    observed_at: first.observed_at,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert!(second.occurrence.is_none() && second.cycle.is_none() && second.last.is_none());
        assert_eq!((second.examined_slots, second.skipped_month_slots), (1, 1));
        assert_eq!(second.checkpoint.as_ref().unwrap().next, 2);
        assert_ne!(second.position, first.position);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_completed_empty_decision_replays_exactly_then_allows_a_new_window() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("not-yet").unwrap(),
                0,
                daily(CalendarCatchUp::All),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let cutoff = utc("2023-12-30T00:00:00Z");
        let first = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert!(first.occurrence.is_none() && first.cycle.is_none() && first.checkpoint.is_none());
        let replay = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.position, first.position);
        let next = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: Some(first.position),
                    observed_at: utc("2024-01-01T00:00:00Z"),
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            next.occurrence.unwrap().scheduled_for,
            utc("2024-01-01T00:00:00Z")
        );
        assert!(next.cycle.is_some());
        assert_ne!(next.position, first.position);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_lost_reply_replays_the_original_decision_after_later_steps_and_head_edits() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let key = CalendarScheduleKey::parse("lost-reply").unwrap();
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &key,
                0,
                daily(CalendarCatchUp::All),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let cutoff = utc("2024-01-03T00:00:00Z");
        let first = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        let second = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: Some(first.position),
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert_ne!(first.position, second.position);
        owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &key,
                1,
                daily(CalendarCatchUp::Latest),
            )
            .await
            .unwrap();
        let replay = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.position, first.position);
        assert_eq!(replay.occurrence, first.occurrence);
        assert_eq!(replay.checkpoint, first.checkpoint);
        assert_eq!(replay.cycle.unwrap().id, first.cycle.unwrap().id);
        assert_eq!(
            (
                replay.examined_slots,
                replay.skipped_gap_slots,
                replay.skipped_month_slots
            ),
            (
                first.examined_slots,
                first.skipped_gap_slots,
                first.skipped_month_slots
            )
        );
        let old = owner
            .client()
            .inspect_calendar_schedule(s.principal, s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert!(!old.current);
        assert_eq!(old.position, Some(second.position));
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_latest_keeps_nominal_coalescing_without_rewinding_on_clock_rollback() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("latest").unwrap(),
                0,
                daily(CalendarCatchUp::Latest),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let first = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: utc("2024-01-05T12:00:00Z"),
                    slots: NonZeroU16::new(8).unwrap(),
                },
            )
            .await
            .unwrap();
        let occurrence = first.occurrence.unwrap();
        assert_eq!(occurrence.tick, 4);
        assert_eq!(first.coalesced_before, Some(occurrence.position()));
        assert!(first.checkpoint.is_none());
        let rollback = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: Some(first.position),
                    observed_at: utc("2024-01-03T00:00:00Z"),
                    slots: NonZeroU16::new(8).unwrap(),
                },
            )
            .await
            .unwrap();
        assert!(
            rollback.occurrence.is_none()
                && rollback.cycle.is_none()
                && rollback.checkpoint.is_none()
        );
        assert_eq!(rollback.last, Some(occurrence.position()));
        let state = owner
            .client()
            .inspect_calendar_schedule(s.principal, s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.last, Some(occurrence.position()));
        assert_eq!(state.position, Some(rollback.position));
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_active_checkpoint_and_historical_retry_keep_the_exact_original_request() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("fixed-window").unwrap(),
                0,
                daily(CalendarCatchUp::All),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let cutoff = utc("2024-01-03T00:00:00Z");
        let first = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert!(first.checkpoint.is_some());
        for (previous, observed_at, slots) in [
            (None, cutoff + 1, NonZeroU16::MIN),
            (None, cutoff, NonZeroU16::new(2).unwrap()),
            (Some(first.position), cutoff + 86400, NonZeroU16::MIN),
        ] {
            assert_eq!(
                owner
                    .client()
                    .plan_next_calendar_cycle(
                        s.principal,
                        s.library,
                        true,
                        CalendarDecisionInput {
                            schedule: reference,
                            previous,
                            observed_at,
                            slots
                        }
                    )
                    .await,
                Err(RequestError::Operation(AcquisitionError::CalendarConflict))
            );
        }
        let state = owner
            .client()
            .inspect_calendar_schedule(s.principal, s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.position, Some(first.position));
        assert_eq!(state.checkpoint, first.checkpoint);
        assert_eq!(state.last, first.last);
        let second = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: Some(first.position),
                    observed_at: cutoff,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert_eq!(second.occurrence.unwrap().tick, 1);
        assert_ne!(first.position, second.position);
        let checkpoint = second.checkpoint.as_ref().unwrap();
        assert_eq!(checkpoint.cutoff, cutoff);
        assert_eq!(checkpoint.after, None);
        owner.shutdown().await.unwrap();
    });
}

// Only owned disposable fixture state is opened, after acknowledged owner close.
fn fixture_sql(root: &std::path::Path, sql: &'static str) {
    use sqlx::{ConnectOptions, Connection};
    let authority = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
        c.close().await.unwrap();
    });
}
fn decision_cycle_marker_counts(root: &std::path::Path) -> (i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let authority = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let counts = sqlx::query_as("SELECT (SELECT count(*) FROM calendar_decisions), (SELECT count(*) FROM discovery_cycles), (SELECT count(*) FROM calendar_atomic_observations)")
            .fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        counts
    })
}

#[test]
fn calendar_cycle_and_decision_write_failure_or_ignore_roll_back_every_companion() {
    for (sql, expected_error) in [
        (
            "CREATE TABLE calendar_atomic_observations(value INTEGER NOT NULL); CREATE TRIGGER calendar_cycle_failure BEFORE INSERT ON discovery_cycles BEGIN INSERT INTO calendar_atomic_observations VALUES(1); SELECT RAISE(FAIL,'owned calendar fixture write failure'); END;",
            AcquisitionError::Storage,
        ),
        (
            "CREATE TABLE calendar_atomic_observations(value INTEGER NOT NULL); CREATE TRIGGER calendar_cycle_failure BEFORE INSERT ON discovery_cycles BEGIN INSERT INTO calendar_atomic_observations VALUES(1); SELECT RAISE(IGNORE); END;",
            AcquisitionError::Integrity,
        ),
        (
            "CREATE TABLE calendar_atomic_observations(value INTEGER NOT NULL); CREATE TRIGGER calendar_cycle_failure BEFORE INSERT ON calendar_decisions BEGIN INSERT INTO calendar_atomic_observations VALUES(1); SELECT RAISE(FAIL,'owned calendar decision failure'); END;",
            AcquisitionError::Storage,
        ),
        (
            "CREATE TABLE calendar_atomic_observations(value INTEGER NOT NULL); CREATE TRIGGER calendar_cycle_failure BEFORE INSERT ON calendar_decisions BEGIN INSERT INTO calendar_atomic_observations VALUES(1); SELECT RAISE(IGNORE); END;",
            AcquisitionError::Integrity,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let s = setup(root.path());
        let owner = open(root.path());
        let reference = block_on(async {
            let saved = owner
                .client()
                .revise_calendar_schedule(
                    s.principal,
                    s.library,
                    true,
                    &CalendarScheduleKey::parse("atomic").unwrap(),
                    0,
                    daily(CalendarCatchUp::All),
                )
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
            saved.schedule.reference
        });
        fixture_sql(root.path(), sql);
        let owner = open(root.path());
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .plan_next_calendar_cycle(
                        s.principal,
                        s.library,
                        true,
                        CalendarDecisionInput {
                            schedule: reference,
                            previous: None,
                            observed_at: utc("2024-01-01T00:00:00Z"),
                            slots: NonZeroU16::MIN
                        }
                    )
                    .await,
                Err(RequestError::Operation(expected_error))
            );
            let read = owner
                .client()
                .inspect_calendar_schedule(s.principal, s.library, true, reference)
                .await
                .unwrap()
                .unwrap();
            assert!(read.position.is_none() && read.last.is_none() && read.checkpoint.is_none());
            owner.shutdown().await.unwrap();
        });
        assert_eq!(decision_cycle_marker_counts(root.path()), (0, 0, 0));
        fixture_sql(root.path(), "DROP TRIGGER calendar_cycle_failure;");
        let owner = open(root.path());
        block_on(async {
            let retry = owner
                .client()
                .plan_next_calendar_cycle(
                    s.principal,
                    s.library,
                    true,
                    CalendarDecisionInput {
                        schedule: reference,
                        previous: None,
                        observed_at: utc("2024-01-01T00:00:00Z"),
                        slots: NonZeroU16::MIN,
                    },
                )
                .await
                .unwrap();
            assert!(!retry.replayed);
            assert_eq!(retry.occurrence.unwrap().tick, 0);
            assert_eq!(retry.cycle.unwrap().item_limit.get(), 4);
            owner.shutdown().await.unwrap();
        });
        assert_eq!(decision_cycle_marker_counts(root.path()), (1, 1, 0));
    }
}

#[test]
fn calendar_durable_adoption_retains_owned_rules_absent_from_the_current_provider() {
    use taviolo_core::subscriptions::calendars::CalendarZoneRef;
    use taviolo_runtime::execution::calendar::CalendarRulesSnapshotV1;
    // Same explicitly synthetic retained-name fixture as the accepted snapshot
    // contract. This owned release label is not a historical IANA release claim.
    assert!(BundledCalendarRules::load("Owned/Retained").is_err());
    let snapshot = CalendarRulesSnapshotV1 {
        reference: CalendarZoneRef::new(
            "Owned/Retained",
            [
                21, 66, 78, 25, 5, 172, 41, 87, 231, 228, 173, 110, 171, 167, 38, 153, 127, 207,
                36, 67, 26, 61, 195, 195, 87, 85, 67, 131, 219, 112, 149, 98,
            ],
        )
        .unwrap(),
        release: "owned-fixture-release-1".to_owned(),
        tzif: jiff_tzdb::get("UTC").unwrap().1.to_vec(),
    };
    let rules = BundledCalendarRules::from_snapshot_v1(snapshot.clone()).unwrap();
    let expected = CalendarPolicy::new(
        CalendarDefinition {
            anchor: CalendarDate::new(2024, 11, 3).unwrap(),
            time: CalendarTime::new(1, 30, 0).unwrap(),
            cadence: CalendarCadence::Daily {
                every: NonZeroU16::MIN,
            },
            zone: rules.reference().clone(),
            catch_up: CalendarCatchUp::All,
            gap: CalendarGap::Skip,
            fold: CalendarFold::Both,
        },
        snapshot.clone(),
        NonZeroU32::new(4).unwrap(),
    )
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let reference = block_on(async {
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("owned-retained").unwrap(),
                0,
                expected.clone(),
            )
            .await
            .unwrap();
        assert_eq!(saved.schedule.policy.rules(), &snapshot);
        owner.shutdown().await.unwrap();
        saved.schedule.reference
    });
    drop(rules);
    let owner = open(root.path());
    block_on(async {
        let restored = owner
            .client()
            .inspect_calendar_schedule(s.principal, s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(restored.policy, expected);
        assert_eq!(restored.policy.rules(), &snapshot);
        let first = owner
            .client()
            .plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: utc("2024-11-03T23:00:00Z"),
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            first.occurrence.unwrap().scheduled_for,
            utc("2024-11-03T01:30:00Z")
        );
        assert_eq!(
            first.occurrence.unwrap().resolution,
            CalendarResolutionKind::Exact
        );
        assert_eq!(
            first
                .checkpoint
                .as_ref()
                .unwrap()
                .schedule
                .definition()
                .zone,
            snapshot.reference
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_library_identity_current_grant_and_operator_permission_apply_to_original_replays() {
    let root = tempfile::tempdir().unwrap();
    let original = setup(root.path());
    let second = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("second-calendar-library").unwrap(),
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
        let key = CalendarScheduleKey::parse("same-name").unwrap();
        let p = daily(CalendarCatchUp::All);
        let saved = c
            .revise_calendar_schedule(shared.principal, shared.library, true, &key, 0, p.clone())
            .await
            .unwrap();
        assert_eq!(
            (saved.schedule.principal, saved.schedule.library),
            (shared.principal, shared.library)
        );
        let reference = saved.schedule.reference;
        let input = CalendarDecisionInput {
            schedule: reference,
            previous: None,
            observed_at: utc("2024-01-01T00:00:00Z"),
            slots: NonZeroU16::MIN,
        };
        assert_eq!(
            c.inspect_calendar_schedule(original.principal, original.library, true, reference)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.plan_next_calendar_cycle(original.principal, original.library, true, input)
                .await,
            Err(RequestError::Operation(AcquisitionError::CalendarNotFound))
        );
        let own = c
            .revise_calendar_schedule(
                original.principal,
                original.library,
                true,
                &key,
                0,
                p.clone(),
            )
            .await
            .unwrap();
        assert_ne!(own.schedule.reference.schedule, reference.schedule);
        let first = c
            .plan_next_calendar_cycle(shared.principal, shared.library, true, input)
            .await
            .unwrap();
        let cycle = first.cycle.unwrap();
        assert_eq!(
            (cycle.principal, cycle.library),
            (shared.principal, shared.library)
        );
        c.revoke_local_grant(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_calendar_schedule(shared.principal, shared.library, true, reference)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.revise_calendar_schedule(shared.principal, shared.library, true, &key, 0, p)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.plan_next_calendar_cycle(shared.principal, shared.library, true, input)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.grant_local_action(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.plan_next_calendar_cycle(shared.principal, shared.library, false, input)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        let mut replay = c
            .plan_next_calendar_cycle(shared.principal, shared.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        replay.replayed = false;
        assert_eq!(replay, first);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn calendar_deferred_commit_failure_is_unknown_and_retry_observes_no_partial_decision() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let reference = block_on(async {
        let saved = owner
            .client()
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("deferred-calendar").unwrap(),
                0,
                daily(CalendarCatchUp::All),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        saved.schedule.reference
    });
    fixture_sql(
        root.path(),
        "CREATE TABLE calendar_atomic_observations(value INTEGER NOT NULL); CREATE TABLE calendar_fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE calendar_fixture_child(parent_id INTEGER REFERENCES calendar_fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER calendar_fixture AFTER INSERT ON calendar_decisions BEGIN INSERT INTO calendar_fixture_child VALUES(1); END;",
    );
    let input = CalendarDecisionInput {
        schedule: reference,
        previous: None,
        observed_at: utc("2024-01-01T00:00:00Z"),
        slots: NonZeroU16::MIN,
    };
    let owner = open(root.path());
    block_on(async {
        assert_eq!(
            owner
                .client()
                .plan_next_calendar_cycle(s.principal, s.library, true, input)
                .await,
            Err(RequestError::Operation(AcquisitionError::OutcomeUnknown))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(decision_cycle_marker_counts(root.path()), (0, 0, 0));
    fixture_sql(root.path(), "DROP TRIGGER calendar_fixture;");
    let owner = open(root.path());
    block_on(async {
        let read = owner
            .client()
            .inspect_calendar_schedule(s.principal, s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert!(read.position.is_none() && read.last.is_none() && read.checkpoint.is_none());
        let first = owner
            .client()
            .plan_next_calendar_cycle(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.position.sequence.get(), 1);
        assert_eq!(first.occurrence.unwrap().tick, 0);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(decision_cycle_marker_counts(root.path()), (1, 1, 0));
}

#[test]
fn calendar_explicit_gap_and_fold_rejections_preserve_an_empty_durable_tip() {
    for (date, gap, fold, cutoff) in [
        (
            (2024, 3, 10),
            CalendarGap::Reject,
            CalendarFold::Both,
            "2024-03-10T08:00:00Z",
        ),
        (
            (2024, 11, 3),
            CalendarGap::Skip,
            CalendarFold::Reject,
            "2024-11-03T08:00:00Z",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let s = setup(root.path());
        let owner = open(root.path());
        block_on(async {
            let desired = policy(
                "America/New_York",
                date,
                if gap == CalendarGap::Reject {
                    (2, 30, 0)
                } else {
                    (1, 30, 0)
                },
                CalendarCadence::Daily {
                    every: NonZeroU16::MIN,
                },
                CalendarCatchUp::All,
                gap,
                fold,
            );
            let saved = owner
                .client()
                .revise_calendar_schedule(
                    s.principal,
                    s.library,
                    true,
                    &CalendarScheduleKey::parse("explicit-reject").unwrap(),
                    0,
                    desired,
                )
                .await
                .unwrap();
            let reference = saved.schedule.reference;
            let input = CalendarDecisionInput {
                schedule: reference,
                previous: None,
                observed_at: utc(cutoff),
                slots: NonZeroU16::MIN,
            };
            assert_eq!(
                owner
                    .client()
                    .plan_next_calendar_cycle(s.principal, s.library, true, input)
                    .await,
                Err(RequestError::Operation(
                    AcquisitionError::CalendarPlanningRejected
                ))
            );
            let read = owner
                .client()
                .inspect_calendar_schedule(s.principal, s.library, true, reference)
                .await
                .unwrap()
                .unwrap();
            assert!(read.position.is_none() && read.last.is_none() && read.checkpoint.is_none());
            owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn calendar_selected_occurrence_never_adopts_an_existing_manual_cycle() {
    use taviolo_runtime::persistence::acquisitions::DiscoveryCycleKey;
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let saved = c
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("calendar-manual-cycle").unwrap(),
                0,
                daily(CalendarCatchUp::All),
            )
            .await
            .unwrap();
        let reference = saved.schedule.reference;
        let manual = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse(&format!(
                    "ca.{}.{}.1",
                    reference.schedule.get(),
                    reference.revision
                ))
                .unwrap(),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        assert!(!manual.replayed);
        assert_eq!(
            c.plan_next_calendar_cycle(
                s.principal,
                s.library,
                true,
                CalendarDecisionInput {
                    schedule: reference,
                    previous: None,
                    observed_at: utc("2024-01-01T00:00:00Z"),
                    slots: NonZeroU16::MIN
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CalendarConflict))
        );
        let read = c
            .inspect_calendar_schedule(s.principal, s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read, saved.schedule);
        assert_eq!(
            c.inspect_discovery_cycle(s.principal, s.library, true, manual.cycle.id)
                .await
                .unwrap(),
            Some(manual.cycle)
        );
        owner.shutdown().await.unwrap();
    });
}
