use serde_json::json;
use taviolo_api::v1::queue::{HttpJobObservation, HttpJobState, HttpQueueEntry};

fn job() -> serde_json::Value {
    json!({
        "api_major": 1,
        "entry": {
            "kind": "job", "id": "9223372036854775807",
            "max_bytes": "18446744073709551615", "attempts": 2,
            "max_attempts": 4294967295u32,
            "created_at_unix_seconds": "-9223372036854775808",
            "state": { "state": "ready", "not_before_unix_seconds": "9223372036854775807" }
        }
    })
}

#[test]
fn job_observation_preserves_single_record_values_without_precision_loss() {
    let original = job();
    let value: HttpJobObservation = serde_json::from_value(original.clone()).unwrap();
    assert_eq!(value.api_major, 1);
    assert_eq!(serde_json::to_value(value).unwrap(), original);
}

#[test]
fn job_observation_requires_version_and_entry_but_tolerates_additive_fields() {
    for field in ["api_major", "entry"] {
        let mut missing = job();
        missing.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<HttpJobObservation>(missing).is_err());
    }
    let mut extended = job();
    extended["future_envelope"] = json!(true);
    extended["entry"]["future_metadata"] = json!("ignored");
    let value: HttpJobObservation = serde_json::from_value(extended).unwrap();
    assert_eq!(serde_json::to_value(value).unwrap(), job());
}

#[test]
fn job_observation_keeps_unknown_record_and_state_semantics_explicit() {
    let unknown: HttpJobObservation = serde_json::from_value(json!({
        "api_major": 1, "entry": { "kind": "future_record", "future_field": true }
    }))
    .unwrap();
    assert!(matches!(unknown.entry, HttpQueueEntry::Unknown));
    let mut future_state = job();
    future_state["entry"]["state"] = json!({ "state": "future_state", "detail": true });
    let value: HttpJobObservation = serde_json::from_value(future_state).unwrap();
    assert!(matches!(
        value.entry,
        HttpQueueEntry::Job {
            state: HttpJobState::Unknown,
            ..
        }
    ));
    let blocked: HttpJobObservation = serde_json::from_value(json!({
        "api_major": 1, "entry": { "kind": "blocked", "id": "9007199254740993" }
    }))
    .unwrap();
    assert_eq!(
        serde_json::to_value(blocked).unwrap()["entry"],
        json!({ "kind": "blocked", "id": "9007199254740993" })
    );
}

#[test]
fn job_observation_schema_requires_the_envelope_and_reuses_queue_entry() {
    let schema = serde_json::to_value(taviolo_api::components_schema()).unwrap();
    let observation = &schema["components"]["schemas"]["HttpJobObservation"];
    assert_eq!(observation["type"], "object");
    assert_eq!(observation["required"], json!(["api_major", "entry"]));
    assert_eq!(
        observation["properties"]["entry"]["$ref"],
        "#/components/schemas/HttpQueueEntry"
    );
    assert_eq!(observation["properties"]["api_major"]["maximum"], 65535);
}
