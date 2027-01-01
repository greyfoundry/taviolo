//! Blocking native calendar composition with acknowledged owner closure.
use std::{
    num::{NonZeroU16, NonZeroU32},
    path::Path,
};
use taviolo_core::{
    security::Action,
    subscriptions::calendars::{
        CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
        CalendarGap, CalendarMonthOverflow, CalendarResolutionKind, CalendarRules, CalendarTime,
    },
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::{
        calendar::BundledCalendarRules,
        native::{
            CalendarScheduleNameInput, inspect_calendar_schedule, plan_next_calendar_cycle,
            revise_calendar_schedule,
        },
    },
    persistence::{
        acquisitions::{CalendarDecisionInput, CalendarPolicy},
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}
fn setup(root: &Path) -> ProvisionedScope {
    let scope = provision_local_scope(
        root,
        &ProvisioningKey::parse("native-calendar-owned").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    runtime().block_on(async {
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    scope
}
fn config(root: &Path) -> BootstrapConfig {
    BootstrapConfig::from_json(
        &serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "state_root": root, "max_parallelism": 2,
        }))
        .unwrap(),
    )
    .unwrap()
}
fn acknowledged_close(root: &Path) {
    let owner = StoreOwner::open(root, NonZeroU16::MIN).unwrap();
    runtime().block_on(owner.shutdown()).unwrap();
}
fn name(value: &str) -> CalendarScheduleNameInput {
    let bytes = serde_json::to_vec(&serde_json::json!({ "key": value })).unwrap();
    CalendarScheduleNameInput::from_reader(bytes.as_slice()).unwrap()
}
fn utc(s: &str) -> i64 {
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .unwrap()
        .unix_timestamp()
}
fn policy(zone: &str, date: (u16, u8, u8), cadence: CalendarCadence) -> CalendarPolicy {
    let rules = BundledCalendarRules::load(zone).unwrap();
    CalendarPolicy::new(
        CalendarDefinition {
            anchor: CalendarDate::new(date.0, date.1, date.2).unwrap(),
            time: CalendarTime::new(1, 30, 0).unwrap(),
            cadence,
            zone: rules.reference().clone(),
            catch_up: CalendarCatchUp::All,
            gap: CalendarGap::Skip,
            fold: CalendarFold::Both,
        },
        rules.snapshot_v1(),
        NonZeroU32::new(4).unwrap(),
    )
    .unwrap()
}

#[test]
fn native_calendar_fold_uses_the_owned_durable_sdk_and_releases_every_owner_before_return() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let c = config(root.path());
    let expected = policy(
        "America/New_York",
        (2024, 11, 3),
        CalendarCadence::Daily {
            every: NonZeroU16::MIN,
        },
    );
    let saved =
        revise_calendar_schedule(&c, scope, &name("native-fold"), 0, expected.clone()).unwrap();
    acknowledged_close(root.path());
    assert_eq!(saved.schedule.policy, expected);
    let reference = saved.schedule.reference;
    let cutoff = utc("2024-11-03T07:00:00Z");
    let first = plan_next_calendar_cycle(
        &c,
        scope,
        CalendarDecisionInput {
            schedule: reference,
            previous: None,
            observed_at: cutoff,
            slots: NonZeroU16::MIN,
        },
    )
    .unwrap();
    acknowledged_close(root.path());
    assert_eq!(
        first.occurrence.unwrap().resolution,
        CalendarResolutionKind::FoldEarlier
    );
    assert_eq!(
        first.occurrence.unwrap().scheduled_for,
        utc("2024-11-03T05:30:00Z")
    );
    let observed = inspect_calendar_schedule(&c, scope, reference)
        .unwrap()
        .unwrap();
    acknowledged_close(root.path());
    assert_eq!(observed.position, Some(first.position));
    assert_eq!(observed.checkpoint, first.checkpoint);
    let second = plan_next_calendar_cycle(
        &c,
        scope,
        CalendarDecisionInput {
            schedule: reference,
            previous: Some(first.position),
            observed_at: cutoff,
            slots: NonZeroU16::MIN,
        },
    )
    .unwrap();
    acknowledged_close(root.path());
    assert_eq!(
        second.occurrence.unwrap().resolution,
        CalendarResolutionKind::FoldLater
    );
    assert_eq!(
        second.occurrence.unwrap().scheduled_for,
        utc("2024-11-03T06:30:00Z")
    );
    assert_ne!(first.cycle.unwrap().id, second.cycle.unwrap().id);
    let owner = StoreOwner::open(root.path(), NonZeroU16::MIN).unwrap();
    runtime().block_on(async {
        let read = owner
            .client()
            .inspect_calendar_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read.position, Some(second.position));
        assert_eq!(read.last, Some(second.occurrence.unwrap().position()));
        owner.shutdown().await.unwrap();
    });
    acknowledged_close(root.path());
}

#[test]
fn native_calendar_empty_search_and_lost_reply_preserve_the_captured_window_after_later_head() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let c = config(root.path());
    let expected = policy(
        "UTC",
        (2024, 4, 30),
        CalendarCadence::Monthly {
            every: NonZeroU16::new(12).unwrap(),
            day: 31,
            missing: CalendarMonthOverflow::Skip,
        },
    );
    let schedule_name = name("native-empty");
    let saved = revise_calendar_schedule(&c, scope, &schedule_name, 0, expected.clone()).unwrap();
    acknowledged_close(root.path());
    let reference = saved.schedule.reference;
    let cutoff = utc("2050-05-01T00:00:00Z");
    let first = plan_next_calendar_cycle(
        &c,
        scope,
        CalendarDecisionInput {
            schedule: reference,
            previous: None,
            observed_at: cutoff,
            slots: NonZeroU16::MIN,
        },
    )
    .unwrap();
    acknowledged_close(root.path());
    assert!(first.occurrence.is_none() && first.cycle.is_none());
    assert_eq!((first.examined_slots, first.skipped_month_slots), (1, 1));
    assert_eq!(first.checkpoint.as_ref().unwrap().next, 1);
    let second = plan_next_calendar_cycle(
        &c,
        scope,
        CalendarDecisionInput {
            schedule: reference,
            previous: Some(first.position),
            observed_at: cutoff,
            slots: NonZeroU16::MIN,
        },
    )
    .unwrap();
    acknowledged_close(root.path());
    assert_eq!(second.checkpoint.as_ref().unwrap().next, 2);
    let mut new_definition = expected.definition().clone();
    new_definition.cadence = CalendarCadence::Daily {
        every: NonZeroU16::MIN,
    };
    let replacement =
        CalendarPolicy::new(new_definition, expected.rules().clone(), NonZeroU32::MIN).unwrap();
    revise_calendar_schedule(&c, scope, &schedule_name, 1, replacement).unwrap();
    acknowledged_close(root.path());
    let replay = plan_next_calendar_cycle(
        &c,
        scope,
        CalendarDecisionInput {
            schedule: reference,
            previous: None,
            observed_at: cutoff,
            slots: NonZeroU16::MIN,
        },
    )
    .unwrap();
    acknowledged_close(root.path());
    assert!(replay.replayed);
    assert_eq!(replay.position, first.position);
    assert_eq!(replay.checkpoint, first.checkpoint);
    assert!(replay.occurrence.is_none() && replay.cycle.is_none());
    let original = inspect_calendar_schedule(&c, scope, reference)
        .unwrap()
        .unwrap();
    acknowledged_close(root.path());
    assert!(!original.current);
    assert_eq!(original.policy, expected);
    assert_eq!(original.position, Some(second.position));
    assert_eq!(original.checkpoint, second.checkpoint);
}
