//! Versioned profile observations over disposable owned configuration state.
use serde_json::{Value, json};
use std::{num::NonZeroU16, path::Path};
use taviolo_core::policy::discovery::DiscoveryPolicyError;
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{
        self, DiscoveryProfileDesiredInput, DiscoveryProfileExplanationInput,
        NativeDiscoveryProfileExplanationError, explain_discovery_profile_json_v1,
    },
    persistence::{
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        local_profiles::{
            BehaviorProfileInput, ProfileKey, ProfileParent, ProfileStoreError,
            revise_behavior_profile, revise_local_profile,
        },
        store::StoreOwner,
    },
};

fn config(root: &Path) -> BootstrapConfig {
    BootstrapConfig::from_json(
        &serde_json::to_vec(&json!({
            "schema_version":1,"state_root":root,"max_parallelism":8
        }))
        .unwrap(),
    )
    .unwrap()
}
fn input(key: &str, overrides: bool) -> DiscoveryProfileExplanationInput {
    let mut value = json!({"key":key,"context":{
        "default_parallelism":1,
        "default_discovery":{
            "cadence":{"interval_seconds":300,"catch_up":"all"},"recurring_item_limit":8,
            "initial_backfill":{"kind":"disabled"},"order":"oldest_observed"
        },
        "bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}
    }});
    if overrides {
        value["context"]["group_discovery"] = json!({"recurring_item_limit":6});
        value["context"]["subscription_discovery"] = json!({"order":"newest_observed"});
        value["context"]["operation_discovery"] =
            json!({"cadence":{"interval_seconds":120,"catch_up":"all"}});
    }
    DiscoveryProfileExplanationInput::from_reader(serde_json::to_vec(&value).unwrap().as_slice())
        .unwrap()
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
            &ProvisioningKey::parse("profile-wire-owned").unwrap(),
        )
        .unwrap();
        let config = config(root.path());
        for value in [
            json!({"key":"owned-parent","parallelism":4,"discovery":{
                "cadence":{"interval_seconds":60,"catch_up":"latest"},
                "initial_backfill":{"kind":"all_discovered","admission_limit":2}
            }}),
            json!({"key":"owned-child","parent":{"key":"owned-parent","revision":1},"discovery":{"recurring_item_limit":4}}),
        ] {
            let desired = DiscoveryProfileDesiredInput::from_reader(
                serde_json::to_vec(&value).unwrap().as_slice(),
            )
            .unwrap();
            native::revise_discovery_profile(&config, scope.library, 0, &desired).unwrap();
        }
        Self {
            root,
            scope,
            config,
        }
    }
    fn observe(&self, key: &str, revision: u64, overrides: bool) -> Value {
        let output = explain_discovery_profile_json_v1(
            &self.config,
            self.scope.library,
            revision,
            &input(key, overrides),
        )
        .unwrap();
        assert!(
            !output.contains("owned-parent")
                && !output.contains("owned-child")
                && !output.contains("owned-scalar")
        );
        serde_json::from_str(&output).unwrap()
    }
    fn closed(&self) {
        let owner = StoreOwner::open(self.root.path(), NonZeroU16::MIN).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(owner.shutdown())
            .unwrap();
    }
}

#[test]
fn profile_json_preserves_desired_effective_bounds_and_distinct_equal_revision_origins_after_close()
{
    let f = Fixture::new();
    let value = f.observe("owned-child", 1, true);
    assert_eq!(
        value,
        json!({
            "api_major":1,
            "snapshot":{"schema_version":3,"revision":"1","parallelism":null,"parent_lineage_index":1,
                "discovery":{"cadence":null,"recurring_item_limit":4,"initial_backfill":null,"order":null}},
            "parallelism":{"value":4,"ceiling":8,"source":{"kind":"profile_revision","lineage_index":1}},
            "policy":{"cadence":{"interval_seconds":120,"catch_up":"all"},"recurring_item_limit":6,
                "initial_backfill":{"kind":"all_discovered","admission_limit":2},"order":"newest_observed"},
            "bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64},
            "origins":{"cadence":{"kind":"operation_override"},"recurring_item_limit":{"kind":"group_override"},
                "initial_backfill":{"kind":"profile_revision","lineage_index":1},"order":{"kind":"subscription_override"}},
            "lineage":[{"revision":"1"},{"revision":"1"}]
        })
    );
    f.closed();
    let without = f.observe("owned-child", 1, false);
    assert_eq!(
        without["origins"],
        json!({
            "cadence":{"kind":"profile_revision","lineage_index":1},
            "recurring_item_limit":{"kind":"profile_revision","lineage_index":0},
            "initial_backfill":{"kind":"profile_revision","lineage_index":1},"order":{"kind":"default"}
        })
    );
    assert_eq!(without["policy"]["recurring_item_limit"], 4);
    f.closed();
    assert!(!f.root.path().join("acquisition.key").exists());
}

#[test]
fn profile_json_cold_reads_keep_legacy_payload_kinds_and_exact_selection_after_later_heads() {
    let f = Fixture::new();
    let key = ProfileKey::parse("owned-scalar").unwrap();
    revise_local_profile(
        f.root.path(),
        f.scope.library,
        &ProfileKey::parse("owned-legacy-root").unwrap(),
        0,
        4,
    )
    .unwrap();
    revise_local_profile(f.root.path(), f.scope.library, &key, 0, 2).unwrap();
    revise_behavior_profile(
        f.root.path(),
        f.scope.library,
        &key,
        1,
        &BehaviorProfileInput {
            parallelism: None,
            parent: Some(ProfileParent {
                key: ProfileKey::parse("owned-legacy-root").unwrap(),
                revision: 1,
            }),
        },
    )
    .unwrap();
    let desired = DiscoveryProfileDesiredInput::from_reader(br#"{"key":"owned-scalar","parallelism":3,"discovery":{"initial_backfill":{"kind":"disabled"}}}"#.as_slice()).unwrap();
    native::revise_discovery_profile(&f.config, f.scope.library, 2, &desired).unwrap();
    let old = f.observe("owned-scalar", 1, false);
    assert_eq!(
        old["snapshot"],
        json!({"schema_version":1,"revision":"1","parallelism":2,"parent_lineage_index":null,
        "discovery":{"cadence":null,"recurring_item_limit":null,"initial_backfill":null,"order":null}})
    );
    assert_eq!(old["lineage"], json!([{"revision":"1"}]));
    assert_eq!(
        old["parallelism"],
        json!({"value":2,"ceiling":8,"source":{"kind":"profile_revision","lineage_index":0}})
    );
    f.closed();
    let sparse = f.observe("owned-scalar", 2, false);
    assert_eq!(sparse["snapshot"]["schema_version"], 2);
    assert_eq!(sparse["snapshot"]["revision"], "2");
    assert_eq!(sparse["snapshot"]["parent_lineage_index"], 1);
    assert_eq!(
        sparse["lineage"],
        json!([{"revision":"2"},{"revision":"1"}])
    );
    assert_eq!(
        sparse["policy"]["cadence"],
        json!({"interval_seconds":300,"catch_up":"all"})
    );
    f.closed();
    let current = f.observe("owned-scalar", 3, false);
    assert_eq!(current["snapshot"]["schema_version"], 3);
    assert_eq!(current["snapshot"]["revision"], "3");
    assert_eq!(
        current["policy"]["initial_backfill"],
        json!({"kind":"disabled"})
    );
    f.closed();
}

#[test]
fn profile_json_retains_original_sdk_errors_and_closes_without_clamping_current_bounds() {
    let f = Fixture::new();
    let missing = explain_discovery_profile_json_v1(
        &f.config,
        f.scope.library,
        99,
        &input("owned-child", false),
    );
    assert!(matches!(
        missing,
        Err(NativeDiscoveryProfileExplanationError::Profile(
            ProfileStoreError::NotFound
        ))
    ));
    f.closed();
    let value = json!({"key":"owned-child","context":{
        "default_parallelism":1,"default_discovery":{
            "cadence":{"interval_seconds":300,"catch_up":"all"},"recurring_item_limit":1,
            "initial_backfill":{"kind":"disabled"},"order":"oldest_observed"},
        "bounds":{"minimum_interval_seconds":30,"max_recurring_items":3,"max_backfill_admissions":4,"max_recent_selection":64}
    }});
    let limited = DiscoveryProfileExplanationInput::from_reader(
        serde_json::to_vec(&value).unwrap().as_slice(),
    )
    .unwrap();
    let result = explain_discovery_profile_json_v1(&f.config, f.scope.library, 1, &limited);
    assert!(matches!(
        result,
        Err(NativeDiscoveryProfileExplanationError::Profile(
            ProfileStoreError::DiscoveryPolicy(DiscoveryPolicyError::RecurringLimitExceeded {
                requested: 4,
                maximum: 3
            })
        ))
    ));
    f.closed();
    assert_eq!(
        f.observe("owned-child", 1, false)["policy"]["recurring_item_limit"],
        4
    );
    f.closed();
}

#[test]
fn profile_json_uses_the_existing_profile_owner_bridge_from_an_owned_runtime_context() {
    let f = Fixture::new();
    let observed = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            explain_discovery_profile_json_v1(
                &f.config,
                f.scope.library,
                1,
                &input("owned-child", false),
            )
            .unwrap()
        });
    let value: Value = serde_json::from_str(&observed).unwrap();
    assert_eq!(value["snapshot"]["revision"], "1");
    assert_eq!(value["lineage"], json!([{"revision":"1"},{"revision":"1"}]));
    f.closed();
}

#[test]
fn profile_json_keeps_recent_selection_and_admission_distinct_and_parallelism_sources_explicit() {
    let f = Fixture::new();
    let desired = DiscoveryProfileDesiredInput::from_reader(br#"{"key":"owned-recent","discovery":{"cadence":{"interval_seconds":90,"catch_up":"latest"},"initial_backfill":{"kind":"most_recent_observed","selection_limit":8,"admission_limit":3},"order":"newest_observed"}}"#.as_slice()).unwrap();
    native::revise_discovery_profile(&f.config, f.scope.library, 0, &desired).unwrap();
    let plain = f.observe("owned-recent", 1, false);
    assert_eq!(
        plain["snapshot"]["discovery"],
        json!({
            "cadence":{"interval_seconds":90,"catch_up":"latest"},"recurring_item_limit":null,
            "initial_backfill":{"kind":"most_recent_observed","selection_limit":8,"admission_limit":3},"order":"newest_observed"
        })
    );
    assert_eq!(
        plain["policy"]["initial_backfill"],
        json!({"kind":"most_recent_observed","selection_limit":8,"admission_limit":3})
    );
    assert_eq!(
        plain["parallelism"],
        json!({"value":1,"ceiling":8,"source":{"kind":"default"}})
    );
    f.closed();
    let make = |operation: bool| {
        let mut context = json!({"key":"owned-recent","context":{
            "default_parallelism":1,"group_parallelism":3,
            "default_discovery":{"cadence":{"interval_seconds":300,"catch_up":"all"},"recurring_item_limit":8,
                "initial_backfill":{"kind":"disabled"},"order":"oldest_observed"},
            "bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}
        }});
        if operation {
            context["context"]["operation_parallelism"] = json!(2);
        }
        DiscoveryProfileExplanationInput::from_reader(
            serde_json::to_vec(&context).unwrap().as_slice(),
        )
        .unwrap()
    };
    for (operation, expected) in [
        (
            false,
            json!({"value":3,"ceiling":8,"source":{"kind":"group_override"}}),
        ),
        (
            true,
            json!({"value":2,"ceiling":8,"source":{"kind":"operation_override"}}),
        ),
    ] {
        let output =
            explain_discovery_profile_json_v1(&f.config, f.scope.library, 1, &make(operation))
                .unwrap();
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["parallelism"], expected);
        assert_eq!(
            value["policy"]["initial_backfill"],
            json!({"kind":"most_recent_observed","selection_limit":8,"admission_limit":3})
        );
        f.closed();
    }
}
