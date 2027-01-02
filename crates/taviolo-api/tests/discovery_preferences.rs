//! Read-only calendar-capable preference observations, without execution authority.
use serde_json::{Value, json};
use taviolo_api::v1::discovery_preferences::{
    CalendarCadenceObservation, CalendarFoldObservation, CalendarGapObservation,
    CalendarMonthOverflowObservation, DiscoveryPreferenceCadenceObservation,
    DiscoveryPreferenceProfileExplanationObservation as Observation,
};

fn calendar() -> Value {
    json!({
        "anchor":{"year":2027,"month":2,"day":28},
        "time":{"hour":1,"minute":30,"second":0},
        "cadence":{"kind":"daily","every":2},
        "zone":"Owned/CalendarObservation","fingerprint":vec![17_u8;32],
        "catch_up":"latest","gap":"shift_forward","fold":"both"
    })
}
fn observation() -> Value {
    json!({
        "api_major":1,
        "snapshot":{
            "schema_version":4,"revision":"9007199254740993","parallelism":null,
            "parent_lineage_index":1,
            "discovery":{
                "cadence":{"kind":"calendar","definition":calendar()},
                "recurring_item_limit":null,"initial_backfill":null,"order":null
            }
        },
        "parallelism":{"value":4,"ceiling":8,"source":{"kind":"profile_revision","lineage_index":1}},
        "policy":{
            "cadence":{"kind":"interval","interval_seconds":120,"catch_up":"all"},
            "recurring_item_limit":6,"initial_backfill":{"kind":"disabled"},"order":"oldest_observed"
        },
        "bounds":{
            "calendar_allowed":true,
            "discovery":{"minimum_interval_seconds":30,"max_recurring_items":16,
                "max_backfill_admissions":4,"max_recent_selection":64}
        },
        "origins":{
            "cadence":{"kind":"operation_override"},"recurring_item_limit":{"kind":"group_override"},
            "initial_backfill":{"kind":"default"},"order":{"kind":"subscription_override"}
        },
        "lineage":[{"revision":"9007199254740993"},{"revision":"9223372036854775807"}]
    })
}
fn roundtrip(value: Value) {
    let parsed: Observation = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), value);
}

#[test]
fn preference_observations_keep_desired_calendar_and_current_interval_separate() {
    roundtrip(observation());
    let mut value = observation();
    value["snapshot"]["schema_version"] = json!(3);
    value["snapshot"]["discovery"]["cadence"] = Value::Null;
    value["bounds"]["calendar_allowed"] = json!(false);
    roundtrip(value);
}

#[test]
fn preference_observations_preserve_all_calendar_cadences_and_civil_choices() {
    for cadence in [
        json!({"kind":"daily","every":2}),
        json!({"kind":"weekly","every":3,"days":65}),
        json!({"kind":"monthly","every":1,"day":31,"missing":"last_day"}),
        json!({"kind":"monthly","every":2,"day":30,"missing":"skip"}),
    ] {
        for gap in ["skip", "shift_forward", "reject"] {
            for fold in ["earlier", "later", "both", "reject"] {
                let mut value = observation();
                let mut definition = calendar();
                definition["cadence"] = cadence.clone();
                definition["gap"] = json!(gap);
                definition["fold"] = json!(fold);
                value["policy"]["cadence"] = json!({"kind":"calendar","definition":definition});
                roundtrip(value);
            }
        }
    }
}

#[test]
fn preference_observations_require_explicit_sparse_fields_and_current_bounds() {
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
            "desired {field}"
        );
        let mut value = observation();
        value["origins"].as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<Observation>(value).is_err(),
            "origin {field}"
        );
    }
    for field in ["calendar_allowed", "discovery"] {
        let mut value = observation();
        value["bounds"].as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<Observation>(value).is_err(),
            "bounds {field}"
        );
    }
    for field in [
        "minimum_interval_seconds",
        "max_recurring_items",
        "max_backfill_admissions",
        "max_recent_selection",
    ] {
        let mut value = observation();
        value["bounds"]["discovery"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(
            serde_json::from_value::<Observation>(value).is_err(),
            "discovery bounds {field}"
        );
    }
}

#[test]
fn preference_observations_require_complete_envelopes_and_calendar_definitions() {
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
            "envelope {field}"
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
            "snapshot {field}"
        );
    }
    for field in [
        "anchor",
        "time",
        "cadence",
        "zone",
        "fingerprint",
        "catch_up",
        "gap",
        "fold",
    ] {
        let mut value = observation();
        value["snapshot"]["discovery"]["cadence"]["definition"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(
            serde_json::from_value::<Observation>(value).is_err(),
            "definition {field}"
        );
    }
    for size in [0, 31, 33] {
        let mut value = observation();
        value["snapshot"]["discovery"]["cadence"]["definition"]["fingerprint"] =
            json!(vec![17; size]);
        assert!(serde_json::from_value::<Observation>(value).is_err());
    }
}

#[test]
fn preference_observations_future_cadences_and_civil_policies_stay_unknown() {
    let mut value = observation();
    value["policy"]["cadence"] = json!({"kind":"future_cadence","extra":true});
    let parsed: Observation = serde_json::from_value(value).unwrap();
    assert!(matches!(
        parsed.policy.cadence,
        DiscoveryPreferenceCadenceObservation::Unknown
    ));
    let mut value = calendar();
    value["cadence"] = json!({"kind":"future_calendar","every":3});
    value["gap"] = json!("future_gap");
    value["fold"] = json!("future_fold");
    let mut envelope = observation();
    envelope["snapshot"]["discovery"]["cadence"]["definition"] = value;
    let parsed: Observation = serde_json::from_value(envelope).unwrap();
    let Some(DiscoveryPreferenceCadenceObservation::Calendar { definition }) =
        parsed.snapshot.discovery.cadence
    else {
        panic!("calendar observation lost")
    };
    assert!(matches!(
        definition.cadence,
        CalendarCadenceObservation::Unknown
    ));
    assert!(matches!(definition.gap, CalendarGapObservation::Unknown));
    assert!(matches!(definition.fold, CalendarFoldObservation::Unknown));
    let mut value = calendar();
    value["cadence"] = json!({"kind":"monthly","every":1,"day":31,"missing":"future_month"});
    let parsed: taviolo_api::v1::discovery_preferences::CalendarDefinitionObservation =
        serde_json::from_value(value).unwrap();
    assert!(matches!(
        parsed.cadence,
        CalendarCadenceObservation::Monthly {
            missing: CalendarMonthOverflowObservation::Unknown,
            ..
        }
    ));
}

#[test]
fn preference_observations_tolerate_additions_without_inventing_desired_intent() {
    let original = observation();
    let mut value = original.clone();
    value["future"] = json!(true);
    value["snapshot"]["discovery"]["future"] = json!(true);
    value["snapshot"]["discovery"]["cadence"]["future"] = json!(true);
    value["snapshot"]["discovery"]["cadence"]["definition"]["future"] = json!(true);
    value["bounds"]["future"] = json!(true);
    let parsed: Observation = serde_json::from_value(value).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), original);
}

#[test]
fn preference_observations_keep_revision_precision_and_response_local_positions() {
    let mut value = observation();
    value["snapshot"]["revision"] = json!("9223372036854775807");
    value["lineage"][0]["revision"] = json!("9223372036854775807");
    value["lineage"][1]["revision"] = json!("9223372036854775807");
    value["origins"]["cadence"] = json!({"kind":"profile_revision","lineage_index":0});
    roundtrip(value.clone());
    value["snapshot"]["revision"] = json!(9007199254740993_u64);
    assert!(serde_json::from_value::<Observation>(value).is_err());
}

#[test]
fn preference_components_define_no_routes_and_preserve_existing_documents() {
    let old = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/openapi/v1-components.json"
    ));
    assert_eq!(
        format!(
            "{}\n",
            serde_json::to_string_pretty(&taviolo_api::components_schema()).unwrap()
        ),
        old
    );
    let schema =
        serde_json::to_value(taviolo_api::v1::discovery_preferences::components_schema()).unwrap();
    assert_eq!(schema["openapi"], "3.1.0");
    assert!(schema["paths"].as_object().unwrap().is_empty());
    let models = &schema["components"]["schemas"];
    assert_eq!(
        models["DiscoveryPreferenceProfileExplanationObservation"]["required"],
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
        models["DiscoveryPreferencePatchObservation"]["required"],
        json!([
            "cadence",
            "recurring_item_limit",
            "initial_backfill",
            "order"
        ])
    );
    assert_eq!(
        models["DiscoveryPreferenceBoundsObservation"]["required"],
        json!(["calendar_allowed", "discovery"])
    );
    assert_eq!(
        models["DiscoveryPreferenceProfileExplanationObservation"]["properties"]["lineage"]["minItems"],
        1
    );
    assert_eq!(
        models["DiscoveryPreferenceProfileExplanationObservation"]["properties"]["lineage"]["maxItems"],
        16
    );
    assert_eq!(
        models["CalendarDefinitionObservation"]["properties"]["fingerprint"]["minItems"],
        32
    );
    assert_eq!(
        models["CalendarDefinitionObservation"]["properties"]["fingerprint"]["maxItems"],
        32
    );
}
