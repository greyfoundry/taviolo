use std::num::{NonZeroU8, NonZeroU16, NonZeroU64};
use taviolo_core::subscriptions::{
    calendars::{
        CalendarBudget, CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition,
        CalendarError, CalendarFold, CalendarGap, CalendarMonthOverflow, CalendarOccurrence,
        CalendarResolutionKind, CalendarRules, CalendarSchedule, CalendarTime, CalendarWeekdays,
        CalendarZoneRef, continue_due_calendars, plan_due_calendars,
    },
    intervals::ScheduleRevisionRef,
};
use taviolo_runtime::execution::calendar::BundledCalendarRules;

fn utc(text: &str) -> i64 {
    time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
        .unwrap()
        .unix_timestamp()
}

fn budget(rows: u8, slots: u16) -> CalendarBudget {
    CalendarBudget {
        occurrences: NonZeroU8::new(rows).unwrap(),
        slots: NonZeroU16::new(slots).unwrap(),
    }
}

fn definition(
    rules: &BundledCalendarRules,
    date: (u16, u8, u8),
    clock: (u8, u8),
) -> CalendarDefinition {
    CalendarDefinition {
        anchor: CalendarDate::new(date.0, date.1, date.2).unwrap(),
        time: CalendarTime::new(clock.0, clock.1, 0).unwrap(),
        cadence: CalendarCadence::Daily {
            every: NonZeroU16::new(1).unwrap(),
        },
        zone: rules.reference().clone(),
        catch_up: CalendarCatchUp::All,
        gap: CalendarGap::Skip,
        fold: CalendarFold::Both,
    }
}

fn make_schedule(definition: CalendarDefinition) -> CalendarSchedule<u8> {
    CalendarSchedule::new(
        ScheduleRevisionRef {
            schedule: 5,
            revision: NonZeroU64::new(1).unwrap(),
        },
        definition,
    )
    .unwrap()
}

fn collect(
    schedule: &CalendarSchedule<u8>,
    rules: &BundledCalendarRules,
    cutoff: i64,
    bounds: CalendarBudget,
) -> Vec<CalendarOccurrence<u8>> {
    let mut page = plan_due_calendars(schedule, rules, cutoff, None, bounds).unwrap();
    let mut rows = page.occurrences;
    let mut pages = 0;
    while let Some(cursor) = page.continuation {
        pages += 1;
        assert!(
            pages < 100,
            "small owned fixture must finish its bounded sweep"
        );
        page = continue_due_calendars(schedule, rules, cursor, bounds).unwrap();
        rows.extend(page.occurrences);
    }
    rows
}

fn times(rows: &[CalendarOccurrence<u8>]) -> Vec<i64> {
    rows.iter().map(|r| r.scheduled_for).collect()
}

#[test]
fn calendar_new_york_gap_skip_retains_the_original_daily_wall_clock_anchor() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    let rows = collect(
        &make_schedule(definition(&rules, (2024, 3, 9), (2, 30))),
        &rules,
        utc("2024-03-11T08:00:00Z"),
        budget(8, 8),
    );
    assert_eq!(
        times(&rows),
        [utc("2024-03-09T07:30:00Z"), utc("2024-03-11T06:30:00Z")]
    );
    assert_eq!(rows.iter().map(|r| r.tick).collect::<Vec<_>>(), [0, 2]);
}

#[test]
fn calendar_new_york_shift_forward_does_not_shift_later_daily_occurrences() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    let mut def = definition(&rules, (2024, 3, 9), (2, 30));
    def.gap = CalendarGap::ShiftForward;
    let rows = collect(
        &make_schedule(def),
        &rules,
        utc("2024-03-11T08:00:00Z"),
        budget(8, 8),
    );
    assert_eq!(
        times(&rows),
        [
            utc("2024-03-09T07:30:00Z"),
            utc("2024-03-10T07:30:00Z"),
            utc("2024-03-11T06:30:00Z")
        ]
    );
    assert_eq!(rows[1].resolution, CalendarResolutionKind::GapShifted);
}

#[test]
fn calendar_gap_rejection_waits_for_the_relevant_slot_instead_of_rejecting_lookahead() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    let mut def = definition(&rules, (2024, 3, 9), (2, 30));
    def.gap = CalendarGap::Reject;
    let schedule = make_schedule(def);
    assert_eq!(
        times(&collect(
            &schedule,
            &rules,
            utc("2024-03-09T08:00:00Z"),
            budget(8, 8)
        )),
        [utc("2024-03-09T07:30:00Z")]
    );
    assert_eq!(
        plan_due_calendars(
            &schedule,
            &rules,
            utc("2024-03-10T08:00:00Z"),
            None,
            budget(8, 8)
        ),
        Err(CalendarError::GapRejected)
    );
}

#[test]
fn calendar_new_york_fold_earlier_later_and_both_keep_the_distinct_instants() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    for (policy, expected) in [
        (CalendarFold::Earlier, vec![utc("2024-11-03T05:30:00Z")]),
        (CalendarFold::Later, vec![utc("2024-11-03T06:30:00Z")]),
        (
            CalendarFold::Both,
            vec![utc("2024-11-03T05:30:00Z"), utc("2024-11-03T06:30:00Z")],
        ),
    ] {
        let mut def = definition(&rules, (2024, 11, 3), (1, 30));
        def.fold = policy;
        let rows = collect(
            &make_schedule(def),
            &rules,
            utc("2024-11-03T08:00:00Z"),
            budget(8, 8),
        );
        assert_eq!(times(&rows), expected);
    }
}

#[test]
fn calendar_fold_rejection_has_no_implicit_earlier_or_later_fallback() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    let mut def = definition(&rules, (2024, 11, 3), (1, 30));
    def.fold = CalendarFold::Reject;
    let schedule = make_schedule(def);
    assert!(collect(&schedule, &rules, utc("2024-11-03T05:00:00Z"), budget(4, 4)).is_empty());
    assert_eq!(
        plan_due_calendars(
            &schedule,
            &rules,
            utc("2024-11-03T06:00:00Z"),
            None,
            budget(4, 4)
        ),
        Err(CalendarError::FoldRejected)
    );
}

#[test]
fn calendar_fold_cursor_preserves_the_second_part_and_a_fresh_plan_does_not_repeat_it() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    let schedule = make_schedule(definition(&rules, (2024, 11, 3), (1, 30)));
    let first = plan_due_calendars(
        &schedule,
        &rules,
        utc("2024-11-03T08:00:00Z"),
        None,
        budget(1, 1),
    )
    .unwrap();
    let second =
        continue_due_calendars(&schedule, &rules, first.continuation.unwrap(), budget(1, 1))
            .unwrap();
    assert_eq!(times(&first.occurrences), [utc("2024-11-03T05:30:00Z")]);
    assert_eq!(times(&second.occurrences), [utc("2024-11-03T06:30:00Z")]);
    let later = plan_due_calendars(
        &schedule,
        &rules,
        utc("2024-11-04T08:00:00Z"),
        Some(second.occurrences[0].position()),
        budget(4, 4),
    )
    .unwrap();
    assert_eq!(times(&later.occurrences), [utc("2024-11-04T06:30:00Z")]);
}

#[test]
fn calendar_london_gap_and_fold_use_the_selected_regional_rules() {
    let rules = BundledCalendarRules::load("Europe/London").unwrap();
    let mut gap = definition(&rules, (2024, 3, 30), (1, 30));
    gap.gap = CalendarGap::ShiftForward;
    assert_eq!(
        times(&collect(
            &make_schedule(gap),
            &rules,
            utc("2024-04-01T02:00:00Z"),
            budget(8, 8)
        )),
        [
            utc("2024-03-30T01:30:00Z"),
            utc("2024-03-31T01:30:00Z"),
            utc("2024-04-01T00:30:00Z")
        ]
    );
    assert_eq!(
        times(&collect(
            &make_schedule(definition(&rules, (2024, 10, 27), (1, 30))),
            &rules,
            utc("2024-10-27T03:00:00Z"),
            budget(8, 8)
        )),
        [utc("2024-10-27T00:30:00Z"), utc("2024-10-27T01:30:00Z")]
    );
}

#[test]
fn calendar_lord_howe_supports_half_hour_gaps_and_folds_without_hour_assumptions() {
    let rules = BundledCalendarRules::load("Australia/Lord_Howe").unwrap();
    let mut gap = definition(&rules, (2024, 10, 6), (2, 15));
    gap.gap = CalendarGap::ShiftForward;
    assert_eq!(
        times(&collect(
            &make_schedule(gap),
            &rules,
            utc("2024-10-05T17:00:00Z"),
            budget(8, 8)
        )),
        [utc("2024-10-05T15:45:00Z")]
    );
    assert_eq!(
        times(&collect(
            &make_schedule(definition(&rules, (2024, 4, 7), (1, 45))),
            &rules,
            utc("2024-04-06T17:00:00Z"),
            budget(8, 8)
        )),
        [utc("2024-04-06T14:45:00Z"), utc("2024-04-06T15:15:00Z")]
    );
}

#[test]
fn calendar_apia_skipped_date_keeps_original_slot_ids_even_when_shifted_instants_tie() {
    let rules = BundledCalendarRules::load("Pacific/Apia").unwrap();
    let def = definition(&rules, (2011, 12, 29), (12, 0));
    let skipped = collect(
        &make_schedule(def.clone()),
        &rules,
        utc("2011-12-31T00:00:00Z"),
        budget(1, 1),
    );
    assert_eq!(
        times(&skipped),
        [utc("2011-12-29T22:00:00Z"), utc("2011-12-30T22:00:00Z")]
    );
    assert_eq!(skipped.iter().map(|r| r.tick).collect::<Vec<_>>(), [0, 2]);
    let mut shifted = def;
    shifted.gap = CalendarGap::ShiftForward;
    let rows = collect(
        &make_schedule(shifted),
        &rules,
        utc("2011-12-31T00:00:00Z"),
        budget(1, 1),
    );
    assert_eq!(
        times(&rows),
        [
            utc("2011-12-29T22:00:00Z"),
            utc("2011-12-30T22:00:00Z"),
            utc("2011-12-30T22:00:00Z")
        ]
    );
    assert_ne!(rows[1].position(), rows[2].position());
}

#[test]
fn calendar_weekly_selection_keeps_the_original_week_phase_and_partial_first_week() {
    let rules = BundledCalendarRules::load("UTC").unwrap();
    let mut def = definition(&rules, (2024, 2, 28), (11, 0));
    def.cadence = CalendarCadence::Weekly {
        every: NonZeroU16::new(2).unwrap(),
        days: CalendarWeekdays::new((1 << 1) | (1 << 4)).unwrap(),
    };
    assert_eq!(
        times(&collect(
            &make_schedule(def),
            &rules,
            utc("2024-03-27T00:00:00Z"),
            budget(2, 2)
        )),
        [
            utc("2024-03-01T11:00:00Z"),
            utc("2024-03-12T11:00:00Z"),
            utc("2024-03-15T11:00:00Z"),
            utc("2024-03-26T11:00:00Z")
        ]
    );
}

#[test]
fn calendar_monthly_missing_day_skip_and_clamp_do_not_drift_after_february() {
    let rules = BundledCalendarRules::load("UTC").unwrap();
    for (missing, expected) in [
        (
            CalendarMonthOverflow::Skip,
            vec![
                "2024-01-31T12:00:00Z",
                "2024-03-31T12:00:00Z",
                "2024-05-31T12:00:00Z",
            ],
        ),
        (
            CalendarMonthOverflow::LastDay,
            vec![
                "2024-01-31T12:00:00Z",
                "2024-02-29T12:00:00Z",
                "2024-03-31T12:00:00Z",
                "2024-04-30T12:00:00Z",
                "2024-05-31T12:00:00Z",
            ],
        ),
    ] {
        let mut def = definition(&rules, (2024, 1, 31), (12, 0));
        def.cadence = CalendarCadence::Monthly {
            every: NonZeroU16::new(1).unwrap(),
            day: 31,
            missing,
        };
        let rows = collect(
            &make_schedule(def),
            &rules,
            utc("2024-05-31T13:00:00Z"),
            budget(1, 1),
        );
        assert_eq!(
            times(&rows),
            expected.into_iter().map(utc).collect::<Vec<_>>()
        );
        assert_eq!(
            rows.iter().filter(|r| r.month_clamped).count(),
            usize::from(missing == CalendarMonthOverflow::LastDay) * 2
        );
    }
}

#[test]
fn calendar_monthly_period_and_anchor_exclude_earlier_days_without_resetting_phase() {
    let rules = BundledCalendarRules::load("UTC").unwrap();
    let mut def = definition(&rules, (2024, 1, 31), (12, 0));
    def.cadence = CalendarCadence::Monthly {
        every: NonZeroU16::new(2).unwrap(),
        day: 15,
        missing: CalendarMonthOverflow::Skip,
    };
    assert_eq!(
        times(&collect(
            &make_schedule(def),
            &rules,
            utc("2024-07-16T00:00:00Z"),
            budget(8, 8)
        )),
        [
            utc("2024-03-15T12:00:00Z"),
            utc("2024-05-15T12:00:00Z"),
            utc("2024-07-15T12:00:00Z")
        ]
    );
}

#[test]
fn calendar_latest_finds_a_bounded_result_after_decades_and_never_rewinds_on_clock_rollback() {
    let rules = BundledCalendarRules::load("UTC").unwrap();
    let mut def = definition(&rules, (1970, 1, 1), (0, 0));
    def.catch_up = CalendarCatchUp::Latest;
    let schedule = make_schedule(def);
    let rows = collect(&schedule, &rules, utc("2024-02-29T12:00:00Z"), budget(1, 1));
    assert_eq!(times(&rows), [utc("2024-02-29T00:00:00Z")]);
    let rollback = plan_due_calendars(
        &schedule,
        &rules,
        utc("2024-02-28T12:00:00Z"),
        Some(rows[0].position()),
        budget(1, 2),
    )
    .unwrap();
    assert!(rollback.occurrences.is_empty());
    assert!(rollback.continuation.is_none());
}

#[test]
fn calendar_rules_are_bound_to_bundled_bytes_and_unknown_zones_have_no_system_fallback() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    assert_eq!(
        rules.reference(),
        BundledCalendarRules::load("america/NEW_YORK")
            .unwrap()
            .reference()
    );
    assert!(BundledCalendarRules::load("Unlisted/Calendar").is_err());
    let mut def = definition(&rules, (2024, 1, 1), (0, 0));
    def.zone = CalendarZoneRef::new(rules.reference().name(), [0; 32]).unwrap();
    assert_eq!(
        plan_due_calendars(
            &make_schedule(def),
            &rules,
            utc("2024-01-02T00:00:00Z"),
            None,
            budget(4, 4)
        ),
        Err(CalendarError::ChangedRules)
    );
}

#[test]
fn calendar_bundled_rules_ignore_process_timezone_and_missing_system_database() {
    if std::env::var_os("TAVIOLO_CALENDAR_CHILD").is_some() {
        let rules = BundledCalendarRules::load("America/New_York").unwrap();
        let rows = collect(
            &make_schedule(definition(&rules, (2024, 11, 3), (1, 30))),
            &rules,
            utc("2024-11-03T08:00:00Z"),
            budget(8, 8),
        );
        assert_eq!(
            times(&rows),
            [utc("2024-11-03T05:30:00Z"), utc("2024-11-03T06:30:00Z")]
        );
        return;
    }
    use wait_timeout::ChildExt;
    let temp = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "calendar_bundled_rules_ignore_process_timezone_and_missing_system_database",
            "--nocapture",
        ])
        .env("TAVIOLO_CALENDAR_CHILD", "1")
        .env("TZ", "Europe/London")
        .env("TZDIR", temp.path().join("missing-system-database"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let status = child
        .wait_timeout(std::time::Duration::from_secs(20))
        .unwrap();
    if status.is_none() {
        child.kill().unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        status.is_some_and(|s| s.success()),
        "owned calendar child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success());
}

#[test]
fn calendar_unsupported_time_and_position_domains_fail_without_overflow() {
    let rules = BundledCalendarRules::load("UTC").unwrap();
    let schedule = make_schedule(definition(&rules, (2024, 1, 1), (0, 0)));
    assert_eq!(
        plan_due_calendars(&schedule, &rules, i64::MAX, None, budget(1, 1)),
        Err(CalendarError::InvalidTime)
    );
    assert_eq!(
        plan_due_calendars(&schedule, &rules, -1, None, budget(1, 1)),
        Err(CalendarError::InvalidTime)
    );
    let mut original =
        collect(&schedule, &rules, utc("2024-01-01T01:00:00Z"), budget(1, 1))[0].position();
    original.occurrence.tick = u64::MAX;
    assert_eq!(
        plan_due_calendars(
            &schedule,
            &rules,
            utc("2024-01-02T01:00:00Z"),
            Some(original),
            budget(1, 1)
        ),
        Err(CalendarError::InvalidPosition)
    );
}

#[test]
fn calendar_year_9999_utc_cutoff_is_not_rejected_by_future_lookahead() {
    let rules = BundledCalendarRules::load("UTC").unwrap();
    let schedule = make_schedule(definition(&rules, (9999, 12, 30), (0, 0)));
    let rows = collect(&schedule, &rules, utc("9999-12-31T23:59:59Z"), budget(1, 1));
    assert_eq!(
        times(&rows),
        [utc("9999-12-30T00:00:00Z"), utc("9999-12-31T00:00:00Z")]
    );
}

#[test]
fn calendar_year_9999_named_offset_keeps_representable_instants_and_finite_end() {
    let rules = BundledCalendarRules::load("Etc/GMT+12").unwrap();
    let schedule = make_schedule(definition(&rules, (9999, 12, 30), (0, 0)));
    let rows = collect(&schedule, &rules, utc("9999-12-31T23:59:59Z"), budget(1, 1));
    assert_eq!(
        times(&rows),
        [utc("9999-12-30T12:00:00Z"), utc("9999-12-31T12:00:00Z")]
    );
}
