//! Draft profile explanations preserve observations without becoming commands.
use serde_json::{Value, json};
use taviolo_api::v1::discovery_profiles::{
    DiscoveryBackfill, DiscoveryCatchUp, DiscoveryOrder, DiscoveryParallelismOrigin,
    DiscoveryProfileExplanationObservation as Observation, DiscoveryValueOrigin,
};

fn observation() -> Value {
    json!({
        "api_major":1,
        "snapshot":{
            "schema_version":3,"revision":"9007199254740993","parallelism":null,
            "parent_lineage_index":1,
            "discovery":{
                "cadence":null,"recurring_item_limit":4,
                "initial_backfill":{"kind":"most_recent_observed","selection_limit":8,"admission_limit":3},
                "order":null
            }
        },
        "parallelism":{"value":4,"ceiling":8,"source":{"kind":"profile_revision","lineage_index":1}},
        "policy":{
            "cadence":{"interval_seconds":120,"catch_up":"latest"},
            "recurring_item_limit":6,"initial_backfill":{"kind":"disabled"},"order":"oldest_observed"
        },
        "bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64},
        "origins":{
            "cadence":{"kind":"operation_override"},"recurring_item_limit":{"kind":"group_override"},
            "initial_backfill":{"kind":"default"},"order":{"kind":"subscription_override"}
        },
        "lineage":[{"revision":"9007199254740993"},{"revision":"9223372036854775807"}]
    })
}

#[test]
fn discovery_explanation_roundtrip_keeps_desired_effective_bounds_and_additive_observations() {
    let original = observation();
    let mut extended = original.clone();
    extended["future_metadata"] = json!(true);
    extended["snapshot"]["discovery"]["future_metadata"] = json!("ignored");
    extended["policy"]["future_metadata"] = json!(true);
    let parsed: Observation = serde_json::from_value(extended).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), original);
}

#[test]
fn discovery_explanation_requires_explicit_optional_desired_members_and_each_origin() {
    for field in [
        "api_major",
        "snapshot",
        "parallelism",
        "policy",
        "bounds",
        "origins",
        "lineage",
    ] {
        let mut value = observation();
        value.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<Observation>(value).is_err(),
            "missing {field}"
        );
    }
    for field in [
        "schema_version",
        "revision",
        "parallelism",
        "parent_lineage_index",
        "discovery",
    ] {
        let mut value = observation();
        value["snapshot"].as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<Observation>(value).is_err(),
            "missing snapshot {field}"
        );
    }
    for field in [
        "cadence",
        "recurring_item_limit",
        "initial_backfill",
        "order",
    ] {
        let mut value = observation();
        value["snapshot"]["discovery"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(
            serde_json::from_value::<Observation>(value).is_err(),
            "missing desired {field}"
        );
        let mut value = observation();
        value["origins"].as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<Observation>(value).is_err(),
            "missing origin {field}"
        );
    }
    let mut value = observation();
    value["parallelism"]["source"]
        .as_object_mut()
        .unwrap()
        .remove("lineage_index");
    assert!(serde_json::from_value::<Observation>(value).is_err());
}

#[test]
fn discovery_explanation_future_policy_and_origin_variants_remain_explicitly_unknown() {
    let mut value = observation();
    value["policy"]["cadence"]["catch_up"] = json!("future_catch_up");
    value["policy"]["initial_backfill"] = json!({"kind":"future_backfill","future":true});
    value["policy"]["order"] = json!("future_order");
    value["parallelism"]["source"] = json!({"kind":"future_parallelism_source"});
    value["origins"]["cadence"] = json!({"kind":"future_discovery_source"});
    let parsed: Observation = serde_json::from_value(value).unwrap();
    assert!(matches!(
        parsed.policy.cadence.catch_up,
        DiscoveryCatchUp::Unknown
    ));
    assert!(matches!(
        parsed.policy.initial_backfill,
        DiscoveryBackfill::Unknown
    ));
    assert!(matches!(parsed.policy.order, DiscoveryOrder::Unknown));
    assert!(matches!(
        parsed.parallelism.source,
        DiscoveryParallelismOrigin::Unknown
    ));
    assert!(matches!(
        parsed.origins.cadence,
        DiscoveryValueOrigin::Unknown
    ));
}

#[test]
fn discovery_explanation_revision_strings_preserve_precision_and_lineage_positions_do_not_collapse()
{
    let mut value = observation();
    value["snapshot"]["revision"] = json!("9223372036854775807");
    value["lineage"][0]["revision"] = json!("9223372036854775807");
    value["lineage"][1]["revision"] = json!("9223372036854775807");
    value["origins"]["cadence"] = json!({"kind":"profile_revision","lineage_index":0});
    let parsed: Observation = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), value);
    value["snapshot"]["revision"] = json!(9007199254740993_u64);
    assert!(serde_json::from_value::<Observation>(value).is_err());
}

#[test]
fn discovery_explanation_components_keep_existing_default_contract_bytes_and_define_required_metadata()
 {
    let old = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/openapi/v1-components.json"
    ));
    let generated = format!(
        "{}\n",
        serde_json::to_string_pretty(&taviolo_api::components_schema()).unwrap()
    );
    assert_eq!(generated.as_bytes(), old.as_bytes());
    let document =
        serde_json::to_value(taviolo_api::v1::discovery_profiles::components_schema()).unwrap();
    assert_eq!(document["openapi"], "3.1.0");
    assert!(document["paths"].as_object().unwrap().is_empty());
    let schemas = document["components"]["schemas"].as_object().unwrap();
    assert_eq!(
        schemas["DiscoveryProfileExplanationObservation"]["required"],
        json!([
            "api_major",
            "snapshot",
            "parallelism",
            "policy",
            "bounds",
            "origins",
            "lineage"
        ])
    );
    assert_eq!(
        schemas["DiscoveryProfileSnapshotObservation"]["required"],
        json!([
            "schema_version",
            "revision",
            "parallelism",
            "parent_lineage_index",
            "discovery"
        ])
    );
    assert_eq!(
        schemas["DiscoveryPatchObservation"]["required"],
        json!([
            "cadence",
            "recurring_item_limit",
            "initial_backfill",
            "order"
        ])
    );
    assert_eq!(
        schemas["DiscoveryProfileLineageEntry"]["properties"]["revision"]["type"],
        "string"
    );
    assert_eq!(
        schemas["DiscoveryProfileExplanationObservation"]["properties"]["lineage"]["minItems"],
        1
    );
    assert_eq!(
        schemas["DiscoveryProfileExplanationObservation"]["properties"]["lineage"]["maxItems"],
        16
    );
}
