use taviolo_api::v1::job_admission::{HttpJobAdmissionReceipt, HttpJobAdmissionRequest};
use utoipa::PartialSchema;

fn request(source: &str, max_bytes: &str, max_attempts: u32) -> HttpJobAdmissionRequest {
    serde_json::from_value(serde_json::json!({
        "request_key": "Owned.retry-1",
        "source": source,
        "max_bytes": max_bytes,
        "max_attempts": max_attempts,
    }))
    .unwrap()
}

#[test]
fn owned_admission_request_preserves_exact_tuple_and_redacts_source() {
    let source = "https://owned.invalid/media?format=fixture";
    let value = request(source, "4096", 3);
    assert!(!format!("{value:?}").contains(source));
    let (key, owned, bytes, attempts) = value.into_parts();
    assert_eq!(key, "Owned.retry-1");
    assert!(!format!("{owned:?}").contains(source));
    assert_eq!(owned.into_secret_string(), source);
    assert_eq!((bytes, attempts), (4096, 3));
}

#[test]
fn request_preserves_precision_for_the_largest_native_byte_budget() {
    let (_, _, bytes, attempts) =
        request("https://owned.invalid/media", "9223372036854775807", 65535).into_parts();
    assert_eq!(bytes, i64::MAX as u64);
    assert_eq!(attempts, 65535);
}

#[test]
fn owned_source_transfers_decoded_utf8_without_a_serializable_projection() {
    let value: HttpJobAdmissionRequest = serde_json::from_str(
        r#"{"request_key":"owned","source":"https://owned.invalid/\u00e9","max_bytes":"1","max_attempts":1}"#,
    )
    .unwrap();
    let (_, source, bytes, attempts) = value.into_parts();
    assert_eq!(source.into_secret_string(), "https://owned.invalid/é");
    assert_eq!((bytes, attempts), (1, 1));
}

#[test]
fn receipt_exposes_existing_safe_job_projection_and_replay() {
    let wire = serde_json::json!({
        "api_major": 1,
        "replayed": true,
        "entry": {
            "kind": "job",
            "id": "9007199254740993",
            "max_bytes": "9223372036854775807",
            "attempts": 0,
            "max_attempts": 3,
            "created_at_unix_seconds": "1800000000",
            "state": {"state":"ready","not_before_unix_seconds":"1800000000"}
        }
    });
    let receipt: HttpJobAdmissionReceipt = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(receipt).unwrap(), wire);
}

#[test]
fn request_schema_describes_owned_source_and_precision_safe_limits() {
    let value = serde_json::to_value(HttpJobAdmissionRequest::schema()).unwrap();
    let properties = &value["properties"];
    assert_eq!(properties["source"]["writeOnly"], true);
    assert_eq!(properties["source"]["minLength"], 1);
    assert_eq!(properties["source"]["maxLength"], 8192);
    assert_eq!(properties["max_bytes"]["type"], "string");
    assert_eq!(properties["max_bytes"]["maxLength"], 19);
    assert_eq!(properties["max_attempts"]["maximum"], 65535);
    let required = value["required"].as_array().unwrap();
    assert_eq!(required.len(), 4);
    for field in ["request_key", "source", "max_bytes", "max_attempts"] {
        assert!(required.contains(&serde_json::json!(field)));
    }
}

#[test]
fn admission_models_do_not_change_existing_component_or_service_documents() {
    let documents = [
        taviolo_api::components_schema(),
        taviolo_api::browser_service_schema(false),
        taviolo_api::browser_service_schema(true),
        taviolo_api::browser_control_service_schema(),
    ];
    for document in documents {
        let value = serde_json::to_value(document).unwrap();
        let schemas = value["components"]["schemas"].as_object().unwrap();
        assert!(!schemas.contains_key("HttpJobAdmissionRequest"));
        assert!(!schemas.contains_key("HttpJobAdmissionReceipt"));
    }
}
