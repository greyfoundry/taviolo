use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use taviolo_core::policy::discovery::{
    CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryCadencePreference, DiscoveryOrigin,
    DiscoveryPatch, DiscoveryPolicyError, DiscoveryPreferenceBounds, DiscoveryPreferenceError,
    DiscoveryPreferencePatch, DiscoveryPreferencePolicy, DiscoveryPreferenceRevision,
    DiscoveryResolutionError, InitialBackfill, resolve_discovery_preferences as resolve,
};
use taviolo_core::policy::profiles::{ProfileResolutionError, ProfileRevisionRef};
use taviolo_core::subscriptions::calendars::{
    CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarError,
    CalendarFold, CalendarGap, CalendarMonthOverflow, CalendarTime, CalendarWeekdays,
    CalendarZoneRef,
};
use taviolo_core::subscriptions::intervals::IntervalCatchUp;

type Preference = DiscoveryCadencePreference;
type Policy = DiscoveryPreferencePolicy;
type Patch = DiscoveryPreferencePatch;
type Revision = DiscoveryPreferenceRevision<u8>;

fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}
fn reference(profile: u8, revision: u64) -> ProfileRevisionRef<u8> {
    ProfileRevisionRef {
        profile,
        revision: NonZeroU64::new(revision).unwrap(),
    }
}
fn interval(seconds: u32) -> Preference {
    Preference::Interval(DiscoveryCadence {
        interval_seconds: n(seconds),
        catch_up: IntervalCatchUp::All,
    })
}
fn calendar() -> CalendarDefinition {
    CalendarDefinition {
        anchor: CalendarDate::new(2024, 1, 1).unwrap(),
        time: CalendarTime::new(3, 4, 5).unwrap(),
        cadence: CalendarCadence::Daily {
            every: NonZeroU16::MIN,
        },
        zone: CalendarZoneRef::new("Owned/Calendar", [7; 32]).unwrap(),
        catch_up: CalendarCatchUp::All,
        gap: CalendarGap::Skip,
        fold: CalendarFold::Both,
    }
}
fn policy(cadence: Preference) -> Policy {
    Policy {
        cadence,
        recurring_item_limit: n(4),
        initial_backfill: InitialBackfill::AllDiscovered {
            admission_limit: n(2),
        },
        order: CandidateOrder::OldestObserved,
    }
}
fn bounds() -> DiscoveryPreferenceBounds {
    DiscoveryPreferenceBounds {
        discovery: DiscoveryBounds {
            minimum_interval_seconds: n(60),
            max_recurring_items: 8,
            max_backfill_admissions: 16,
            max_recent_selection: 16,
        },
        calendar_allowed: true,
    }
}
fn cadence(value: Preference) -> Patch {
    Patch {
        cadence: Some(value),
        ..Patch::default()
    }
}

#[test]
fn calendar_default_preserves_civil_intent_without_interval_conversion() {
    let result = resolve::<u8>(
        policy(Preference::Calendar(calendar())),
        &[],
        None,
        Patch::default(),
        Patch::default(),
        Patch::default(),
        bounds(),
    )
    .unwrap();
    let Preference::Calendar(def) = result.policy.cadence else {
        panic!("calendar preference lost")
    };
    assert_eq!(
        (def.anchor.year(), def.anchor.month(), def.anchor.day()),
        (2024, 1, 1)
    );
    assert_eq!(
        (def.time.hour(), def.time.minute(), def.time.second()),
        (3, 4, 5)
    );
    assert_eq!(
        def.cadence,
        CalendarCadence::Daily {
            every: NonZeroU16::MIN
        }
    );
    assert_eq!(def.zone.name(), "Owned/Calendar");
    assert_eq!(*def.zone.fingerprint(), [7; 32]);
    assert_eq!(
        (def.catch_up, def.gap, def.fold),
        (CalendarCatchUp::All, CalendarGap::Skip, CalendarFold::Both)
    );
    assert_eq!(result.origins.cadence, DiscoveryOrigin::Default);
    assert_eq!(result.policy.recurring_item_limit.get(), 4);
    assert_eq!(result.bounds, bounds());
    assert!(result.chain.is_empty());
}

#[test]
fn calendar_operation_replaces_the_whole_cadence_with_independent_origins() {
    let parent = Revision {
        reference: reference(1, 2),
        parent: None,
        patch: Patch {
            cadence: Some(interval(3600)),
            recurring_item_limit: Some(n(6)),
            ..Patch::default()
        },
    };
    let child = Revision {
        reference: reference(2, 1),
        parent: Some(parent.reference),
        patch: Patch {
            initial_backfill: Some(InitialBackfill::Disabled),
            ..Patch::default()
        },
    };
    let mut selected = calendar();
    selected.anchor = CalendarDate::new(2026, 3, 4).unwrap();
    selected.time = CalendarTime::new(19, 7, 8).unwrap();
    selected.cadence = CalendarCadence::Weekly {
        every: NonZeroU16::new(3).unwrap(),
        days: CalendarWeekdays::new(0b0000101).unwrap(),
    };
    selected.zone = CalendarZoneRef::new("Owned/Replacement", [42; 32]).unwrap();
    selected.catch_up = CalendarCatchUp::Latest;
    selected.gap = CalendarGap::Reject;
    selected.fold = CalendarFold::Later;
    let result = resolve(
        policy(Preference::Calendar(calendar())),
        &[parent.clone(), child.clone()],
        Some(child.reference),
        Patch {
            cadence: Some(Preference::Calendar(calendar())),
            order: Some(CandidateOrder::NewestObserved),
            ..Patch::default()
        },
        cadence(interval(120)),
        cadence(Preference::Calendar(selected)),
        bounds(),
    )
    .unwrap();
    let Preference::Calendar(def) = result.policy.cadence else {
        panic!("operation calendar lost")
    };
    assert_eq!(
        (def.anchor.year(), def.anchor.month(), def.anchor.day()),
        (2026, 3, 4)
    );
    assert_eq!(
        (def.time.hour(), def.time.minute(), def.time.second()),
        (19, 7, 8)
    );
    assert_eq!(
        def.cadence,
        CalendarCadence::Weekly {
            every: NonZeroU16::new(3).unwrap(),
            days: CalendarWeekdays::new(5).unwrap()
        }
    );
    assert_eq!(def.zone.name(), "Owned/Replacement");
    assert_eq!(*def.zone.fingerprint(), [42; 32]);
    assert_eq!(
        (def.catch_up, def.gap, def.fold),
        (
            CalendarCatchUp::Latest,
            CalendarGap::Reject,
            CalendarFold::Later
        )
    );
    assert_eq!(result.origins.cadence, DiscoveryOrigin::OperationOverride);
    assert_eq!(
        result.origins.recurring_item_limit,
        DiscoveryOrigin::Profile(parent.reference)
    );
    assert_eq!(
        result.origins.initial_backfill,
        DiscoveryOrigin::Profile(child.reference)
    );
    assert_eq!(result.origins.order, DiscoveryOrigin::GroupOverride);
    assert_eq!(result.policy.recurring_item_limit.get(), 6);
    assert_eq!(result.policy.initial_backfill, InitialBackfill::Disabled);
    assert_eq!(result.chain, [child.reference, parent.reference]);
}

#[test]
fn calendar_subscription_replaces_group_interval_without_blending_fields() {
    let mut def = calendar();
    def.cadence = CalendarCadence::Monthly {
        every: NonZeroU16::new(2).unwrap(),
        day: 31,
        missing: CalendarMonthOverflow::LastDay,
    };
    def.time = CalendarTime::new(23, 59, 59).unwrap();
    def.gap = CalendarGap::ShiftForward;
    let result = resolve::<u8>(
        policy(interval(3600)),
        &[],
        None,
        cadence(interval(120)),
        cadence(Preference::Calendar(def)),
        Patch::default(),
        bounds(),
    )
    .unwrap();
    let Preference::Calendar(def) = result.policy.cadence else {
        panic!("subscription calendar lost")
    };
    assert_eq!(
        def.cadence,
        CalendarCadence::Monthly {
            every: NonZeroU16::new(2).unwrap(),
            day: 31,
            missing: CalendarMonthOverflow::LastDay
        }
    );
    assert_eq!(
        (def.time.hour(), def.time.minute(), def.time.second()),
        (23, 59, 59)
    );
    assert_eq!(def.gap, CalendarGap::ShiftForward);
    assert_eq!(
        result.origins.cadence,
        DiscoveryOrigin::SubscriptionOverride
    );
}

#[test]
fn interval_operation_replaces_a_calendar_under_current_calendar_disable() {
    let result = resolve::<u8>(
        policy(Preference::Calendar(calendar())),
        &[],
        None,
        cadence(Preference::Calendar(calendar())),
        Patch::default(),
        cadence(interval(120)),
        DiscoveryPreferenceBounds {
            calendar_allowed: false,
            ..bounds()
        },
    )
    .unwrap();
    assert_eq!(
        result.policy.cadence,
        Preference::Interval(DiscoveryCadence {
            interval_seconds: n(120),
            catch_up: IntervalCatchUp::All
        })
    );
    assert_eq!(result.origins.cadence, DiscoveryOrigin::OperationOverride);
}

#[test]
fn calendar_requires_the_current_explicit_operator_condition() {
    let result = resolve::<u8>(
        policy(interval(3600)),
        &[],
        None,
        Patch::default(),
        Patch::default(),
        cadence(Preference::Calendar(calendar())),
        DiscoveryPreferenceBounds {
            calendar_allowed: false,
            ..bounds()
        },
    );
    assert_eq!(result, Err(DiscoveryPreferenceError::CalendarDisabled));
}

#[test]
fn calendar_choice_does_not_bypass_current_item_or_backfill_limits() {
    for (current, expected) in [
        (
            DiscoveryBounds {
                max_recurring_items: 3,
                ..bounds().discovery
            },
            DiscoveryPolicyError::RecurringLimitExceeded {
                requested: 4,
                maximum: 3,
            },
        ),
        (
            DiscoveryBounds {
                max_backfill_admissions: 1,
                ..bounds().discovery
            },
            DiscoveryPolicyError::BackfillAdmissionLimitExceeded {
                requested: 2,
                maximum: 1,
            },
        ),
    ] {
        let result = resolve::<u8>(
            policy(Preference::Calendar(calendar())),
            &[],
            None,
            Patch::default(),
            Patch::default(),
            Patch::default(),
            DiscoveryPreferenceBounds {
                discovery: current,
                ..bounds()
            },
        );
        assert_eq!(
            result,
            Err(DiscoveryPreferenceError::Discovery(
                DiscoveryResolutionError::Bounds(expected)
            ))
        );
    }
    let mut value = policy(Preference::Calendar(calendar()));
    value.initial_backfill = InitialBackfill::MostRecentObserved {
        selection_limit: n(10),
        admission_limit: n(3),
    };
    let result = resolve::<u8>(
        value,
        &[],
        None,
        Patch::default(),
        Patch::default(),
        Patch::default(),
        DiscoveryPreferenceBounds {
            discovery: DiscoveryBounds {
                max_recent_selection: 9,
                ..bounds().discovery
            },
            ..bounds()
        },
    );
    assert_eq!(
        result,
        Err(DiscoveryPreferenceError::Discovery(
            DiscoveryResolutionError::Bounds(
                DiscoveryPolicyError::BackfillSelectionLimitExceeded {
                    requested: 10,
                    maximum: 9
                }
            )
        ))
    );
}

#[test]
fn selected_calendar_rejects_invalid_month_day() {
    for day in [0, 32] {
        let mut def = calendar();
        def.cadence = CalendarCadence::Monthly {
            every: NonZeroU16::MIN,
            day,
            missing: CalendarMonthOverflow::Skip,
        };
        assert_eq!(
            resolve::<u8>(
                policy(Preference::Calendar(def)),
                &[],
                None,
                Patch::default(),
                Patch::default(),
                Patch::default(),
                bounds()
            ),
            Err(DiscoveryPreferenceError::Calendar(
                CalendarError::InvalidDefinition
            ))
        );
    }
}

#[test]
fn interval_choice_keeps_interval_minimum_and_exact_u32_boundaries() {
    assert_eq!(
        resolve::<u8>(
            policy(interval(59)),
            &[],
            None,
            Patch::default(),
            Patch::default(),
            Patch::default(),
            bounds()
        ),
        Err(DiscoveryPreferenceError::Discovery(
            DiscoveryResolutionError::Bounds(DiscoveryPolicyError::PollTooFrequent {
                requested: 59,
                minimum: 60
            })
        ))
    );
    let mut value = policy(interval(u32::MAX));
    value.recurring_item_limit = n(u32::MAX);
    value.initial_backfill = InitialBackfill::MostRecentObserved {
        selection_limit: n(u32::MAX),
        admission_limit: n(u32::MAX),
    };
    let result = resolve::<u8>(
        value,
        &[],
        None,
        Patch::default(),
        Patch::default(),
        Patch::default(),
        DiscoveryPreferenceBounds {
            discovery: DiscoveryBounds {
                minimum_interval_seconds: n(u32::MAX),
                max_recurring_items: u32::MAX,
                max_backfill_admissions: u32::MAX,
                max_recent_selection: u32::MAX,
            },
            calendar_allowed: false,
        },
    )
    .unwrap();
    assert_eq!(result.policy.cadence, interval(u32::MAX));
    assert_eq!(result.policy.recurring_item_limit.get(), u32::MAX);
    assert_eq!(
        result.policy.initial_backfill,
        InitialBackfill::MostRecentObserved {
            selection_limit: n(u32::MAX),
            admission_limit: n(u32::MAX)
        }
    );
}

#[test]
fn calendar_override_does_not_excuse_missing_or_cyclic_ancestry() {
    let leaf = Revision {
        reference: reference(2, 1),
        parent: Some(reference(1, 2)),
        patch: Patch::default(),
    };
    assert_eq!(
        resolve(
            policy(interval(3600)),
            std::slice::from_ref(&leaf),
            Some(leaf.reference),
            Patch::default(),
            Patch::default(),
            cadence(Preference::Calendar(calendar())),
            bounds()
        ),
        Err(DiscoveryPreferenceError::Discovery(
            DiscoveryResolutionError::Ancestry(ProfileResolutionError::MissingRevision {
                reference: reference(1, 2),
                path: vec![reference(2, 1), reference(1, 2)]
            })
        ))
    );
    let parent = Revision {
        reference: reference(1, 2),
        parent: Some(leaf.reference),
        patch: Patch::default(),
    };
    assert!(matches!(
        resolve(
            policy(interval(3600)),
            &[parent, leaf.clone()],
            Some(leaf.reference),
            Patch::default(),
            Patch::default(),
            cadence(Preference::Calendar(calendar())),
            bounds()
        ),
        Err(DiscoveryPreferenceError::Discovery(
            DiscoveryResolutionError::Ancestry(ProfileResolutionError::Cycle { .. })
        ))
    ));
}

#[test]
fn calendar_preferences_retain_bounded_depth_and_packet_rules() {
    let mut revisions: Vec<_> = (1..=16)
        .map(|id| Revision {
            reference: reference(id, 1),
            parent: (id > 1).then(|| reference(id - 1, 1)),
            patch: Patch::default(),
        })
        .collect();
    revisions[0].patch = cadence(Preference::Calendar(calendar()));
    let result = resolve(
        policy(interval(3600)),
        &revisions,
        Some(reference(16, 1)),
        Patch::default(),
        Patch::default(),
        Patch::default(),
        bounds(),
    )
    .unwrap();
    assert_eq!(result.chain.len(), 16);
    assert_eq!(result.chain.first(), Some(&reference(16, 1)));
    assert_eq!(result.chain.last(), Some(&reference(1, 1)));
    assert_eq!(
        result.origins.cadence,
        DiscoveryOrigin::Profile(reference(1, 1))
    );
    assert!(matches!(result.policy.cadence, Preference::Calendar(_)));
    revisions.push(Revision {
        reference: reference(17, 1),
        parent: Some(reference(16, 1)),
        patch: Patch::default(),
    });
    assert!(matches!(
        resolve(
            policy(interval(3600)),
            &revisions,
            Some(reference(17, 1)),
            Patch::default(),
            Patch::default(),
            cadence(interval(120)),
            bounds()
        ),
        Err(DiscoveryPreferenceError::Discovery(
            DiscoveryResolutionError::Ancestry(ProfileResolutionError::DepthExceeded { .. })
        ))
    ));
    let packet: Vec<_> = (1..=65)
        .map(|id| Revision {
            reference: reference(id, 1),
            parent: None,
            patch: Patch::default(),
        })
        .collect();
    assert!(matches!(
        resolve(
            policy(interval(3600)),
            &packet,
            None,
            Patch::default(),
            Patch::default(),
            Patch::default(),
            bounds()
        ),
        Err(DiscoveryPreferenceError::Discovery(
            DiscoveryResolutionError::Ancestry(ProfileResolutionError::PacketTooLarge)
        ))
    ));
}

#[test]
fn calendar_choice_uses_the_exact_selected_revision_regardless_of_packet_order() {
    let parent = Revision {
        reference: reference(1, 2),
        parent: None,
        patch: cadence(Preference::Calendar(calendar())),
    };
    let newer = Revision {
        reference: reference(1, 3),
        parent: Some(reference(9, 9)),
        patch: cadence(interval(30)),
    };
    let leaf = Revision {
        reference: reference(2, 1),
        parent: Some(parent.reference),
        patch: Patch::default(),
    };
    for packet in [
        [newer.clone(), leaf.clone(), parent.clone()],
        [parent.clone(), newer.clone(), leaf.clone()],
    ] {
        let result = resolve(
            policy(interval(3600)),
            &packet,
            Some(leaf.reference),
            Patch::default(),
            Patch::default(),
            Patch::default(),
            bounds(),
        )
        .unwrap();
        assert!(matches!(result.policy.cadence, Preference::Calendar(_)));
        assert_eq!(
            result.origins.cadence,
            DiscoveryOrigin::Profile(reference(1, 2))
        );
        assert_eq!(result.chain, [reference(2, 1), reference(1, 2)]);
    }
}

#[test]
fn legacy_sparse_default_keeps_unannotated_constructor_and_copy_semantics() {
    let patch = DiscoveryPatch::default();
    let copied = patch;
    assert_eq!(patch.cadence, None);
    assert_eq!(patch.recurring_item_limit, None);
    assert_eq!(patch.initial_backfill, None);
    assert_eq!(patch.order, None);
    assert_eq!(copied, patch);
}
