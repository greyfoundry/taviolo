use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryCadencePreference,
        DiscoveryPatch, DiscoveryPreferenceBounds, DiscoveryPreferencePatch,
        DiscoveryPreferencePolicy, InitialBackfill,
    },
    subscriptions::{
        calendars::{
            CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
            CalendarGap, CalendarTime, CalendarZoneRef,
        },
        intervals::IntervalCatchUp,
    },
};
use taviolo_runtime::persistence::{
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{
        BehaviorProfileInput, DiscoveryPreferenceProfileContext, DiscoveryPreferenceProfileInput,
        DiscoveryProfileInput, DiscoveryProfileValueSource, ProfileKey, ProfileParent,
        ProfileResolutionContext, ProfileStoreError, explain_discovery_preference_profile,
        explain_discovery_profile, revise_behavior_profile, revise_discovery_preference_profile,
        revise_discovery_profile, revise_local_profile,
    },
};
fn n(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}
fn key(s: &str) -> ProfileKey {
    ProfileKey::parse(s).unwrap()
}
fn parent(s: &str, revision: u64) -> ProfileParent {
    ProfileParent {
        key: key(s),
        revision,
    }
}
fn interval(seconds: u32) -> DiscoveryCadencePreference {
    DiscoveryCadencePreference::Interval(DiscoveryCadence {
        interval_seconds: n(seconds),
        catch_up: IntervalCatchUp::Latest,
    })
}
fn calendar() -> DiscoveryCadencePreference {
    DiscoveryCadencePreference::Calendar(CalendarDefinition {
        anchor: CalendarDate::new(2027, 2, 28).unwrap(),
        time: CalendarTime::new(1, 30, 0).unwrap(),
        cadence: CalendarCadence::Daily {
            every: NonZeroU16::new(2).unwrap(),
        },
        zone: CalendarZoneRef::new("Owned/Unadopted", [17; 32]).unwrap(),
        catch_up: CalendarCatchUp::All,
        gap: CalendarGap::Reject,
        fold: CalendarFold::Both,
    })
}
fn context() -> DiscoveryPreferenceProfileContext {
    DiscoveryPreferenceProfileContext {
        parallelism: ProfileResolutionContext {
            default_parallelism: 2,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: 16,
        },
        default_discovery: DiscoveryPreferencePolicy {
            cadence: interval(300),
            recurring_item_limit: n(8),
            initial_backfill: InitialBackfill::AllDiscovered {
                admission_limit: n(2),
            },
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPreferencePatch::default(),
        subscription_discovery: DiscoveryPreferencePatch::default(),
        operation_discovery: DiscoveryPreferencePatch::default(),
        discovery_bounds: DiscoveryPreferenceBounds {
            discovery: DiscoveryBounds {
                minimum_interval_seconds: n(30),
                max_recurring_items: 16,
                max_backfill_admissions: 4,
                max_recent_selection: 64,
            },
            calendar_allowed: true,
        },
    }
}
#[test]
fn calendar_profile_keeps_all_four_payload_kinds_exact_ancestry_and_historical_retries() {
    let root = tempfile::tempdir().unwrap();
    let lib = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-calendar-profiles").unwrap(),
    )
    .unwrap()
    .library;
    revise_local_profile(root.path(), lib, &key("ancestor"), 0, 7).unwrap();
    revise_local_profile(root.path(), lib, &key("mixed"), 0, 5).unwrap();
    revise_behavior_profile(
        root.path(),
        lib,
        &key("mixed"),
        1,
        &BehaviorProfileInput {
            parallelism: None,
            parent: Some(parent("ancestor", 1)),
        },
    )
    .unwrap();
    let old = DiscoveryProfileInput {
        parallelism: None,
        parent: Some(parent("mixed", 2)),
        discovery: DiscoveryPatch {
            cadence: Some(DiscoveryCadence {
                interval_seconds: n(60),
                catch_up: IntervalCatchUp::Latest,
            }),
            recurring_item_limit: Some(n(4)),
            initial_backfill: Some(InitialBackfill::Disabled),
            order: Some(CandidateOrder::NewestObserved),
        },
    };
    let old3 = revise_discovery_profile(root.path(), lib, &key("mixed"), 2, &old).unwrap();
    let desired = DiscoveryPreferenceProfileInput {
        parallelism: None,
        parent: Some(parent("mixed", 3)),
        discovery: DiscoveryPreferencePatch {
            cadence: Some(calendar()),
            ..Default::default()
        },
    };
    let stored =
        revise_discovery_preference_profile(root.path(), lib, &key("mixed"), 3, &desired).unwrap();
    assert_eq!((stored.schema_version, stored.revision), (4, 4));
    assert_eq!(stored.discovery, desired.discovery);
    let observed =
        explain_discovery_preference_profile(root.path(), lib, &key("mixed"), 4, context())
            .unwrap();
    assert_eq!(observed.snapshot, stored);
    assert_eq!(observed.policy.cadence, calendar());
    assert_eq!(observed.policy.recurring_item_limit, n(4));
    assert_eq!(observed.policy.initial_backfill, InitialBackfill::Disabled);
    assert_eq!(observed.parallelism.value.get(), 7);
    assert_eq!(
        observed.origins.cadence,
        DiscoveryProfileValueSource::ProfileRevision(parent("mixed", 4))
    );
    assert_eq!(
        observed.origins.initial_backfill,
        DiscoveryProfileValueSource::ProfileRevision(parent("mixed", 3))
    );
    assert_eq!(
        observed.lineage,
        vec![
            parent("mixed", 4),
            parent("mixed", 3),
            parent("mixed", 2),
            parent("ancestor", 1)
        ]
    );
    let later = DiscoveryPreferenceProfileInput {
        parallelism: NonZeroU16::new(3),
        parent: None,
        discovery: DiscoveryPreferencePatch {
            cadence: Some(interval(120)),
            ..Default::default()
        },
    };
    revise_discovery_preference_profile(root.path(), lib, &key("mixed"), 4, &later).unwrap();
    assert_eq!(
        revise_discovery_preference_profile(root.path(), lib, &key("mixed"), 3, &desired).unwrap(),
        stored
    );
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("mixed"), 2, &old).unwrap(),
        old3
    );
    assert_eq!(
        revise_local_profile(root.path(), lib, &key("mixed"), 0, 5)
            .unwrap()
            .revision,
        1
    );
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("mixed"), 5, &old),
        Err(ProfileStoreError::UnsupportedSchema)
    );
    // The old API must refuse the newer payload even when its cadence is interval.
    let old_context = taviolo_runtime::persistence::local_profiles::DiscoveryProfileContext {
        parallelism: context().parallelism,
        default_discovery: taviolo_core::policy::discovery::DiscoveryPolicy {
            cadence: DiscoveryCadence {
                interval_seconds: n(300),
                catch_up: IntervalCatchUp::All,
            },
            recurring_item_limit: n(8),
            initial_backfill: InitialBackfill::Disabled,
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPatch::default(),
        subscription_discovery: DiscoveryPatch::default(),
        operation_discovery: DiscoveryPatch::default(),
        discovery_bounds: context().discovery_bounds.discovery,
    };
    assert_eq!(
        explain_discovery_profile(root.path(), lib, &key("mixed"), 5, old_context),
        Err(ProfileStoreError::UnsupportedSchema)
    );
    assert_eq!(
        revise_discovery_preference_profile(root.path(), lib, &key("mixed"), 3, &later),
        Err(ProfileStoreError::Conflict)
    );
}
#[test]
fn calendar_profile_uses_current_operator_conditions_without_adopting_or_persisting_them() {
    let root = tempfile::tempdir().unwrap();
    let lib = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-current-bounds").unwrap(),
    )
    .unwrap()
    .library;
    let desired = DiscoveryPreferenceProfileInput {
        parallelism: None,
        parent: None,
        discovery: DiscoveryPreferencePatch {
            cadence: Some(calendar()),
            ..Default::default()
        },
    };
    let stored =
        revise_discovery_preference_profile(root.path(), lib, &key("calendar"), 0, &desired)
            .unwrap();
    let mut disabled = context();
    disabled.discovery_bounds.calendar_allowed = false;
    assert_eq!(
        explain_discovery_preference_profile(
            root.path(),
            lib,
            &key("calendar"),
            1,
            disabled.clone()
        ),
        Err(ProfileStoreError::CalendarDisabled)
    );
    let mut replaced = disabled;
    replaced.operation_discovery.cadence = Some(interval(60));
    let observed =
        explain_discovery_preference_profile(root.path(), lib, &key("calendar"), 1, replaced)
            .unwrap();
    assert_eq!(observed.policy.cadence, interval(60));
    assert_eq!(
        observed.origins.cadence,
        DiscoveryProfileValueSource::OperationOverride
    );
    let permitted =
        explain_discovery_preference_profile(root.path(), lib, &key("calendar"), 1, context())
            .unwrap();
    assert_eq!(permitted.snapshot, stored);
    assert_eq!(permitted.policy.cadence, calendar());
    assert_eq!(
        revise_discovery_preference_profile(root.path(), lib, &key("calendar"), 0, &desired)
            .unwrap(),
        stored
    );
}

#[test]
fn interval_only_child_cannot_append_against_newer_calendar_capable_ancestry() {
    let root = tempfile::tempdir().unwrap();
    let lib = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-legacy-child").unwrap(),
    )
    .unwrap()
    .library;
    let desired = DiscoveryPreferenceProfileInput {
        parallelism: None,
        parent: None,
        discovery: DiscoveryPreferencePatch {
            cadence: Some(calendar()),
            ..Default::default()
        },
    };
    revise_discovery_preference_profile(root.path(), lib, &key("calendar-parent"), 0, &desired)
        .unwrap();
    let old_child = DiscoveryProfileInput {
        parallelism: None,
        parent: Some(parent("calendar-parent", 1)),
        discovery: DiscoveryPatch::default(),
    };
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("old-child"), 0, &old_child),
        Err(ProfileStoreError::UnsupportedSchema)
    );
    // Refusal must leave the sequence empty, so the compatible interface can
    // append the same first identity without repairing or deleting any history.
    let child = DiscoveryPreferenceProfileInput {
        parallelism: None,
        parent: old_child.parent,
        discovery: DiscoveryPreferencePatch::default(),
    };
    let stored =
        revise_discovery_preference_profile(root.path(), lib, &key("old-child"), 0, &child)
            .unwrap();
    assert_eq!((stored.schema_version, stored.revision), (4, 1));
    let observed =
        explain_discovery_preference_profile(root.path(), lib, &key("old-child"), 1, context())
            .unwrap();
    assert_eq!(observed.policy.cadence, calendar());
    assert_eq!(
        observed.lineage,
        vec![parent("old-child", 1), parent("calendar-parent", 1)]
    );
}

#[test]
fn preference_history_requires_exact_same_library_complete_bounded_ancestry() {
    use taviolo_runtime::persistence::local_profiles::ProfileInheritanceIssue;
    let root = tempfile::tempdir().unwrap();
    let lib = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-preference-chain").unwrap(),
    )
    .unwrap()
    .library;
    let other = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-other-library").unwrap(),
    )
    .unwrap()
    .library;
    for index in 0..16 {
        let desired = DiscoveryPreferenceProfileInput {
            parallelism: None,
            parent: (index > 0).then(|| parent(&format!("node{}", index - 1), 1)),
            discovery: DiscoveryPreferencePatch::default(),
        };
        let snapshot = revise_discovery_preference_profile(
            root.path(),
            lib,
            &key(&format!("node{index}")),
            0,
            &desired,
        )
        .unwrap();
        assert_eq!((snapshot.schema_version, snapshot.revision), (4, 1));
    }
    let over = DiscoveryPreferenceProfileInput {
        parallelism: None,
        parent: Some(parent("node15", 1)),
        discovery: DiscoveryPreferencePatch::default(),
    };
    let Err(ProfileStoreError::Inheritance(detail)) =
        revise_discovery_preference_profile(root.path(), lib, &key("over-depth"), 0, &over)
    else {
        panic!("complete ancestry must respect the existing depth bound")
    };
    assert_eq!(detail.issue, ProfileInheritanceIssue::DepthExceeded);
    assert_eq!(detail.path.len(), 16);
    let cross_library = DiscoveryPreferenceProfileInput {
        parent: Some(parent("node0", 1)),
        ..Default::default()
    };
    let Err(ProfileStoreError::Inheritance(detail)) =
        revise_discovery_preference_profile(root.path(), other, &key("child"), 0, &cross_library)
    else {
        panic!("a parent in another library is not a local ancestor")
    };
    assert_eq!(detail.issue, ProfileInheritanceIssue::MissingRevision);
    let clean: DiscoveryPreferenceProfileInput = Default::default();
    assert_eq!(
        revise_discovery_preference_profile(root.path(), other, &key("child"), 0, &clean)
            .unwrap()
            .revision,
        1
    );
    let missing_revision = DiscoveryPreferenceProfileInput {
        parent: Some(parent("node0", 2)),
        ..Default::default()
    };
    let Err(ProfileStoreError::Inheritance(detail)) = revise_discovery_preference_profile(
        root.path(),
        lib,
        &key("exact-child"),
        0,
        &missing_revision,
    ) else {
        panic!("an existing key cannot substitute a different exact revision")
    };
    assert_eq!(detail.issue, ProfileInheritanceIssue::MissingRevision);
    let exact = DiscoveryPreferenceProfileInput {
        parent: Some(parent("node0", 1)),
        ..Default::default()
    };
    assert_eq!(
        revise_discovery_preference_profile(root.path(), lib, &key("exact-child"), 0, &exact)
            .unwrap()
            .revision,
        1
    );
}

#[test]
fn preference_observation_keeps_current_limits_strict_and_replacements_whole() {
    use taviolo_core::policy::discovery::DiscoveryPolicyError;
    let root = tempfile::tempdir().unwrap();
    let lib = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-preference-limits").unwrap(),
    )
    .unwrap()
    .library;
    let desired = DiscoveryPreferenceProfileInput {
        discovery: DiscoveryPreferencePatch {
            cadence: Some(calendar()),
            ..Default::default()
        },
        ..Default::default()
    };
    revise_discovery_preference_profile(root.path(), lib, &key("calendar"), 0, &desired).unwrap();
    let mut large_floor = context();
    large_floor
        .discovery_bounds
        .discovery
        .minimum_interval_seconds = NonZeroU32::MAX;
    assert_eq!(
        explain_discovery_preference_profile(root.path(), lib, &key("calendar"), 1, large_floor)
            .unwrap()
            .policy
            .cadence,
        calendar()
    );
    let mut too_frequent = context();
    too_frequent.operation_discovery.cadence = Some(interval(1));
    assert_eq!(
        explain_discovery_preference_profile(root.path(), lib, &key("calendar"), 1, too_frequent),
        Err(ProfileStoreError::DiscoveryPolicy(
            DiscoveryPolicyError::PollTooFrequent {
                requested: 1,
                minimum: 30
            }
        ))
    );
    let mut strict = context();
    strict.discovery_bounds.discovery.max_recurring_items = 7;
    assert_eq!(
        explain_discovery_preference_profile(root.path(), lib, &key("calendar"), 1, strict.clone()),
        Err(ProfileStoreError::DiscoveryPolicy(
            DiscoveryPolicyError::RecurringLimitExceeded {
                requested: 8,
                maximum: 7
            }
        ))
    );
    strict.operation_discovery.recurring_item_limit = Some(n(7));
    strict.discovery_bounds.discovery.max_backfill_admissions = 0;
    strict.discovery_bounds.discovery.max_recent_selection = 0;
    strict.operation_discovery.initial_backfill = Some(InitialBackfill::Disabled);
    let observed =
        explain_discovery_preference_profile(root.path(), lib, &key("calendar"), 1, strict)
            .unwrap();
    assert_eq!(observed.policy.recurring_item_limit, n(7));
    assert_eq!(observed.policy.initial_backfill, InitialBackfill::Disabled);
    assert_eq!(
        observed.origins.initial_backfill,
        DiscoveryProfileValueSource::OperationOverride
    );
    assert_eq!(observed.bounds.discovery.max_backfill_admissions, 0);
    assert_eq!(observed.snapshot.discovery, desired.discovery);
}

#[test]
fn preference_sdk_reuses_the_held_store_owner_and_acknowledges_closure_before_root_reuse() {
    use taviolo_runtime::persistence::store::StoreOwner;
    let root = tempfile::tempdir().unwrap();
    let lib = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-preference-async").unwrap(),
    )
    .unwrap()
    .library;
    let desired = DiscoveryPreferenceProfileInput {
        discovery: DiscoveryPreferencePatch {
            cadence: Some(calendar()),
            ..Default::default()
        },
        ..Default::default()
    };
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(4).unwrap()).unwrap();
    assert_eq!(
        revise_discovery_preference_profile(root.path(), lib, &key("held"), 0, &desired),
        Err(ProfileStoreError::Ownership)
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let stored = runtime.block_on(async {
        let c = owner.client();
        let snapshot = c
            .revise_discovery_preference_profile(lib, &key("held"), 0, &desired)
            .await
            .unwrap();
        let observed = c
            .explain_discovery_preference_profile(lib, &key("held"), 1, context())
            .await
            .unwrap();
        assert_eq!(observed.snapshot, snapshot);
        assert_eq!(observed.policy.cadence, calendar());
        assert_eq!(
            c.revise_discovery_preference_profile(lib, &key("held"), 0, &desired)
                .await
                .unwrap(),
            snapshot
        );
        owner.shutdown().await.unwrap();
        snapshot
    });
    assert_eq!(
        explain_discovery_preference_profile(root.path(), lib, &key("held"), 1, context())
            .unwrap()
            .snapshot,
        stored
    );
}

#[test]
fn invalid_desired_civil_definition_does_not_append_or_get_repaired() {
    use taviolo_core::subscriptions::calendars::{CalendarError, CalendarMonthOverflow};
    let root = tempfile::tempdir().unwrap();
    let lib = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-invalid-civil").unwrap(),
    )
    .unwrap()
    .library;
    let DiscoveryCadencePreference::Calendar(mut definition) = calendar() else {
        unreachable!()
    };
    definition.cadence = CalendarCadence::Monthly {
        every: NonZeroU16::MIN,
        day: 0,
        missing: CalendarMonthOverflow::LastDay,
    };
    let invalid = DiscoveryPreferenceProfileInput {
        discovery: DiscoveryPreferencePatch {
            cadence: Some(DiscoveryCadencePreference::Calendar(definition)),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        revise_discovery_preference_profile(root.path(), lib, &key("civil"), 0, &invalid),
        Err(ProfileStoreError::CalendarPolicy(
            CalendarError::InvalidDefinition
        ))
    );
    let valid = DiscoveryPreferenceProfileInput {
        discovery: DiscoveryPreferencePatch {
            cadence: Some(calendar()),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        revise_discovery_preference_profile(root.path(), lib, &key("civil"), 0, &valid)
            .unwrap()
            .revision,
        1
    );
}

#[test]
fn impossible_preference_handles_fail_before_any_state_io() {
    use taviolo_core::policy::ProfileError;
    use taviolo_runtime::persistence::local_profiles::LibraryId;
    let root = tempfile::tempdir().unwrap();
    let absent = root.path().join("absent");
    let desired: DiscoveryPreferenceProfileInput = Default::default();
    for library in [LibraryId(0), LibraryId(u128::MAX)] {
        assert_eq!(
            revise_discovery_preference_profile(&absent, library, &key("valid"), 0, &desired),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    for expected in [i64::MAX as u64, u64::MAX] {
        assert_eq!(
            revise_discovery_preference_profile(
                &absent,
                LibraryId(1),
                &key("valid"),
                expected,
                &desired
            ),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    for revision in [0, u64::MAX] {
        let invalid = DiscoveryPreferenceProfileInput {
            parent: Some(parent("valid", revision)),
            ..Default::default()
        };
        assert_eq!(
            revise_discovery_preference_profile(&absent, LibraryId(1), &key("valid"), 0, &invalid),
            Err(ProfileStoreError::InvalidRequest)
        );
        assert_eq!(
            explain_discovery_preference_profile(
                &absent,
                LibraryId(1),
                &key("valid"),
                revision,
                context()
            ),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    let mut bad = context();
    bad.parallelism.operator_ceiling = 0;
    assert_eq!(
        explain_discovery_preference_profile(&absent, LibraryId(1), &key("valid"), 1, bad),
        Err(ProfileStoreError::Policy(ProfileError::InvalidCeiling))
    );
    assert!(!absent.exists());
}
