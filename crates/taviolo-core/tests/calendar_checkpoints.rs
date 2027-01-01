use std::{
    cell::RefCell,
    num::{NonZeroU8, NonZeroU16, NonZeroU64},
};
use taviolo_core::subscriptions::{
    calendars::{
        CalendarBudget, CalendarCadence, CalendarCatchUp, CalendarCheckpointV1, CalendarDate,
        CalendarDefinition, CalendarError, CalendarFold, CalendarGap, CalendarOccurrence,
        CalendarResolution, CalendarResolutionKind, CalendarRules, CalendarSchedule, CalendarSlot,
        CalendarTime, CalendarZoneRef, continue_due_calendars, plan_due_calendars,
        restore_calendar_checkpoint_v1,
    },
    intervals::ScheduleRevisionRef,
};

fn budget(slots: u16) -> CalendarBudget {
    CalendarBudget {
        occurrences: NonZeroU8::MIN,
        slots: NonZeroU16::new(slots).unwrap(),
    }
}

fn date(day: u8) -> CalendarDate {
    CalendarDate::new(2024, 1, day).unwrap()
}

fn schedule(catch_up: CalendarCatchUp) -> CalendarSchedule<u8> {
    CalendarSchedule::new(
        ScheduleRevisionRef {
            schedule: 7,
            revision: NonZeroU64::MIN,
        },
        CalendarDefinition {
            anchor: date(1),
            time: CalendarTime::new(1, 30, 0).unwrap(),
            cadence: CalendarCadence::Daily {
                every: NonZeroU16::MIN,
            },
            zone: CalendarZoneRef::new("UTC", [1; 32]).unwrap(),
            catch_up,
            gap: CalendarGap::Skip,
            fold: CalendarFold::Both,
        },
    )
    .unwrap()
}

// Controlled civil classifications exercise real core selection and restoration.
// Resolve calls are recorded only to detect rescanning an already searched prefix.
struct Rules {
    zone: CalendarZoneRef,
    slots: Vec<CalendarSlot>,
    visited: RefCell<Vec<u64>>,
}

impl Rules {
    fn new(schedule: &CalendarSchedule<u8>, resolutions: &[CalendarResolution]) -> Self {
        Self {
            zone: schedule.definition().zone.clone(),
            slots: resolutions
                .iter()
                .enumerate()
                .map(|(i, resolution)| CalendarSlot {
                    date: date(u8::try_from(i + 1).unwrap()),
                    missing_month_day: false,
                    resolution: *resolution,
                })
                .collect(),
            visited: RefCell::new(Vec::new()),
        }
    }
}

impl CalendarRules for Rules {
    fn reference(&self) -> &CalendarZoneRef {
        &self.zone
    }
    fn latest_possible_tick(
        &self,
        _: &CalendarDefinition,
        _: i64,
    ) -> Result<Option<u64>, CalendarError> {
        Ok(self.slots.len().checked_sub(1).map(|n| n as u64))
    }
    fn resolve_slot(
        &self,
        _: &CalendarDefinition,
        tick: u64,
    ) -> Result<Option<CalendarSlot>, CalendarError> {
        self.visited.borrow_mut().push(tick);
        Ok(usize::try_from(tick)
            .ok()
            .and_then(|n| self.slots.get(n).copied()))
    }
}

#[test]
fn calendar_checkpoint_restores_the_second_fold_part_without_widening_the_cutoff() {
    let schedule = schedule(CalendarCatchUp::All);
    let rules = Rules::new(
        &schedule,
        &[
            CalendarResolution::Fold {
                earlier: 100,
                later: 120,
            },
            CalendarResolution::Exact { scheduled_for: 200 },
        ],
    );
    let first = plan_due_calendars(&schedule, &rules, 150, None, budget(4)).unwrap();
    assert_eq!(first.occurrences[0].scheduled_for, 100);
    let cursor = first.continuation.unwrap();
    let saved = cursor.checkpoint_v1();
    assert_eq!(
        saved,
        CalendarCheckpointV1 {
            schedule: schedule.clone(),
            cutoff: 150,
            through: 1,
            next: 0,
            part: 1,
            after: None,
        }
    );
    drop(cursor);
    let restored = restore_calendar_checkpoint_v1(&schedule, &rules, saved).unwrap();
    let second = continue_due_calendars(&schedule, &rules, restored, budget(4)).unwrap();
    assert_eq!(second.occurrences.len(), 1);
    assert_eq!(second.occurrences[0].scheduled_for, 120);
    assert_eq!(
        second.occurrences[0].resolution,
        CalendarResolutionKind::FoldLater
    );
    let end =
        continue_due_calendars(&schedule, &rules, second.continuation.unwrap(), budget(4)).unwrap();
    assert!(end.occurrences.is_empty());
    assert!(end.continuation.is_none());
    let fresh = plan_due_calendars(
        &schedule,
        &rules,
        250,
        Some(second.occurrences[0].position()),
        budget(4),
    )
    .unwrap();
    assert_eq!(fresh.occurrences[0].scheduled_for, 200);
}

#[test]
fn calendar_checkpoint_preserves_empty_forward_progress_without_rescanning_skipped_slots() {
    let schedule = schedule(CalendarCatchUp::All);
    let rules = Rules::new(
        &schedule,
        &[
            CalendarResolution::Gap {
                shifted_forward: 100,
            },
            CalendarResolution::Gap {
                shifted_forward: 200,
            },
            CalendarResolution::Exact { scheduled_for: 300 },
        ],
    );
    let first = plan_due_calendars(&schedule, &rules, 350, None, budget(1)).unwrap();
    assert!(first.occurrences.is_empty());
    assert_eq!(first.skipped_gap_slots, 1);
    let saved = first.continuation.unwrap().checkpoint_v1();
    assert_eq!(saved.next, 1);
    rules.visited.borrow_mut().clear();
    let restored = restore_calendar_checkpoint_v1(&schedule, &rules, saved).unwrap();
    let second = continue_due_calendars(&schedule, &rules, restored, budget(1)).unwrap();
    assert!(second.occurrences.is_empty());
    assert_eq!(second.examined_slots, 1);
    assert_eq!(*rules.visited.borrow(), [1]);
    let saved = second.continuation.unwrap().checkpoint_v1();
    assert_eq!(saved.next, 2);
    let restored = restore_calendar_checkpoint_v1(&schedule, &rules, saved).unwrap();
    let third = continue_due_calendars(&schedule, &rules, restored, budget(1)).unwrap();
    assert_eq!(third.occurrences[0].tick, 2);
    assert_eq!(third.occurrences[0].scheduled_for, 300);
}

#[test]
fn calendar_checkpoint_restores_bounded_latest_search_in_its_original_direction() {
    let schedule = schedule(CalendarCatchUp::Latest);
    let rules = Rules::new(
        &schedule,
        &[
            CalendarResolution::Exact { scheduled_for: 100 },
            CalendarResolution::Exact { scheduled_for: 200 },
            CalendarResolution::Exact { scheduled_for: 300 },
            CalendarResolution::Exact { scheduled_for: 400 },
        ],
    );
    let first = plan_due_calendars(&schedule, &rules, 250, None, budget(1)).unwrap();
    assert!(first.occurrences.is_empty());
    let saved = first.continuation.unwrap().checkpoint_v1();
    assert_eq!(
        (saved.next, saved.through, saved.cutoff, saved.part),
        (2, 3, 250, 0)
    );
    rules.visited.borrow_mut().clear();
    let restored = restore_calendar_checkpoint_v1(&schedule, &rules, saved).unwrap();
    let second = continue_due_calendars(&schedule, &rules, restored, budget(1)).unwrap();
    assert!(second.occurrences.is_empty());
    assert_eq!(*rules.visited.borrow(), [2]);
    let restored = restore_calendar_checkpoint_v1(
        &schedule,
        &rules,
        second.continuation.unwrap().checkpoint_v1(),
    )
    .unwrap();
    let third = continue_due_calendars(&schedule, &rules, restored, budget(1)).unwrap();
    assert_eq!(third.occurrences.len(), 1);
    assert_eq!(third.occurrences[0].tick, 1);
    assert_eq!(third.occurrences[0].scheduled_for, 200);
    assert_eq!(
        third.coalesced_before,
        Some(third.occurrences[0].position())
    );
    assert!(third.continuation.is_none());
}

#[test]
fn calendar_checkpoint_keeps_the_original_committed_boundary_after_yielding_another_fold_part() {
    let schedule = schedule(CalendarCatchUp::All);
    let rules = Rules::new(
        &schedule,
        &[
            CalendarResolution::Fold {
                earlier: 100,
                later: 120,
            },
            CalendarResolution::Exact { scheduled_for: 200 },
        ],
    );
    let original = CalendarOccurrence {
        reference: schedule.reference(),
        tick: 0,
        date: date(1),
        scheduled_for: 100,
        resolution: CalendarResolutionKind::FoldEarlier,
        month_clamped: false,
    }
    .position();
    let first = plan_due_calendars(&schedule, &rules, 250, Some(original), budget(1)).unwrap();
    assert_eq!(first.occurrences[0].scheduled_for, 120);
    let saved = first.continuation.unwrap().checkpoint_v1();
    assert_eq!(saved.after, Some(original));
    assert_eq!((saved.next, saved.part), (1, 0));
    let restored = restore_calendar_checkpoint_v1(&schedule, &rules, saved).unwrap();
    let second = continue_due_calendars(&schedule, &rules, restored, budget(1)).unwrap();
    assert_eq!(second.occurrences[0].scheduled_for, 200);
}

#[test]
fn calendar_checkpoint_restoration_requires_the_full_definition_and_exact_rules() {
    let schedule = schedule(CalendarCatchUp::All);
    let rules = Rules::new(
        &schedule,
        &[
            CalendarResolution::Exact { scheduled_for: 100 },
            CalendarResolution::Exact { scheduled_for: 200 },
        ],
    );
    let saved = plan_due_calendars(&schedule, &rules, 250, None, budget(1))
        .unwrap()
        .continuation
        .unwrap()
        .checkpoint_v1();
    let mut definition = schedule.definition().clone();
    definition.time = CalendarTime::new(2, 30, 0).unwrap();
    let changed = CalendarSchedule::new(schedule.reference(), definition).unwrap();
    assert_eq!(
        restore_calendar_checkpoint_v1(&changed, &rules, saved.clone()),
        Err(CalendarError::ChangedSchedule)
    );
    let changed_rules = Rules {
        zone: CalendarZoneRef::new("UTC", [2; 32]).unwrap(),
        ..rules
    };
    assert_eq!(
        restore_calendar_checkpoint_v1(&schedule, &changed_rules, saved),
        Err(CalendarError::ChangedRules)
    );
}

#[test]
fn calendar_checkpoint_restoration_refuses_inconsistent_bounds_and_fold_parts() {
    let schedule = schedule(CalendarCatchUp::All);
    let rules = Rules::new(
        &schedule,
        &[
            CalendarResolution::Exact { scheduled_for: 100 },
            CalendarResolution::Fold {
                earlier: 200,
                later: 220,
            },
            CalendarResolution::Exact { scheduled_for: 300 },
        ],
    );
    let valid = plan_due_calendars(&schedule, &rules, 250, None, budget(1))
        .unwrap()
        .continuation
        .unwrap()
        .checkpoint_v1();
    for (through, next, part) in [(3, 1, 0), (2, 3, 0), (2, 1, 2), (2, 0, 1)] {
        let saved = CalendarCheckpointV1 {
            through,
            next,
            part,
            ..valid.clone()
        };
        assert_eq!(
            restore_calendar_checkpoint_v1(&schedule, &rules, saved),
            Err(CalendarError::InvalidCheckpoint)
        );
    }
    let saved = CalendarCheckpointV1 {
        cutoff: -1,
        ..valid.clone()
    };
    assert_eq!(
        restore_calendar_checkpoint_v1(&schedule, &rules, saved),
        Err(CalendarError::InvalidTime)
    );
    let saved = CalendarCheckpointV1 {
        cutoff: 150,
        next: 1,
        part: 1,
        ..valid
    };
    assert_eq!(
        restore_calendar_checkpoint_v1(&schedule, &rules, saved),
        Err(CalendarError::InvalidCheckpoint)
    );
}

#[test]
fn calendar_checkpoint_restoration_revalidates_the_original_position_and_forward_boundary() {
    let schedule = schedule(CalendarCatchUp::All);
    let rules = Rules::new(
        &schedule,
        &[
            CalendarResolution::Exact { scheduled_for: 100 },
            CalendarResolution::Exact { scheduled_for: 200 },
            CalendarResolution::Exact { scheduled_for: 300 },
        ],
    );
    let original = CalendarOccurrence {
        reference: schedule.reference(),
        tick: 0,
        date: date(1),
        scheduled_for: 100,
        resolution: CalendarResolutionKind::Exact,
        month_clamped: false,
    }
    .position();
    let valid = plan_due_calendars(&schedule, &rules, 350, Some(original), budget(1))
        .unwrap()
        .continuation
        .unwrap()
        .checkpoint_v1();
    let mut changed = original;
    changed.occurrence.scheduled_for = 101;
    let saved = CalendarCheckpointV1 {
        after: Some(changed),
        ..valid.clone()
    };
    assert_eq!(
        restore_calendar_checkpoint_v1(&schedule, &rules, saved),
        Err(CalendarError::InvalidPosition)
    );
    let saved = CalendarCheckpointV1 {
        next: 0,
        part: 0,
        ..valid
    };
    assert_eq!(
        restore_calendar_checkpoint_v1(&schedule, &rules, saved),
        Err(CalendarError::InvalidCheckpoint)
    );
}

#[test]
fn calendar_checkpoint_latest_restoration_cannot_change_direction_or_cross_the_committed_boundary()
{
    let schedule = schedule(CalendarCatchUp::Latest);
    let rules = Rules::new(
        &schedule,
        &[
            CalendarResolution::Exact { scheduled_for: 100 },
            CalendarResolution::Exact { scheduled_for: 200 },
            CalendarResolution::Exact { scheduled_for: 300 },
            CalendarResolution::Exact { scheduled_for: 400 },
        ],
    );
    let original = CalendarOccurrence {
        reference: schedule.reference(),
        tick: 1,
        date: date(2),
        scheduled_for: 200,
        resolution: CalendarResolutionKind::Exact,
        month_clamped: false,
    }
    .position();
    let valid = plan_due_calendars(&schedule, &rules, 350, Some(original), budget(1))
        .unwrap()
        .continuation
        .unwrap()
        .checkpoint_v1();
    assert_eq!((valid.next, valid.part), (2, 0));
    for (next, part) in [(0, 0), (2, 1)] {
        let saved = CalendarCheckpointV1 {
            next,
            part,
            ..valid.clone()
        };
        assert_eq!(
            restore_calendar_checkpoint_v1(&schedule, &rules, saved),
            Err(CalendarError::InvalidCheckpoint)
        );
    }
    let restored = restore_calendar_checkpoint_v1(&schedule, &rules, valid).unwrap();
    let next = continue_due_calendars(&schedule, &rules, restored, budget(1)).unwrap();
    assert_eq!(next.occurrences[0].tick, 2);
    assert_eq!(next.occurrences[0].scheduled_for, 300);
}
