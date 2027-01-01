use std::num::{NonZeroU8, NonZeroU16, NonZeroU64};
use taviolo_core::subscriptions::{
    calendars::{
        CalendarBudget, CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition,
        CalendarError, CalendarFold, CalendarGap, CalendarRules, CalendarSchedule, CalendarTime,
        CalendarZoneRef, continue_due_calendars, plan_due_calendars,
        restore_calendar_checkpoint_v1,
    },
    intervals::ScheduleRevisionRef,
};
use taviolo_runtime::execution::calendar::{BundledCalendarRules, CalendarRulesSnapshotV1};

fn utc(value: &str) -> i64 {
    time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
        .unwrap()
        .unix_timestamp()
}

fn budget(rows: u8) -> CalendarBudget {
    CalendarBudget {
        occurrences: NonZeroU8::new(rows).unwrap(),
        slots: NonZeroU16::new(4).unwrap(),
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

// These owned name/release labels deliberately do not exist in the current
// provider. The bytes are public UTC/fixed-offset TZif data from the pinned
// jiff-tzdb1.0.1 archive, not a claim about a historical IANA release. Literal
// bindings were independently computed with Python hashlib from that archive.
fn retained(source: &str) -> CalendarRulesSnapshotV1 {
    let fingerprint = match source {
        "UTC" => [
            21, 66, 78, 25, 5, 172, 41, 87, 231, 228, 173, 110, 171, 167, 38, 153, 127, 207, 36,
            67, 26, 61, 195, 195, 87, 85, 67, 131, 219, 112, 149, 98,
        ],
        "Etc/GMT+12" => [
            226, 58, 101, 103, 73, 0, 78, 241, 173, 173, 148, 198, 227, 164, 203, 86, 66, 132, 92,
            15, 243, 12, 234, 96, 45, 61, 0, 202, 221, 128, 210, 254,
        ],
        _ => panic!("unknown owned fixture"),
    };
    CalendarRulesSnapshotV1 {
        reference: CalendarZoneRef::new("Owned/Retained", fingerprint).unwrap(),
        release: "owned-fixture-release-1".to_owned(),
        tzif: jiff_tzdb::get(source).unwrap().1.to_vec(),
    }
}

#[test]
fn calendar_rules_snapshot_roundtrip_keeps_canonical_identity_and_new_york_fold() {
    let rules = BundledCalendarRules::load("america/new_york").unwrap();
    let saved = rules.snapshot_v1();
    assert_eq!(saved.reference.name(), "America/New_York");
    assert_eq!(saved.reference, *rules.reference());
    assert_eq!(saved.release, jiff_tzdb::VERSION);
    assert_eq!(saved.tzif, jiff_tzdb::get("America/New_York").unwrap().1);
    drop(rules);
    let restored = BundledCalendarRules::from_snapshot_v1(saved.clone()).unwrap();
    assert_eq!(restored.snapshot_v1(), saved);
    let page = plan_due_calendars(
        &schedule(&restored),
        &restored,
        utc("2024-11-03T07:00:00Z"),
        None,
        budget(2),
    )
    .unwrap();
    assert_eq!(page.occurrences.len(), 2);
    assert_eq!(
        page.occurrences[0].scheduled_for,
        utc("2024-11-03T05:30:00Z")
    );
    assert_eq!(
        page.occurrences[1].scheduled_for,
        utc("2024-11-03T06:30:00Z")
    );
}

#[test]
fn calendar_rules_snapshot_restores_an_owned_retained_name_without_current_provider_lookup() {
    assert!(BundledCalendarRules::load("Owned/Retained").is_err());
    let original = retained("UTC");
    let restored = BundledCalendarRules::from_snapshot_v1(original.clone()).unwrap();
    assert_eq!(restored.snapshot_v1(), original);
    let page = plan_due_calendars(
        &schedule(&restored),
        &restored,
        utc("2024-11-03T23:00:00Z"),
        None,
        budget(1),
    )
    .unwrap();
    assert_eq!(
        page.occurrences[0].scheduled_for,
        utc("2024-11-03T01:30:00Z")
    );
}

#[test]
fn calendar_rules_snapshot_distinct_retained_bytes_keep_their_own_offset_and_checkpoint_binding() {
    let old = BundledCalendarRules::from_snapshot_v1(retained("UTC")).unwrap();
    let other = BundledCalendarRules::from_snapshot_v1(retained("Etc/GMT+12")).unwrap();
    assert_eq!(old.reference().name(), other.reference().name());
    assert_ne!(old.reference(), other.reference());
    let old_schedule = schedule(&old);
    let first = plan_due_calendars(
        &old_schedule,
        &old,
        utc("2024-11-03T23:00:00Z"),
        None,
        budget(1),
    )
    .unwrap();
    assert_eq!(
        first.occurrences[0].scheduled_for,
        utc("2024-11-03T01:30:00Z")
    );
    let saved = first.continuation.unwrap().checkpoint_v1();
    assert_eq!(
        restore_calendar_checkpoint_v1(&old_schedule, &other, saved),
        Err(CalendarError::ChangedRules),
    );
    let page = plan_due_calendars(
        &schedule(&other),
        &other,
        utc("2024-11-03T23:00:00Z"),
        None,
        budget(1),
    )
    .unwrap();
    assert_eq!(
        page.occurrences[0].scheduled_for,
        utc("2024-11-03T13:30:00Z")
    );
}

#[test]
fn calendar_rules_snapshot_refuses_changed_name_release_or_valid_bytes_with_the_original_binding() {
    let original = BundledCalendarRules::load("UTC").unwrap().snapshot_v1();
    let mut changed_name = original.clone();
    changed_name.reference =
        CalendarZoneRef::new("Owned/Other", *original.reference.fingerprint()).unwrap();
    let mut changed_release = original.clone();
    changed_release.release.push_str("-changed");
    let mut changed_bytes = original;
    changed_bytes.tzif = jiff_tzdb::get("Etc/GMT+12").unwrap().1.to_vec();
    for changed in [changed_name, changed_release, changed_bytes] {
        assert_eq!(
            BundledCalendarRules::from_snapshot_v1(changed).unwrap_err(),
            CalendarError::ChangedRules,
        );
    }
}

#[test]
fn calendar_rules_snapshot_requires_bounded_complete_stored_metadata() {
    let original = BundledCalendarRules::load("UTC").unwrap().snapshot_v1();
    for release in [String::new(), "x".repeat(65), "has a space".to_owned()] {
        let snapshot = CalendarRulesSnapshotV1 {
            release,
            ..original.clone()
        };
        assert_eq!(
            BundledCalendarRules::from_snapshot_v1(snapshot).unwrap_err(),
            CalendarError::InvalidDefinition,
        );
    }
    for tzif in [Vec::new(), vec![0; 65537]] {
        let snapshot = CalendarRulesSnapshotV1 {
            tzif,
            ..original.clone()
        };
        assert_eq!(
            BundledCalendarRules::from_snapshot_v1(snapshot).unwrap_err(),
            CalendarError::InvalidDefinition,
        );
    }
}

#[test]
fn calendar_rules_snapshot_restores_the_original_partial_fold_checkpoint_and_cutoff() {
    let rules = BundledCalendarRules::load("America/New_York").unwrap();
    let original_schedule = schedule(&rules);
    let first = plan_due_calendars(
        &original_schedule,
        &rules,
        utc("2024-11-03T05:45:00Z"),
        None,
        budget(1),
    )
    .unwrap();
    assert_eq!(
        first.occurrences[0].scheduled_for,
        utc("2024-11-03T05:30:00Z")
    );
    let search = first.continuation.unwrap().checkpoint_v1();
    let snapshot = rules.snapshot_v1();
    drop(rules);
    let restored = BundledCalendarRules::from_snapshot_v1(snapshot).unwrap();
    let cursor = restore_calendar_checkpoint_v1(&original_schedule, &restored, search).unwrap();
    let end = continue_due_calendars(&original_schedule, &restored, cursor, budget(1)).unwrap();
    assert!(end.occurrences.is_empty());
    assert!(end.continuation.is_none());
    let later = plan_due_calendars(
        &original_schedule,
        &restored,
        utc("2024-11-03T06:45:00Z"),
        Some(first.occurrences[0].position()),
        budget(1),
    )
    .unwrap();
    assert_eq!(
        later.occurrences[0].scheduled_for,
        utc("2024-11-03T06:30:00Z")
    );
}
