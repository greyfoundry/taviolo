use std::num::{NonZeroU8, NonZeroU16, NonZeroU64};
use taviolo_core::subscriptions::{
    calendars::{
        CalendarBudget, CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition,
        CalendarError, CalendarFold, CalendarGap, CalendarMonthOverflow, CalendarResolution,
        CalendarResolutionKind, CalendarRules, CalendarSchedule, CalendarSlot, CalendarTime,
        CalendarWeekdays, CalendarZoneRef, continue_due_calendars, plan_due_calendars,
    },
    intervals::ScheduleRevisionRef,
};

fn budget(rows: u8, slots: u16) -> CalendarBudget {
    CalendarBudget {
        occurrences: NonZeroU8::new(rows).unwrap(),
        slots: NonZeroU16::new(slots).unwrap(),
    }
}

fn date(month: u8, day: u8) -> CalendarDate {
    CalendarDate::new(2024, month, day).unwrap()
}

fn definition() -> CalendarDefinition {
    CalendarDefinition {
        anchor: date(1, 1),
        time: CalendarTime::new(1, 30, 0).unwrap(),
        cadence: CalendarCadence::Daily {
            every: NonZeroU16::new(1).unwrap(),
        },
        zone: CalendarZoneRef::new("UTC", [1; 32]).unwrap(),
        catch_up: CalendarCatchUp::All,
        gap: CalendarGap::Skip,
        fold: CalendarFold::Both,
    }
}

fn schedule(definition: CalendarDefinition) -> CalendarSchedule<u8> {
    CalendarSchedule::new(
        ScheduleRevisionRef {
            schedule: 7,
            revision: NonZeroU64::new(1).unwrap(),
        },
        definition,
    )
    .unwrap()
}

// Synthetic civil resolutions exercise the pure policy boundary. Actual IANA
// conversion has separate runtime tests; this fixture makes no zone-data claim.
struct Rules {
    zone: CalendarZoneRef,
    slots: Vec<CalendarSlot>,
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
        Ok(usize::try_from(tick)
            .ok()
            .and_then(|n| self.slots.get(n).copied()))
    }
}

fn slot(day: u8, resolution: CalendarResolution) -> CalendarSlot {
    CalendarSlot {
        date: date(1, day),
        missing_month_day: false,
        resolution,
    }
}

#[test]
fn calendar_fold_parts_survive_single_row_pages_with_the_original_cutoff() {
    let schedule = schedule(definition());
    let rules = Rules {
        zone: definition().zone,
        slots: vec![
            slot(1, CalendarResolution::Exact { scheduled_for: 100 }),
            slot(
                2,
                CalendarResolution::Fold {
                    earlier: 200,
                    later: 220,
                },
            ),
            slot(3, CalendarResolution::Exact { scheduled_for: 300 }),
        ],
    };
    let first = plan_due_calendars(&schedule, &rules, 250, None, budget(1, 4)).unwrap();
    assert_eq!(first.occurrences.len(), 1);
    assert_eq!(first.occurrences[0].scheduled_for, 100);
    let second =
        continue_due_calendars(&schedule, &rules, first.continuation.unwrap(), budget(1, 4))
            .unwrap();
    assert_eq!(second.occurrences[0].scheduled_for, 200);
    assert_eq!(
        second.occurrences[0].resolution,
        CalendarResolutionKind::FoldEarlier
    );
    let third = continue_due_calendars(
        &schedule,
        &rules,
        second.continuation.unwrap(),
        budget(1, 4),
    )
    .unwrap();
    assert_eq!(third.occurrences[0].scheduled_for, 220);
    assert_eq!(third.occurrences[0].tick, second.occurrences[0].tick);
    assert_ne!(
        third.occurrences[0].position(),
        second.occurrences[0].position()
    );
    let end = continue_due_calendars(&schedule, &rules, third.continuation.unwrap(), budget(2, 4))
        .unwrap();
    assert!(end.occurrences.is_empty());
    assert!(end.continuation.is_none());
    let next = plan_due_calendars(
        &schedule,
        &rules,
        400,
        Some(third.occurrences[0].position()),
        budget(2, 4),
    )
    .unwrap();
    assert_eq!(
        next.occurrences
            .iter()
            .map(|v| v.scheduled_for)
            .collect::<Vec<_>>(),
        [300]
    );
}

#[test]
fn calendar_empty_pages_bound_skipped_month_dates_and_gaps_without_losing_progress() {
    let mut def = definition();
    def.cadence = CalendarCadence::Monthly {
        every: NonZeroU16::new(1).unwrap(),
        day: 31,
        missing: CalendarMonthOverflow::Skip,
    };
    def.anchor = date(1, 31);
    let schedule = schedule(def.clone());
    let rules = Rules {
        zone: def.zone,
        slots: vec![
            CalendarSlot {
                date: date(1, 31),
                missing_month_day: false,
                resolution: CalendarResolution::Exact { scheduled_for: 100 },
            },
            CalendarSlot {
                date: date(2, 29),
                missing_month_day: true,
                resolution: CalendarResolution::Gap {
                    shifted_forward: 200,
                },
            },
            CalendarSlot {
                date: date(3, 31),
                missing_month_day: false,
                resolution: CalendarResolution::Gap {
                    shifted_forward: 300,
                },
            },
            CalendarSlot {
                date: date(4, 30),
                missing_month_day: true,
                resolution: CalendarResolution::Exact { scheduled_for: 400 },
            },
            CalendarSlot {
                date: date(5, 31),
                missing_month_day: false,
                resolution: CalendarResolution::Exact { scheduled_for: 500 },
            },
        ],
    };
    let first = plan_due_calendars(&schedule, &rules, 600, None, budget(1, 1)).unwrap();
    let mut cursor = first.continuation;
    let mut times = vec![first.occurrences[0].scheduled_for];
    let mut gaps = 0;
    let mut months = 0;
    let mut empty_pages = 0;
    while let Some(next) = cursor {
        let page = continue_due_calendars(&schedule, &rules, next, budget(1, 1)).unwrap();
        assert_eq!(page.examined_slots, 1);
        gaps += page.skipped_gap_slots;
        months += page.skipped_month_slots;
        empty_pages += usize::from(page.occurrences.is_empty());
        times.extend(page.occurrences.iter().map(|v| v.scheduled_for));
        cursor = page.continuation;
    }
    assert_eq!(times, [100, 500]);
    assert_eq!((gaps, months, empty_pages), (1, 2, 3));
}

#[test]
fn calendar_gap_choices_are_explicit_and_never_use_an_implicit_library_default() {
    for (policy, expected) in [
        (CalendarGap::Skip, Ok(vec![])),
        (CalendarGap::ShiftForward, Ok(vec![300])),
        (CalendarGap::Reject, Err(CalendarError::GapRejected)),
    ] {
        let mut def = definition();
        def.gap = policy;
        let rules = Rules {
            zone: def.zone.clone(),
            slots: vec![slot(
                1,
                CalendarResolution::Gap {
                    shifted_forward: 300,
                },
            )],
        };
        let result = plan_due_calendars(&schedule(def), &rules, 400, None, budget(2, 2));
        assert_eq!(
            result.map(|p| p
                .occurrences
                .iter()
                .map(|v| v.scheduled_for)
                .collect::<Vec<_>>()),
            expected
        );
    }
}

#[test]
fn calendar_fold_choices_keep_both_distinct_instants_or_refuse_ambiguity() {
    for (policy, expected) in [
        (CalendarFold::Earlier, Ok(vec![200])),
        (CalendarFold::Later, Ok(vec![220])),
        (CalendarFold::Both, Ok(vec![200, 220])),
        (CalendarFold::Reject, Err(CalendarError::FoldRejected)),
    ] {
        let mut def = definition();
        def.fold = policy;
        let rules = Rules {
            zone: def.zone.clone(),
            slots: vec![slot(
                1,
                CalendarResolution::Fold {
                    earlier: 200,
                    later: 220,
                },
            )],
        };
        let result = plan_due_calendars(&schedule(def), &rules, 400, None, budget(2, 2));
        assert_eq!(
            result.map(|p| p
                .occurrences
                .iter()
                .map(|v| v.scheduled_for)
                .collect::<Vec<_>>()),
            expected
        );
    }
}

#[test]
fn calendar_latest_search_is_bounded_and_coalesces_positions_without_inventing_due_counts() {
    let mut def = definition();
    def.catch_up = CalendarCatchUp::Latest;
    let schedule = schedule(def.clone());
    let rules = Rules {
        zone: def.zone,
        slots: vec![
            slot(1, CalendarResolution::Exact { scheduled_for: 100 }),
            slot(
                2,
                CalendarResolution::Gap {
                    shifted_forward: 200,
                },
            ),
            slot(3, CalendarResolution::Exact { scheduled_for: 300 }),
            slot(
                4,
                CalendarResolution::Gap {
                    shifted_forward: 400,
                },
            ),
        ],
    };
    let first = plan_due_calendars(&schedule, &rules, 350, None, budget(2, 1)).unwrap();
    assert!(first.occurrences.is_empty());
    assert_eq!(first.examined_slots, 1);
    let next = continue_due_calendars(&schedule, &rules, first.continuation.unwrap(), budget(2, 1))
        .unwrap();
    assert_eq!(next.occurrences.len(), 1);
    assert_eq!(next.occurrences[0].scheduled_for, 300);
    assert_eq!(next.coalesced_before, Some(next.occurrences[0].position()));
    assert!(next.continuation.is_none());
    let rollback = plan_due_calendars(
        &schedule,
        &rules,
        50,
        Some(next.occurrences[0].position()),
        budget(2, 4),
    )
    .unwrap();
    assert!(rollback.occurrences.is_empty());
    assert!(rollback.continuation.is_none());
}

#[test]
fn calendar_continuations_reject_changed_full_definitions_rules_and_inconsistent_positions() {
    let def = definition();
    let current = schedule(def.clone());
    let rules = Rules {
        zone: def.zone.clone(),
        slots: vec![
            slot(1, CalendarResolution::Exact { scheduled_for: 100 }),
            slot(2, CalendarResolution::Exact { scheduled_for: 200 }),
        ],
    };
    let first = plan_due_calendars(&current, &rules, 300, None, budget(1, 2)).unwrap();
    let mut changed = def.clone();
    changed.gap = CalendarGap::Reject;
    assert_eq!(
        continue_due_calendars(
            &schedule(changed),
            &rules,
            first.continuation.unwrap(),
            budget(1, 2)
        ),
        Err(CalendarError::ChangedSchedule)
    );
    let changed_rules = Rules {
        zone: CalendarZoneRef::new("UTC", [2; 32]).unwrap(),
        slots: rules.slots.clone(),
    };
    assert_eq!(
        plan_due_calendars(&current, &changed_rules, 300, None, budget(1, 2)),
        Err(CalendarError::ChangedRules)
    );
    let mut fabricated = first.occurrences[0].position();
    fabricated.occurrence.scheduled_for += 1;
    assert_eq!(
        plan_due_calendars(&current, &rules, 300, Some(fabricated), budget(1, 2)),
        Err(CalendarError::InvalidPosition)
    );
    assert_eq!(
        plan_due_calendars(&current, &rules, -1, None, budget(1, 2)),
        Err(CalendarError::InvalidTime)
    );
}

#[test]
fn calendar_civil_inputs_and_unsupported_positions_are_rejected_without_wrapping() {
    for (year, month, day) in [
        (1969, 12, 31),
        (2024, 0, 1),
        (2024, 13, 1),
        (2024, 2, 30),
        (2100, 2, 29),
    ] {
        assert_eq!(
            CalendarDate::new(year, month, day),
            Err(CalendarError::InvalidDefinition)
        );
    }
    CalendarDate::new(2400, 2, 29).unwrap();
    for (h, m, s) in [(24, 0, 0), (1, 60, 0), (1, 0, 60)] {
        assert_eq!(
            CalendarTime::new(h, m, s),
            Err(CalendarError::InvalidDefinition)
        );
    }
    assert!(CalendarWeekdays::new(0).is_err());
    assert!(CalendarWeekdays::new(0x80).is_err());
    let mut def = definition();
    def.cadence = CalendarCadence::Monthly {
        every: NonZeroU16::new(1).unwrap(),
        day: 0,
        missing: CalendarMonthOverflow::Skip,
    };
    assert_eq!(
        CalendarSchedule::new(
            ScheduleRevisionRef {
                schedule: 7_u8,
                revision: NonZeroU64::new(1).unwrap()
            },
            def
        ),
        Err(CalendarError::InvalidDefinition)
    );
    let rules = Rules {
        zone: definition().zone,
        slots: vec![slot(1, CalendarResolution::Exact { scheduled_for: 100 })],
    };
    let current = schedule(definition());
    let first = plan_due_calendars(&current, &rules, 300, None, budget(1, 2)).unwrap();
    let mut invalid = first.occurrences[0].position();
    invalid.occurrence.tick = u64::MAX;
    assert_eq!(
        plan_due_calendars(&current, &rules, 300, Some(invalid), budget(1, 2)),
        Err(CalendarError::InvalidPosition)
    );
}

#[test]
fn calendar_month_last_day_is_explicit_and_keeps_the_observed_correction() {
    let mut def = definition();
    def.anchor = date(1, 31);
    def.cadence = CalendarCadence::Monthly {
        every: NonZeroU16::new(1).unwrap(),
        day: 31,
        missing: CalendarMonthOverflow::LastDay,
    };
    let rules = Rules {
        zone: def.zone.clone(),
        slots: vec![CalendarSlot {
            date: date(2, 29),
            missing_month_day: true,
            resolution: CalendarResolution::Exact { scheduled_for: 300 },
        }],
    };
    let page = plan_due_calendars(&schedule(def), &rules, 400, None, budget(1, 1)).unwrap();
    assert_eq!(page.occurrences[0].date, date(2, 29));
    assert!(page.occurrences[0].month_clamped);
    assert_eq!(page.skipped_month_slots, 0);
}

#[test]
fn calendar_malformed_resolution_observations_fail_instead_of_being_repaired() {
    for resolution in [
        CalendarResolution::Exact { scheduled_for: -1 },
        CalendarResolution::Fold {
            earlier: 220,
            later: 200,
        },
        CalendarResolution::Fold {
            earlier: 200,
            later: 200,
        },
    ] {
        let def = definition();
        let rules = Rules {
            zone: def.zone.clone(),
            slots: vec![slot(1, resolution)],
        };
        assert_eq!(
            plan_due_calendars(&schedule(def), &rules, 400, None, budget(2, 2)),
            Err(CalendarError::InvalidResolution)
        );
    }
    let def = definition();
    let rules = Rules {
        zone: def.zone.clone(),
        slots: vec![CalendarSlot {
            date: date(1, 1),
            missing_month_day: true,
            resolution: CalendarResolution::Exact { scheduled_for: 100 },
        }],
    };
    assert_eq!(
        plan_due_calendars(&schedule(def), &rules, 400, None, budget(2, 2)),
        Err(CalendarError::InvalidResolution)
    );
}

#[test]
fn calendar_reject_policy_does_not_reject_a_future_ambiguous_slot_during_lookahead() {
    for resolution in [
        CalendarResolution::Gap {
            shifted_forward: 200,
        },
        CalendarResolution::Fold {
            earlier: 200,
            later: 220,
        },
    ] {
        for catch_up in [CalendarCatchUp::All, CalendarCatchUp::Latest] {
            let mut def = definition();
            def.gap = CalendarGap::Reject;
            def.fold = CalendarFold::Reject;
            def.catch_up = catch_up;
            let rules = Rules {
                zone: def.zone.clone(),
                slots: vec![
                    slot(1, CalendarResolution::Exact { scheduled_for: 100 }),
                    slot(2, resolution),
                ],
            };
            let page = plan_due_calendars(&schedule(def), &rules, 150, None, budget(3, 3)).unwrap();
            assert_eq!(
                page.occurrences
                    .iter()
                    .map(|v| v.scheduled_for)
                    .collect::<Vec<_>>(),
                [100]
            );
            assert!(page.continuation.is_none());
        }
    }
}
