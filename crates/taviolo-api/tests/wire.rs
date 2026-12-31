use serde_json::{Value, json};
use taviolo_api::{
    components_schema,
    v1::{Capabilities, Problem},
};

#[test]
fn unknown_response_fields_and_capability_names_are_tolerated() {
    let value: Capabilities = serde_json::from_value(json!({
        "api_major": 1,
        "capabilities": ["future.example"],
        "future_field": { "enabled": true }
    }))
    .unwrap();
    assert_eq!(value.api_major, 1);
    assert_eq!(value.capabilities, ["future.example"]);
    assert_eq!(
        serde_json::to_value(value).unwrap(),
        json!({ "api_major": 1, "capabilities": ["future.example"] })
    );
}

#[test]
fn api_major_preserves_exact_integer_boundaries() {
    for api_major in [0, 1, u16::MAX] {
        let value: Capabilities = serde_json::from_value(json!({
            "api_major": api_major, "capabilities": []
        }))
        .unwrap();
        assert_eq!(serde_json::to_value(value).unwrap()["api_major"], api_major);
    }
    for api_major in [json!(-1), json!(65536), json!(1.5), json!("1")] {
        assert!(
            serde_json::from_value::<Capabilities>(json!({
                "api_major": api_major, "capabilities": []
            }))
            .is_err()
        );
    }
}

#[test]
fn required_fields_and_list_element_types_are_not_silently_defaulted() {
    for value in [
        json!({ "api_major": 1 }),
        json!({ "capabilities": [] }),
        json!({ "api_major": 1, "capabilities": [true] }),
        json!({ "api_major": 1, "capabilities": null }),
    ] {
        assert!(serde_json::from_value::<Capabilities>(value).is_err());
    }
}

#[test]
fn problem_uses_standard_type_field_and_preserves_extension_fields() {
    let expected = json!({
        "type": "about:blank", "title": "Denied", "status": 403,
        "code": "access_denied", "request_id": "r1"
    });
    let mut response = expected.clone();
    response["future_field"] = json!(true);
    let value: Problem = serde_json::from_value(response).unwrap();
    assert_eq!(value.problem_type, "about:blank");
    let actual = serde_json::to_value(value).unwrap();
    assert_eq!(actual, expected);
    assert!(actual.get("problem_type").is_none());
}

#[test]
fn schema_exports_only_real_draft_components_and_no_endpoints() {
    let schema = serde_json::to_value(components_schema()).unwrap();
    assert_eq!(schema["openapi"], "3.1.0");
    let schemas = schema["components"]["schemas"].as_object().unwrap();
    assert_eq!(
        schemas.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "Capabilities",
            "HttpJobObservation",
            "HttpJobState",
            "HttpQueueEntry",
            "HttpQueuePage",
            "Problem",
            "SessionLogin",
            "SessionStatus"
        ]
    );
    assert_eq!(schema["paths"], json!({}));
    assert!(schema.get("servers").is_none());
    assert!(schema.get("security").is_none());
    assert!(schema["info"].get("license").is_none());
    let properties = &schemas["Problem"]["properties"];
    assert!(properties["type"].is_object());
    assert!(properties.get("problem_type").is_none());
    assert!(schema["info"]["title"].as_str().unwrap().contains("draft"));
}

#[test]
fn schema_integer_bounds_match_serde_representation() {
    let schema = serde_json::to_value(components_schema()).unwrap();
    for (name, field) in [("Capabilities", "api_major"), ("Problem", "status")] {
        let property = &schema["components"]["schemas"][name]["properties"][field];
        assert_eq!(property["minimum"], 0);
        assert_eq!(property["maximum"], u16::MAX);
    }
}

#[test]
fn problem_required_wire_names_match_schema() {
    let schema = serde_json::to_value(components_schema()).unwrap();
    let required = schema["components"]["schemas"]["Problem"]["required"]
        .as_array()
        .unwrap();
    for field in ["type", "title", "status", "code", "request_id"] {
        assert!(required.contains(&Value::String(field.to_owned())));
    }
}

#[test]
fn reviewed_snapshot_matches_deterministic_generated_components() {
    let snapshot = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/openapi/v1-components.json"
    ))
    .expect("generate the reviewed snapshot with the schema example");
    let generate = || {
        format!(
            "{}\n",
            serde_json::to_string_pretty(&components_schema()).unwrap()
        )
    };
    let first = generate();
    assert_eq!(
        first,
        generate(),
        "component generation must be deterministic"
    );
    assert_eq!(
        first,
        snapshot.replace("\r\n", "\n"),
        "regenerate and review the snapshot"
    );
}
