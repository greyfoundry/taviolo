//! Read-only native/API contract acceptance on owned synthetic profile history.
use serde_json::{Value, json};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryCadencePreference,
        DiscoveryPatch, DiscoveryPolicyError, DiscoveryPreferenceBounds, DiscoveryPreferencePatch,
        DiscoveryPreferencePolicy, InitialBackfill,
    },
    subscriptions::{
        calendars::{
            CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
            CalendarGap, CalendarMonthOverflow, CalendarTime, CalendarWeekdays, CalendarZoneRef,
        },
        intervals::IntervalCatchUp,
    },
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{
        DiscoveryPreferenceExplanationContext as Context, DiscoveryProfileExplanationInput,
        NativeDiscoveryProfileExplanationError as Error,
        explain_discovery_preference_profile_json_v1 as explain,
        explain_discovery_profile_json_v1 as legacy_explain,
    },
    persistence::{
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        local_profiles::{
            BehaviorProfileInput, DiscoveryPreferenceProfileInput, DiscoveryProfileInput,
            ProfileKey, ProfileParent, ProfileStoreError, revise_behavior_profile,
            revise_discovery_preference_profile, revise_discovery_profile, revise_local_profile,
        },
        store::StoreOwner,
    },
};
fn n(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}
fn key(v: &str) -> ProfileKey {
    ProfileKey::parse(v).unwrap()
}
fn interval(seconds: u32) -> DiscoveryCadencePreference {
    DiscoveryCadencePreference::Interval(DiscoveryCadence {
        interval_seconds: n(seconds),
        catch_up: IntervalCatchUp::Latest,
    })
}
fn calendar() -> CalendarDefinition {
    CalendarDefinition {
        anchor: CalendarDate::new(2027, 2, 28).unwrap(),
        time: CalendarTime::new(1, 30, 0).unwrap(),
        cadence: CalendarCadence::Daily {
            every: NonZeroU16::new(2).unwrap(),
        },
        zone: CalendarZoneRef::new("Owned/Unadopted", [17; 32]).unwrap(),
        catch_up: CalendarCatchUp::Latest,
        gap: CalendarGap::ShiftForward,
        fold: CalendarFold::Both,
    }
}
fn context() -> Context {
    Context {
        default_parallelism: NonZeroU16::MIN,
        group_parallelism: None,
        operation_parallelism: None,
        default_discovery: DiscoveryPreferencePolicy {
            cadence: interval(300),
            recurring_item_limit: n(8),
            initial_backfill: InitialBackfill::Disabled,
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPreferencePatch::default(),
        subscription_discovery: DiscoveryPreferencePatch::default(),
        operation_discovery: DiscoveryPreferencePatch::default(),
        bounds: DiscoveryPreferenceBounds {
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
struct Fixture {
    root: tempfile::TempDir,
    scope: ProvisionedScope,
    config: BootstrapConfig,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("owned-preference-wire").unwrap(),
        )
        .unwrap();
        let config = Self::config(root.path(), 8);
        let f = Self {
            root,
            scope,
            config,
        };
        f.append(
            "owned-parent",
            0,
            Some(4),
            None,
            DiscoveryPreferencePatch {
                cadence: Some(DiscoveryCadencePreference::Calendar(calendar())),
                initial_backfill: Some(InitialBackfill::AllDiscovered {
                    admission_limit: n(2),
                }),
                ..Default::default()
            },
        );
        f.append(
            "owned-child",
            0,
            None,
            Some(("owned-parent", 1)),
            DiscoveryPreferencePatch {
                recurring_item_limit: Some(n(4)),
                ..Default::default()
            },
        );
        f
    }
    fn config(root: &std::path::Path, ceiling: u16) -> BootstrapConfig {
        BootstrapConfig::from_json(
            &serde_json::to_vec(
                &json!({"schema_version":1,"state_root":root,"max_parallelism":ceiling}),
            )
            .unwrap(),
        )
        .unwrap()
    }
    fn append(
        &self,
        name: &str,
        expected: u64,
        parallelism: Option<u16>,
        parent: Option<(&str, u64)>,
        discovery: DiscoveryPreferencePatch,
    ) {
        revise_discovery_preference_profile(
            self.root.path(),
            self.scope.library,
            &key(name),
            expected,
            &DiscoveryPreferenceProfileInput {
                parallelism: parallelism.map(|v| NonZeroU16::new(v).unwrap()),
                parent: parent.map(|(name, revision)| ProfileParent {
                    key: key(name),
                    revision,
                }),
                discovery,
            },
        )
        .unwrap();
    }
    fn observe(&self, name: &str, revision: u64, context: &Context) -> Value {
        let raw = explain(
            &self.config,
            self.scope.library,
            &key(name),
            revision,
            context,
        )
        .unwrap();
        assert!(
            !raw.contains("owned-parent")
                && !raw.contains("owned-child")
                && !raw.contains("owned-mixed")
        );
        let typed: taviolo_api::v1::discovery_preferences::DiscoveryPreferenceProfileExplanationObservation = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            serde_json::to_value(typed).unwrap(),
            serde_json::from_str::<Value>(&raw).unwrap()
        );
        serde_json::from_str(&raw).unwrap()
    }
    fn closed(&self) {
        let owner = StoreOwner::open(self.root.path(), NonZeroU16::MIN).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(owner.shutdown())
            .unwrap();
        assert!(!self.root.path().join("acquisition.key").exists());
    }
}

#[test]
fn preference_json_keeps_whole_desired_calendar_current_interval_and_exact_origins_after_close() {
    let f = Fixture::new();
    let mut c = context();
    c.group_discovery.recurring_item_limit = Some(n(6));
    c.subscription_discovery.order = Some(CandidateOrder::NewestObserved);
    c.operation_discovery.cadence = Some(interval(120));
    let v = f.observe("owned-child", 1, &c);
    assert_eq!(
        v,
        json!({
            "api_major":1,
            "snapshot":{"schema_version":4,"revision":"1","parallelism":null,"parent_lineage_index":1,
                "discovery":{"cadence":null,"recurring_item_limit":4,"initial_backfill":null,"order":null}},
            "parallelism":{"value":4,"ceiling":8,"source":{"kind":"profile_revision","lineage_index":1}},
            "policy":{"cadence":{"kind":"interval","interval_seconds":120,"catch_up":"latest"},"recurring_item_limit":6,
                "initial_backfill":{"kind":"all_discovered","admission_limit":2},"order":"newest_observed"},
            "bounds":{"calendar_allowed":true,"discovery":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}},
            "origins":{"cadence":{"kind":"operation_override"},"recurring_item_limit":{"kind":"group_override"},"initial_backfill":{"kind":"profile_revision","lineage_index":1},"order":{"kind":"subscription_override"}},
            "lineage":[{"revision":"1"},{"revision":"1"}]
        })
    );
    f.closed();
    let parent = f.observe("owned-parent", 1, &context());
    assert_eq!(
        parent["snapshot"]["discovery"]["cadence"],
        parent["policy"]["cadence"]
    );
    assert_eq!(
        parent["policy"]["cadence"]["definition"],
        json!({
            "anchor":{"year":2027,"month":2,"day":28},"time":{"hour":1,"minute":30,"second":0},
            "cadence":{"kind":"daily","every":2},"zone":"Owned/Unadopted","fingerprint":vec![17;32],
            "catch_up":"latest","gap":"shift_forward","fold":"both"
        })
    );
    f.closed();
}

#[test]
fn preference_json_preserves_mixed_legacy_kinds_and_cold_exact_selection_after_later_heads() {
    let f = Fixture::new();
    let k = key("owned-mixed");
    revise_local_profile(f.root.path(), f.scope.library, &k, 0, 2).unwrap();
    revise_behavior_profile(
        f.root.path(),
        f.scope.library,
        &k,
        1,
        &BehaviorProfileInput {
            parallelism: None,
            parent: Some(ProfileParent {
                key: key("owned-mixed"),
                revision: 1,
            }),
        },
    )
    .unwrap();
    revise_discovery_profile(
        f.root.path(),
        f.scope.library,
        &k,
        2,
        &DiscoveryProfileInput {
            parallelism: None,
            parent: Some(ProfileParent {
                key: key("owned-mixed"),
                revision: 2,
            }),
            discovery: DiscoveryPatch {
                cadence: Some(DiscoveryCadence {
                    interval_seconds: n(60),
                    catch_up: IntervalCatchUp::All,
                }),
                ..Default::default()
            },
        },
    )
    .unwrap();
    f.append(
        "owned-mixed",
        3,
        None,
        Some(("owned-mixed", 3)),
        DiscoveryPreferencePatch {
            cadence: Some(DiscoveryCadencePreference::Calendar(calendar())),
            ..Default::default()
        },
    );
    f.append(
        "owned-mixed",
        4,
        Some(3),
        None,
        DiscoveryPreferencePatch {
            cadence: Some(interval(120)),
            ..Default::default()
        },
    );
    let legacy = DiscoveryProfileExplanationInput::from_reader(
        serde_json::to_vec(&json!({"key":"owned-mixed","context":{
            "default_parallelism":1,"default_discovery":{
                "cadence":{"interval_seconds":300,"catch_up":"all"},"recurring_item_limit":8,
                "initial_backfill":{"kind":"disabled"},"order":"oldest_observed"},
            "bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}
        }})).unwrap().as_slice(),
    ).unwrap();
    assert_eq!(
        legacy_explain(&f.config, f.scope.library, 4, &legacy),
        Err(Error::Profile(ProfileStoreError::UnsupportedSchema))
    );
    f.closed();
    for revision in 1..=5 {
        let v = f.observe("owned-mixed", revision, &context());
        assert_eq!(v["snapshot"]["schema_version"], revision.min(4));
        assert_eq!(v["snapshot"]["revision"], revision.to_string());
        assert_eq!(v["parallelism"]["value"], if revision == 5 { 3 } else { 2 });
        assert_eq!(
            v["policy"]["cadence"]["kind"],
            if revision == 4 {
                "calendar"
            } else {
                "interval"
            }
        );
        if revision < 3 {
            assert!(v["snapshot"]["discovery"]["cadence"].is_null());
        }
        f.closed();
    }
    let child = f.observe("owned-mixed", 4, &context());
    assert_eq!(
        child["lineage"],
        json!([{"revision":"4"},{"revision":"3"},{"revision":"2"},{"revision":"1"}])
    );
    assert_eq!(
        child["parallelism"]["source"],
        json!({"kind":"profile_revision","lineage_index":3})
    );
    f.closed();
}

#[test]
fn preference_json_preserves_all_recurrences_and_explicit_civil_policies_without_adopting_rules() {
    let f = Fixture::new();
    let mut revision = 0;
    for (cadence, expected) in [
        (
            CalendarCadence::Daily {
                every: NonZeroU16::new(2).unwrap(),
            },
            json!({"kind":"daily","every":2}),
        ),
        (
            CalendarCadence::Weekly {
                every: NonZeroU16::new(3).unwrap(),
                days: CalendarWeekdays::new(65).unwrap(),
            },
            json!({"kind":"weekly","every":3,"days":65}),
        ),
        (
            CalendarCadence::Monthly {
                every: NonZeroU16::MIN,
                day: 31,
                missing: CalendarMonthOverflow::LastDay,
            },
            json!({"kind":"monthly","every":1,"day":31,"missing":"last_day"}),
        ),
        (
            CalendarCadence::Monthly {
                every: NonZeroU16::new(2).unwrap(),
                day: 30,
                missing: CalendarMonthOverflow::Skip,
            },
            json!({"kind":"monthly","every":2,"day":30,"missing":"skip"}),
        ),
    ] {
        for (gap, gap_name) in [
            (CalendarGap::Skip, "skip"),
            (CalendarGap::ShiftForward, "shift_forward"),
            (CalendarGap::Reject, "reject"),
        ] {
            for (fold, fold_name) in [
                (CalendarFold::Earlier, "earlier"),
                (CalendarFold::Later, "later"),
                (CalendarFold::Both, "both"),
                (CalendarFold::Reject, "reject"),
            ] {
                let mut d = calendar();
                d.cadence = cadence;
                d.gap = gap;
                d.fold = fold;
                d.catch_up = CalendarCatchUp::All;
                f.append(
                    "civil-choices",
                    revision,
                    None,
                    None,
                    DiscoveryPreferencePatch {
                        cadence: Some(DiscoveryCadencePreference::Calendar(d)),
                        ..Default::default()
                    },
                );
                revision += 1;
                let v = f.observe("civil-choices", revision, &context());
                let d = &v["policy"]["cadence"]["definition"];
                assert_eq!(d["cadence"], expected);
                assert_eq!(d["gap"], gap_name);
                assert_eq!(d["fold"], fold_name);
                assert_eq!(d["catch_up"], "all");
            }
        }
    }
    assert_eq!(revision, 48);
    f.closed();
}

#[test]
fn preference_json_rechecks_fresh_calendar_conditions_without_clamping_or_changing_history() {
    let f = Fixture::new();
    let before = f.observe("owned-child", 1, &context());
    let mut c = context();
    c.bounds.discovery.minimum_interval_seconds = n(3600);
    assert_eq!(
        f.observe("owned-child", 1, &c)["policy"]["cadence"]["kind"],
        "calendar"
    );
    f.closed();
    c.bounds.discovery.minimum_interval_seconds = n(30);
    c.bounds.calendar_allowed = false;
    assert_eq!(
        explain(&f.config, f.scope.library, &key("owned-child"), 1, &c),
        Err(Error::Profile(ProfileStoreError::CalendarDisabled))
    );
    f.closed();
    c.operation_discovery.cadence = Some(interval(120));
    let interval = f.observe("owned-child", 1, &c);
    assert_eq!(interval["bounds"]["calendar_allowed"], false);
    assert_eq!(interval["policy"]["cadence"]["kind"], "interval");
    f.closed();
    assert_eq!(before, f.observe("owned-child", 1, &context()));
    f.closed();
}

#[test]
fn preference_json_retains_independent_discovery_budget_failures_and_owned_ceiling() {
    let f = Fixture::new();
    let mut c = context();
    c.bounds.discovery.max_recurring_items = 3;
    assert_eq!(
        explain(&f.config, f.scope.library, &key("owned-child"), 1, &c),
        Err(Error::Profile(ProfileStoreError::DiscoveryPolicy(
            DiscoveryPolicyError::RecurringLimitExceeded {
                requested: 4,
                maximum: 3
            }
        )))
    );
    f.closed();
    let lower = Fixture::config(f.root.path(), 3);
    assert!(matches!(
        explain(&lower, f.scope.library, &key("owned-child"), 1, &context()),
        Err(Error::Profile(ProfileStoreError::Policy(_)))
    ));
    f.closed();
    let mut c = context();
    c.operation_parallelism = NonZeroU16::new(2);
    let raw = explain(&lower, f.scope.library, &key("owned-child"), 1, &c).unwrap();
    let v: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        v["parallelism"],
        json!({"value":2,"ceiling":3,"source":{"kind":"operation_override"}})
    );
    f.closed();
    assert_eq!(
        f.observe("owned-child", 1, &context())["parallelism"]["ceiling"],
        8
    );
    f.closed();
}

#[test]
fn preference_json_separates_recent_selection_admission_and_parallelism_override_origins() {
    let f = Fixture::new();
    let mut c = context();
    c.operation_discovery.initial_backfill = Some(InitialBackfill::MostRecentObserved {
        selection_limit: n(8),
        admission_limit: n(3),
    });
    c.group_parallelism = NonZeroU16::new(3);
    let v = f.observe("owned-child", 1, &c);
    assert_eq!(
        v["policy"]["initial_backfill"],
        json!({"kind":"most_recent_observed","selection_limit":8,"admission_limit":3})
    );
    assert_eq!(
        v["origins"]["initial_backfill"],
        json!({"kind":"operation_override"})
    );
    assert_eq!(v["parallelism"]["source"], json!({"kind":"group_override"}));
    f.closed();
    c.bounds.discovery.max_backfill_admissions = 2;
    assert_eq!(
        explain(&f.config, f.scope.library, &key("owned-child"), 1, &c),
        Err(Error::Profile(ProfileStoreError::DiscoveryPolicy(
            DiscoveryPolicyError::BackfillAdmissionLimitExceeded {
                requested: 3,
                maximum: 2
            }
        )))
    );
    f.closed();
    c.bounds.discovery.max_backfill_admissions = 4;
    c.bounds.discovery.max_recent_selection = 7;
    assert_eq!(
        explain(&f.config, f.scope.library, &key("owned-child"), 1, &c),
        Err(Error::Profile(ProfileStoreError::DiscoveryPolicy(
            DiscoveryPolicyError::BackfillSelectionLimitExceeded {
                requested: 8,
                maximum: 7
            }
        )))
    );
    f.closed();
}

#[test]
fn preference_json_preserves_missing_revision_category_and_acknowledges_owner_closure() {
    let f = Fixture::new();
    assert_eq!(
        explain(
            &f.config,
            f.scope.library,
            &key("owned-child"),
            99,
            &context()
        ),
        Err(Error::Profile(ProfileStoreError::NotFound))
    );
    f.closed();
    assert_eq!(
        f.observe("owned-child", 1, &context())["snapshot"]["revision"],
        "1"
    );
    f.closed();
}

#[test]
fn preference_json_uses_existing_acknowledged_bridge_inside_an_owned_runtime() {
    let f = Fixture::new();
    let raw = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            explain(
                &f.config,
                f.scope.library,
                &key("owned-child"),
                1,
                &context(),
            )
            .unwrap()
        });
    let v: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["policy"]["cadence"]["kind"], "calendar");
    assert_eq!(v["lineage"], json!([{"revision":"1"},{"revision":"1"}]));
    f.closed();
}
