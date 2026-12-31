use serde_json::{Value, json};
use taviolo_api::{
    components_schema,
    v1::queue::{HttpJobState, HttpQueueEntry, HttpQueuePage},
};

// Numeric JSON here would round installation handles and byte limits in JS clients.
#[test]
fn queue_response_preserves_large_decimal_values_and_ignores_additive_fields() {
    let expected = json!({
        "api_major": 1,
        "entries": [{
            "kind": "job", "id": "9223372036854775807",
            "max_bytes": "18446744073709551615", "attempts": 2,
            "max_attempts": 4294967295u32, "created_at_unix_seconds": "9223372036854775807",
            "state": {"state": "ready", "not_before_unix_seconds": "9223372036854775807"}
        }, {"kind": "blocked", "id": "9007199254740993"}],
        "next_after": "9007199254740993"
    });
    let mut incoming = expected.clone();
    incoming["future"] = json!(true);
    incoming["entries"][0]["future"] = json!({"value": 3});
    let parsed: HttpQueuePage = serde_json::from_value(incoming).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), expected);
}

// Future phases must not accidentally acquire Ready/Completed semantics.
#[test]
fn future_queue_kinds_and_states_are_explicitly_unknown() {
    let page: HttpQueuePage = serde_json::from_value(json!({
        "api_major": 1, "entries": [
            {"kind": "future_entry", "future": true},
            {"kind": "job", "id": "1", "max_bytes": "256", "attempts": 0,
             "max_attempts": 3, "created_at_unix_seconds": "1",
             "state": {"state": "future_phase", "future": true}}
        ], "next_after": null
    }))
    .unwrap();
    assert!(matches!(page.entries[0], HttpQueueEntry::Unknown));
    assert!(matches!(
        page.entries[1],
        HttpQueueEntry::Job {
            state: HttpJobState::Unknown,
            ..
        }
    ));
}

// Missing observations or wrong representations must not default into empty/success.
#[test]
fn required_queue_fields_and_precise_scalar_representations_are_enforced() {
    for input in [
        json!({"api_major":1}),
        json!({"entries":[]}),
        json!({"api_major":1,"entries":[{"kind":"blocked","id":1}],"next_after":null}),
        json!({"api_major":1,"entries":[{"kind":"job","id":"1"}],"next_after":null}),
        json!({"api_major":1,"entries":[],"next_after":9007199254740993u64}),
    ] {
        assert!(serde_json::from_value::<HttpQueuePage>(input).is_err());
    }
    let empty: HttpQueuePage =
        serde_json::from_value(json!({"api_major":1,"entries":[],"next_after":null})).unwrap();
    assert!(empty.entries.is_empty());
    assert_eq!(empty.next_after, None);
}

#[test]
fn queue_schema_exports_response_components_without_claiming_routes() {
    let schema = serde_json::to_value(components_schema()).unwrap();
    for name in ["HttpQueuePage", "HttpQueueEntry", "HttpJobState"] {
        assert!(schema["components"]["schemas"][name].is_object());
    }
    let required = schema["components"]["schemas"]["HttpQueuePage"]["required"]
        .as_array()
        .unwrap();
    assert!(required.contains(&Value::String("entries".into())));
    assert_eq!(schema["paths"], json!({}));
}

// A missing continuation observation must not be silently read as end-of-queue.
#[test]
fn queue_end_requires_an_explicit_nullable_continuation() {
    assert!(serde_json::from_value::<HttpQueuePage>(json!({"api_major":1,"entries":[]})).is_err());
    let schema = serde_json::to_value(components_schema()).unwrap();
    assert!(
        schema["components"]["schemas"]["HttpQueuePage"]["required"]
            .as_array()
            .unwrap()
            .contains(&Value::String("next_after".into()))
    );
}
