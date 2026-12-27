use std::num::{NonZeroU8, NonZeroU32, NonZeroU64};
use taviolo_core::subscriptions::intervals::{
    IntervalCatchUp, IntervalError, IntervalPosition, IntervalSchedule, ScheduleRevisionRef,
    continue_due_intervals, plan_due_intervals,
};

#[test]
fn anchored_catch_up_pages_keep_the_original_finite_cutoff() {
    let reference = ScheduleRevisionRef {
        schedule: 7_u8,
        revision: NonZeroU64::MIN,
    };
    let schedule = IntervalSchedule::new(
        reference,
        100,
        NonZeroU32::new(10).unwrap(),
        IntervalCatchUp::All,
    )
    .unwrap();
    let first = plan_due_intervals(&schedule, 135, None, NonZeroU8::new(2).unwrap()).unwrap();
    assert_eq!(
        first
            .occurrences
            .iter()
            .map(|o| (o.tick, o.scheduled_for))
            .collect::<Vec<_>>(),
        [(0, 100), (1, 110)]
    );
    let final_page = continue_due_intervals(
        &schedule,
        first.continuation.unwrap(),
        NonZeroU8::new(2).unwrap(),
    )
    .unwrap();
    assert_eq!(
        final_page
            .occurrences
            .iter()
            .map(|o| (o.tick, o.scheduled_for))
            .collect::<Vec<_>>(),
        [(2, 120), (3, 130)]
    );
    assert!(final_page.continuation.is_none());
}

fn reference(id: u8, revision: u64) -> ScheduleRevisionRef<u8> {
    ScheduleRevisionRef {
        schedule: id,
        revision: NonZeroU64::new(revision).unwrap(),
    }
}
fn schedule(anchor: i64, seconds: u32, mode: IntervalCatchUp) -> IntervalSchedule<u8> {
    IntervalSchedule::new(
        reference(1, 1),
        anchor,
        NonZeroU32::new(seconds).unwrap(),
        mode,
    )
    .unwrap()
}

#[test]
fn committed_ticks_keep_the_anchor_instead_of_drifting_from_observation_time() {
    let schedule = schedule(100, 10, IntervalCatchUp::All);
    let previous = IntervalPosition {
        reference: reference(1, 1),
        tick: 1,
    };
    let page = plan_due_intervals(&schedule, 149, Some(previous), NonZeroU8::MAX).unwrap();
    assert_eq!(
        page.occurrences
            .iter()
            .map(|o| (o.tick, o.scheduled_for))
            .collect::<Vec<_>>(),
        [(2, 120), (3, 130), (4, 140)]
    );
    assert!(
        page.occurrences
            .iter()
            .all(|o| o.reference == previous.reference)
    );
    assert_eq!(page.skipped_due, 0);
    assert!(page.continuation.is_none());
}

#[test]
fn latest_due_is_explicit_and_explains_every_omitted_occurrence() {
    let schedule = schedule(100, 10, IntervalCatchUp::Latest);
    let page = plan_due_intervals(
        &schedule,
        155,
        Some(IntervalPosition {
            reference: reference(1, 1),
            tick: 1,
        }),
        NonZeroU8::MIN,
    )
    .unwrap();
    assert_eq!(
        page.occurrences
            .iter()
            .map(|o| (o.tick, o.scheduled_for))
            .collect::<Vec<_>>(),
        [(5, 150)]
    );
    assert_eq!(page.skipped_due, 3);
    assert!(page.continuation.is_none());
    let first = plan_due_intervals(&schedule, 155, None, NonZeroU8::MIN).unwrap();
    assert_eq!(first.skipped_due, 5);
    let empty = plan_due_intervals(
        &schedule,
        159,
        Some(IntervalPosition {
            reference: reference(1, 1),
            tick: 5,
        }),
        NonZeroU8::MIN,
    )
    .unwrap();
    assert!(empty.occurrences.is_empty());
    assert_eq!(empty.skipped_due, 0);
    assert!(empty.continuation.is_none());
}

#[test]
fn before_anchor_exact_boundaries_and_clock_rollback_never_rewind_a_position() {
    let schedule = schedule(10, 10, IntervalCatchUp::All);
    assert!(
        plan_due_intervals(&schedule, 9, None, NonZeroU8::MAX)
            .unwrap()
            .occurrences
            .is_empty()
    );
    let first = plan_due_intervals(&schedule, 10, None, NonZeroU8::MAX).unwrap();
    assert_eq!(first.occurrences[0].scheduled_for, 10);
    let position = IntervalPosition {
        reference: reference(1, 1),
        tick: 5,
    };
    for now in [0, 9, 10, 35, 60, 69] {
        assert!(
            plan_due_intervals(&schedule, now, Some(position), NonZeroU8::MAX)
                .unwrap()
                .occurrences
                .is_empty()
        );
    }
    let next = plan_due_intervals(&schedule, 70, Some(position), NonZeroU8::MAX).unwrap();
    assert_eq!(
        next.occurrences
            .iter()
            .map(|o| (o.tick, o.scheduled_for))
            .collect::<Vec<_>>(),
        [(6, 70)]
    );
}

#[test]
fn stale_revision_and_changed_continuation_body_require_explicit_replanning() {
    let original = schedule(100, 10, IntervalCatchUp::All);
    for foreign in [reference(2, 1), reference(1, 2)] {
        assert!(matches!(
            plan_due_intervals(
                &original,
                135,
                Some(IntervalPosition {
                    reference: foreign,
                    tick: 1
                }),
                NonZeroU8::MIN
            ),
            Err(IntervalError::ChangedSchedule)
        ));
    }
    let cursor = plan_due_intervals(&original, 135, None, NonZeroU8::MIN)
        .unwrap()
        .continuation
        .unwrap();
    for changed in [
        IntervalSchedule::new(
            reference(1, 2),
            100,
            NonZeroU32::new(10).unwrap(),
            IntervalCatchUp::All,
        )
        .unwrap(),
        schedule(101, 10, IntervalCatchUp::All),
        schedule(100, 11, IntervalCatchUp::All),
        schedule(100, 10, IntervalCatchUp::Latest),
    ] {
        assert!(matches!(
            continue_due_intervals(&changed, cursor, NonZeroU8::MIN),
            Err(IntervalError::ChangedSchedule)
        ));
    }
}

#[test]
fn negative_time_and_unrepresentable_recorded_positions_are_rejected() {
    assert!(matches!(
        IntervalSchedule::new(reference(1, 1), -1, NonZeroU32::MIN, IntervalCatchUp::All),
        Err(IntervalError::InvalidTime)
    ));
    let schedule = schedule(0, 2, IntervalCatchUp::All);
    assert!(matches!(
        plan_due_intervals(&schedule, -1, None, NonZeroU8::MIN),
        Err(IntervalError::InvalidTime)
    ));
    for tick in [i64::MAX as u64, u64::MAX] {
        assert!(matches!(
            plan_due_intervals(
                &schedule,
                0,
                Some(IntervalPosition {
                    reference: reference(1, 1),
                    tick
                }),
                NonZeroU8::MIN
            ),
            Err(IntervalError::InvalidPosition)
        ));
    }
}

#[test]
fn timestamp_and_packet_limits_do_not_overflow_or_allocate_the_entire_backlog() {
    let near_end = schedule(i64::MAX - 1, 1, IntervalCatchUp::All);
    let end = plan_due_intervals(&near_end, i64::MAX, None, NonZeroU8::MAX).unwrap();
    assert_eq!(
        end.occurrences
            .iter()
            .map(|o| o.scheduled_for)
            .collect::<Vec<_>>(),
        [i64::MAX - 1, i64::MAX]
    );
    assert!(end.continuation.is_none());
    let every_second = schedule(0, 1, IntervalCatchUp::All);
    let huge = plan_due_intervals(&every_second, i64::MAX, None, NonZeroU8::MAX).unwrap();
    assert_eq!(huge.occurrences.len(), 255);
    assert_eq!(huge.occurrences.last().unwrap().tick, 254);
    assert!(huge.continuation.is_some());
    let final_tick = plan_due_intervals(
        &every_second,
        i64::MAX,
        Some(IntervalPosition {
            reference: reference(1, 1),
            tick: i64::MAX as u64 - 1,
        }),
        NonZeroU8::MAX,
    )
    .unwrap();
    assert_eq!(final_tick.occurrences.len(), 1);
    assert_eq!(final_tick.occurrences[0].scheduled_for, i64::MAX);
    assert!(final_tick.continuation.is_none());
    let long = schedule(0, u32::MAX, IntervalCatchUp::All);
    assert_eq!(
        plan_due_intervals(&long, i64::MAX, None, NonZeroU8::MAX)
            .unwrap()
            .occurrences
            .len(),
        255
    );
}

#[test]
fn repeated_uncommitted_preview_and_copied_continuations_are_deterministic() {
    let schedule = schedule(0, 3, IntervalCatchUp::All);
    let first = plan_due_intervals(&schedule, 20, None, NonZeroU8::new(2).unwrap()).unwrap();
    assert_eq!(
        plan_due_intervals(&schedule, 20, None, NonZeroU8::new(2).unwrap()).unwrap(),
        first
    );
    let cursor = first.continuation.unwrap();
    let later = plan_due_intervals(&schedule, 1000, None, NonZeroU8::new(2).unwrap()).unwrap();
    assert!(later.continuation.is_some());
    let page = continue_due_intervals(&schedule, cursor, NonZeroU8::MAX).unwrap();
    assert_eq!(
        page,
        continue_due_intervals(&schedule, cursor, NonZeroU8::MAX).unwrap()
    );
    assert_eq!(page.occurrences.last().unwrap().scheduled_for, 18);
    assert!(page.continuation.is_none());
}

#[test]
fn small_domains_match_independent_enumeration_across_every_bounded_page() {
    for anchor in 0..=3 {
        for seconds in 1..=4 {
            for now in 0..=20 {
                for previous in 0..=9 {
                    let position = if previous == 0 {
                        None
                    } else {
                        Some(IntervalPosition {
                            reference: reference(1, 1),
                            tick: previous - 1,
                        })
                    };
                    let expected = (0_u64..=20)
                        .filter(|tick| position.is_none_or(|p| *tick > p.tick))
                        .filter_map(|tick| {
                            let time = anchor + tick as i64 * i64::from(seconds);
                            (time <= now).then_some((tick, time))
                        })
                        .collect::<Vec<_>>();
                    let schedule = schedule(anchor, seconds, IntervalCatchUp::All);
                    let mut page =
                        plan_due_intervals(&schedule, now, position, NonZeroU8::new(3).unwrap())
                            .unwrap();
                    let mut actual = Vec::new();
                    let mut packets = 0;
                    loop {
                        packets += 1;
                        assert!(
                            packets <= 8,
                            "a finite small sweep must exhaust within eight packets"
                        );
                        assert!(page.occurrences.len() <= 3);
                        assert_eq!(page.skipped_due, 0);
                        actual.extend(page.occurrences.iter().map(|o| (o.tick, o.scheduled_for)));
                        let Some(cursor) = page.continuation else {
                            break;
                        };
                        page =
                            continue_due_intervals(&schedule, cursor, NonZeroU8::new(3).unwrap())
                                .unwrap();
                    }
                    assert_eq!(actual, expected);
                }
            }
        }
    }
}
