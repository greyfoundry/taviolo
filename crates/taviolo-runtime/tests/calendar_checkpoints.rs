use std::num::{NonZeroU8, NonZeroU16, NonZeroU64};
use taviolo_core::subscriptions::{
    calendars::{
        CalendarBudget, CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition,
        CalendarFold, CalendarGap, CalendarMonthOverflow, CalendarResolutionKind, CalendarRules,
        CalendarSchedule, CalendarTime, continue_due_calendars, plan_due_calendars,
        restore_calendar_checkpoint_v1,
    },
    intervals::ScheduleRevisionRef,
};
use taviolo_runtime::execution::calendar::BundledCalendarRules;

fn utc(value: &str) -> i64 {
    time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
        .unwrap()
        .unix_timestamp()
}

fn budget() -> CalendarBudget {
    CalendarBudget {
        occurrences: NonZeroU8::MIN,
        slots: NonZeroU16::MIN,
    }
}

fn schedule(rules: &BundledCalendarRules) -> CalendarSchedule<u8> {
    CalendarSchedule::new(
        ScheduleRevisionRef {
            schedule: 7,
            revision: NonZeroU64::MIN,
        },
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
    )
    .unwrap()
}

#[test]
fn calendar_checkpoint_reload_of_bundled_new_york_rules_keeps_the_second_fold_occurrence() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    let schedule = schedule(&rules);
    let first = plan_due_calendars(
        &schedule,
        &rules,
        utc("2024-11-03T07:00:00Z"),
        None,
        budget(),
    )
    .unwrap();
    assert_eq!(
        first.occurrences[0].scheduled_for,
        utc("2024-11-03T05:30:00Z")
    );
    assert_eq!(
        first.occurrences[0].resolution,
        CalendarResolutionKind::FoldEarlier
    );
    let saved = first.continuation.unwrap().checkpoint_v1();
    drop(rules);
    let reloaded = BundledCalendarRules::load("America/New_York").unwrap();
    let cursor = restore_calendar_checkpoint_v1(&schedule, &reloaded, saved).unwrap();
    let second = continue_due_calendars(&schedule, &reloaded, cursor, budget()).unwrap();
    assert_eq!(second.occurrences.len(), 1);
    assert_eq!(
        second.occurrences[0].scheduled_for,
        utc("2024-11-03T06:30:00Z")
    );
    assert_eq!(
        second.occurrences[0].resolution,
        CalendarResolutionKind::FoldLater
    );
    assert_eq!(first.occurrences[0].tick, second.occurrences[0].tick);
    assert_ne!(
        first.occurrences[0].position(),
        second.occurrences[0].position()
    );
}

#[test]
fn calendar_checkpoint_reload_does_not_make_a_later_fold_part_due_in_the_original_window() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    let schedule = schedule(&rules);
    let first = plan_due_calendars(
        &schedule,
        &rules,
        utc("2024-11-03T05:45:00Z"),
        None,
        budget(),
    )
    .unwrap();
    assert_eq!(
        first.occurrences[0].scheduled_for,
        utc("2024-11-03T05:30:00Z")
    );
    let saved = first.continuation.unwrap().checkpoint_v1();
    assert_eq!(saved.part, 1);
    let reloaded = BundledCalendarRules::load("America/New_York").unwrap();
    let cursor = restore_calendar_checkpoint_v1(&schedule, &reloaded, saved).unwrap();
    let end = continue_due_calendars(&schedule, &reloaded, cursor, budget()).unwrap();
    assert!(end.occurrences.is_empty());
    assert!(end.continuation.is_none());
    let later = plan_due_calendars(
        &schedule,
        &reloaded,
        utc("2024-11-03T06:45:00Z"),
        Some(first.occurrences[0].position()),
        budget(),
    )
    .unwrap();
    assert_eq!(
        later.occurrences[0].scheduled_for,
        utc("2024-11-03T06:30:00Z")
    );
}

#[test]
fn calendar_checkpoint_reload_retains_bounded_progress_when_every_selected_month_day_is_missing() {
    let rules = BundledCalendarRules::load("UTC").unwrap();
    let mut definition = schedule(&rules).definition().clone();
    definition.anchor = CalendarDate::new(2024, 4, 30).unwrap();
    definition.cadence = CalendarCadence::Monthly {
        every: NonZeroU16::new(12).unwrap(),
        day: 31,
        missing: CalendarMonthOverflow::Skip,
    };
    let schedule = CalendarSchedule::new(
        ScheduleRevisionRef {
            schedule: 8,
            revision: NonZeroU64::MIN,
        },
        definition,
    )
    .unwrap();
    let first = plan_due_calendars(
        &schedule,
        &rules,
        utc("2050-05-01T00:00:00Z"),
        None,
        budget(),
    )
    .unwrap();
    assert!(first.occurrences.is_empty());
    assert_eq!((first.examined_slots, first.skipped_month_slots), (1, 1));
    let saved = first.continuation.unwrap().checkpoint_v1();
    assert_eq!(saved.next, 1);
    drop(rules);
    let reloaded = BundledCalendarRules::load("UTC").unwrap();
    let cursor = restore_calendar_checkpoint_v1(&schedule, &reloaded, saved).unwrap();
    let second = continue_due_calendars(&schedule, &reloaded, cursor, budget()).unwrap();
    assert!(second.occurrences.is_empty());
    assert_eq!((second.examined_slots, second.skipped_month_slots), (1, 1));
    assert_eq!(second.continuation.unwrap().checkpoint_v1().next, 2);
}
