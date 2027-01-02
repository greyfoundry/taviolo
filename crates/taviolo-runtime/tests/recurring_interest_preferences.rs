use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryCadencePreference,
        DiscoveryPatch, DiscoveryPreferenceBounds, DiscoveryPreferencePatch,
        DiscoveryPreferencePolicy, InitialBackfill,
    },
    security::Action,
    subscriptions::{
        calendars::{
            CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
            CalendarGap, CalendarTime, CalendarZoneRef,
        },
        intervals::IntervalCatchUp,
    },
};
use taviolo_runtime::persistence::{
    acquisitions::{DiscoverySourceIdentifier, DiscoverySourceNamespace},
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{
        DiscoveryPreferenceProfileInput, DiscoveryProfileInput, DiscoveryProfileValueSource,
        ProfileKey, ProfileParent, ProfileResolutionContext, ProfileStoreError,
        revise_discovery_preference_profile, revise_discovery_profile,
    },
    recurring_interests::{
        RecurringInterestError, RecurringInterestInput, RecurringInterestKey,
        RecurringInterestPreferenceContext, RecurringInterestPreferenceInput,
    },
    store::{RequestError, StoreOwner},
};

fn n(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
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
fn context() -> RecurringInterestPreferenceContext {
    RecurringInterestPreferenceContext {
        parallelism: ProfileResolutionContext {
            default_parallelism: 2,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: 8,
        },
        default_discovery: DiscoveryPreferencePolicy {
            cadence: interval(300),
            recurring_item_limit: n(8),
            initial_backfill: InitialBackfill::Disabled,
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPreferencePatch::default(),
        operation_discovery: DiscoveryPreferencePatch::default(),
        discovery_bounds: DiscoveryPreferenceBounds {
            calendar_allowed: true,
            discovery: DiscoveryBounds {
                minimum_interval_seconds: n(30),
                max_recurring_items: 16,
                max_backfill_admissions: 4,
                max_recent_selection: 64,
            },
        },
    }
}

#[test]
fn interest_preferences_keep_actual_kinds_old_retries_and_cold_exact_history_after_later_heads() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-interest-preferences").unwrap(),
    )
    .unwrap();
    let key = ProfileKey::parse("mixed").unwrap();
    revise_discovery_profile(
        root.path(),
        scope.library,
        &key,
        0,
        &DiscoveryProfileInput::default(),
    )
    .unwrap();
    revise_discovery_preference_profile(
        root.path(),
        scope.library,
        &key,
        1,
        &DiscoveryPreferenceProfileInput {
            parent: Some(ProfileParent {
                key: key.clone(),
                revision: 1,
            }),
            parallelism: NonZeroU16::new(4),
            discovery: DiscoveryPreferencePatch {
                cadence: Some(calendar()),
                ..Default::default()
            },
        },
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (id, saved) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-interest").unwrap(),
                &DiscoverySourceIdentifier::parse("channel").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let name = RecurringInterestKey::parse("mixed-interest").unwrap();
        let old = RecurringInterestInput {
            source,
            profile: ProfileParent {
                key: key.clone(),
                revision: 1,
            },
            enabled: true,
            discovery: DiscoveryPatch::default(),
        };
        let first = c
            .revise_recurring_interest(scope.principal, scope.library, true, &name, 0, &old)
            .await
            .unwrap();
        assert_eq!(
            c.revise_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                &name,
                0,
                &RecurringInterestPreferenceInput::from(old.clone())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Conflict),
            "the same desired fields do not change an existing payload identity"
        );
        let input = RecurringInterestPreferenceInput {
            source,
            profile: ProfileParent {
                key: key.clone(),
                revision: 2,
            },
            enabled: true,
            discovery: DiscoveryPreferencePatch {
                recurring_item_limit: Some(n(3)),
                initial_backfill: Some(InitialBackfill::MostRecentObserved {
                    selection_limit: n(9),
                    admission_limit: n(2),
                }),
                ..Default::default()
            },
        };
        let second = c
            .revise_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                &name,
                1,
                &input,
            )
            .await
            .unwrap();
        assert!(!second.replayed);
        assert_eq!(
            (second.snapshot.schema_version, second.snapshot.revision),
            (2, 2)
        );
        assert_eq!(second.snapshot.profile, input.profile);
        assert_eq!(second.snapshot.discovery, input.discovery);
        let mut later = input.clone();
        later.enabled = false;
        later.discovery.cadence = Some(interval(60));
        let third = c
            .revise_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                &name,
                2,
                &later,
            )
            .await
            .unwrap();
        assert_eq!(
            (third.snapshot.schema_version, third.snapshot.revision),
            (2, 3)
        );
        let retry = c
            .revise_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                &name,
                1,
                &input,
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.snapshot, second.snapshot);
        let retry = c
            .revise_recurring_interest(scope.principal, scope.library, true, &name, 0, &old)
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.snapshot, first.snapshot);
        assert_eq!(
            c.revise_recurring_interest(scope.principal, scope.library, true, &name, 3, &old)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Integrity)
        );
        assert_eq!(
            c.inspect_recurring_interest(
                scope.principal,
                scope.library,
                true,
                first.snapshot.interest.id,
                2
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Integrity)
        );
        let projected = c
            .inspect_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                first.snapshot.interest.id,
                1,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!((projected.schema_version, projected.revision), (1, 1));
        assert_eq!(projected.profile, old.profile);
        assert_eq!(projected.discovery, DiscoveryPreferencePatch::default());
        (first.snapshot.interest.id, second.snapshot)
    });
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_interest_preferences(scope.principal, scope.library, true, id, 2)
                .await
                .unwrap(),
            Some(saved.clone())
        );
        let observed = c
            .explain_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                id,
                2,
                context(),
            )
            .await
            .unwrap();
        assert_eq!(observed.snapshot, saved);
        assert_eq!(observed.profile.policy.cadence, calendar());
        assert_eq!(observed.profile.parallelism.value.get(), 4);
        assert_eq!(observed.profile.policy.recurring_item_limit, n(3));
        assert_eq!(
            observed.profile.origins.cadence,
            DiscoveryProfileValueSource::ProfileRevision(ProfileParent { key, revision: 2 })
        );
        assert_eq!(
            observed.profile.origins.recurring_item_limit,
            DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(
            observed.profile.origins.initial_backfill,
            DiscoveryProfileValueSource::SubscriptionOverride
        );
    });
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn interest_preferences_recheck_fresh_whole_cadence_and_independent_bounds_without_rewriting_intent()
 {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-interest-bounds").unwrap(),
    )
    .unwrap();
    let key = ProfileKey::parse("base").unwrap();
    revise_discovery_preference_profile(
        root.path(),
        scope.library,
        &key,
        0,
        &DiscoveryPreferenceProfileInput {
            parallelism: NonZeroU16::new(4),
            parent: None,
            discovery: DiscoveryPreferencePatch {
                cadence: Some(calendar()),
                ..Default::default()
            },
        },
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-bounds").unwrap(),
                &DiscoverySourceIdentifier::parse("channel").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let name = RecurringInterestKey::parse("calendar-interest").unwrap();
        let input = RecurringInterestPreferenceInput {
            source,
            profile: ProfileParent { key, revision: 1 },
            enabled: true,
            discovery: DiscoveryPreferencePatch {
                cadence: Some(calendar()),
                initial_backfill: Some(InitialBackfill::Disabled),
                ..Default::default()
            },
        };
        let saved = c
            .revise_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                &name,
                0,
                &input,
            )
            .await
            .unwrap()
            .snapshot;
        let id = saved.interest.id;
        let mut fresh = context();
        fresh.discovery_bounds.calendar_allowed = false;
        assert_eq!(
            c.explain_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                id,
                1,
                fresh.clone()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Profile(
                ProfileStoreError::CalendarDisabled
            ))
        );
        fresh.operation_discovery.cadence = Some(interval(60));
        let observed = c
            .explain_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                id,
                1,
                fresh.clone(),
            )
            .await
            .unwrap();
        assert_eq!(observed.snapshot, saved);
        assert_eq!(observed.profile.policy.cadence, interval(60));
        assert_eq!(
            observed.profile.origins.cadence,
            DiscoveryProfileValueSource::OperationOverride
        );
        fresh.operation_discovery.cadence = Some(calendar());
        fresh.discovery_bounds.calendar_allowed = true;
        fresh.discovery_bounds.discovery.minimum_interval_seconds = n(3600);
        assert_eq!(
            c.explain_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                id,
                1,
                fresh.clone()
            )
            .await
            .unwrap()
            .profile
            .policy
            .cadence,
            calendar()
        );
        fresh.parallelism.operator_ceiling = 3;
        assert!(
            c.explain_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                id,
                1,
                fresh
            )
            .await
            .is_err()
        );
        assert_eq!(
            c.inspect_recurring_interest_preferences(scope.principal, scope.library, true, id, 1)
                .await
                .unwrap(),
            Some(saved)
        );
        assert_eq!(
            c.revise_recurring_interest_preferences(
                scope.principal,
                scope.library,
                false,
                &name,
                0,
                &input
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
    });
    block_on(owner.shutdown()).unwrap();
}
