//! Normal draft read-only catalogue response and component compatibility.
use serde_json::{Value, json};
use taviolo_api::v1::catalogue::{
    CatalogueItemObservation, CatalogueSourceIdentityObservation, CatalogueSourceLookupObservation,
};

fn item() -> Value {
    json!({"id":"9223372036854775807", "registered_at_unix_seconds":"-9223372036854775808"})
}
fn identity() -> Value {
    json!({"id":"9007199254740993", "item_id":"9223372036854775807", "registered_at_unix_seconds":"9223372036854775807"})
}
fn provenance() -> Value {
    json!({"source_id":"9007199254740995", "identity_id":"9007199254740993", "registered_at_unix_seconds":"-1"})
}
fn lookup() -> Value {
    json!({"api_major":1,"item":item(),"identity":identity(),"provenance":provenance()})
}

#[test]
fn catalogue_item_observation_preserves_decimal_precision_and_additive_responses() {
    let original = json!({"api_major":1,"item":item()});
    let mut extended = original.clone();
    extended["future_metadata"] = json!(true);
    extended["item"]["future_metadata"] = json!("ignored");
    let value: CatalogueItemObservation = serde_json::from_value(extended).unwrap();
    assert_eq!(value.api_major, 1);
    assert_eq!(serde_json::to_value(value).unwrap(), original);
}

#[test]
fn catalogue_identity_observation_has_only_local_linkage_and_registration_metadata() {
    let original = json!({"api_major":1,"identity":identity()});
    let value: CatalogueSourceIdentityObservation =
        serde_json::from_value(original.clone()).unwrap();
    assert_eq!(serde_json::to_value(value).unwrap(), original);
    let original = lookup();
    let value: CatalogueSourceLookupObservation = serde_json::from_value(original.clone()).unwrap();
    assert_eq!(serde_json::to_value(value).unwrap(), original);
}

#[test]
fn catalogue_lookup_requires_an_explicit_optional_source_provenance_observation() {
    let mut original = lookup();
    original["provenance"] = Value::Null;
    let value: CatalogueSourceLookupObservation = serde_json::from_value(original.clone()).unwrap();
    assert!(value.provenance.is_none());
    assert_eq!(serde_json::to_value(value).unwrap(), original);
    original.as_object_mut().unwrap().remove("provenance");
    assert!(serde_json::from_value::<CatalogueSourceLookupObservation>(original).is_err());
}

#[test]
fn catalogue_response_envelopes_and_nested_identity_members_remain_required() {
    for field in ["api_major", "item", "identity"] {
        let mut value = lookup();
        value.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<CatalogueSourceLookupObservation>(value).is_err());
    }
    for (member, fields) in [
        ("item", vec!["id", "registered_at_unix_seconds"]),
        (
            "identity",
            vec!["id", "item_id", "registered_at_unix_seconds"],
        ),
        (
            "provenance",
            vec!["source_id", "identity_id", "registered_at_unix_seconds"],
        ),
    ] {
        for field in fields {
            let mut value = lookup();
            value[member].as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<CatalogueSourceLookupObservation>(value).is_err());
        }
    }
}

#[test]
fn catalogue_components_are_explicit_and_leave_existing_default_components_byte_identical() {
    let old_bytes = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/openapi/v1-components.json"
    ));
    let old = serde_json::from_str::<Value>(old_bytes).unwrap();
    let generated = format!(
        "{}\n",
        serde_json::to_string_pretty(&taviolo_api::components_schema()).unwrap()
    );
    assert_eq!(generated.as_bytes(), old_bytes.as_bytes());
    assert_eq!(
        serde_json::to_value(taviolo_api::components_schema()).unwrap(),
        old
    );
    let document = serde_json::to_value(taviolo_api::v1::catalogue::components_schema()).unwrap();
    assert_eq!(document["openapi"], "3.1.0");
    assert!(document["paths"].as_object().unwrap().is_empty());
    let schemas = document["components"]["schemas"].as_object().unwrap();
    assert_eq!(schemas.len(), 6);
    for (name, fields) in [
        ("CatalogueItem", json!(["id", "registered_at_unix_seconds"])),
        (
            "CatalogueSourceIdentity",
            json!(["id", "item_id", "registered_at_unix_seconds"]),
        ),
        (
            "CatalogueSourceProvenance",
            json!(["source_id", "identity_id", "registered_at_unix_seconds"]),
        ),
        ("CatalogueItemObservation", json!(["api_major", "item"])),
        (
            "CatalogueSourceIdentityObservation",
            json!(["api_major", "identity"]),
        ),
        (
            "CatalogueSourceLookupObservation",
            json!(["api_major", "item", "identity", "provenance"]),
        ),
    ] {
        assert_eq!(schemas[name]["required"], fields);
    }
    assert_eq!(
        schemas["CatalogueItem"]["properties"]["id"]["type"],
        "string"
    );
    assert_eq!(
        schemas["CatalogueSourceIdentity"]["properties"]["item_id"]["type"],
        "string"
    );
    assert_eq!(
        schemas["CatalogueSourceProvenance"]["properties"]["registered_at_unix_seconds"]["type"],
        "string"
    );
    assert_eq!(
        schemas["CatalogueSourceLookupObservation"]["properties"]["api_major"]["maximum"],
        65535
    );
    assert_eq!(
        serde_json::to_value(taviolo_api::components_schema()).unwrap(),
        old
    );
}
