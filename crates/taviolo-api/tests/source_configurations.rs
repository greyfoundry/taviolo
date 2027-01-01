use serde_json::{Value, json};
use taviolo_api::v1::source_configurations::{SourceConfiguration, SourceConfigurationObservation};

fn observation(kind: &str) -> Value {
    let limits = match kind {
        "feed" => json!({"bytes":65536,"entries":37,"depth":11,"text":2048,"representations":7}),
        "opds2" => {
            json!({"bytes":131072,"publications":41,"depth":13,"text":4096,"links":19,"nodes":8192})
        }
        "opds12" => {
            json!({"bytes":262144,"entries":43,"depth":17,"text":8192,"links":23,"events":16384,"attributes":31,"namespaces":127})
        }
        _ => unreachable!(),
    };
    json!({
        "api_major":1,
        "configuration":{
            "kind":kind,
            "metadata":{
                "source_id":"9223372036854775807",
                "revision":"9007199254740993",
                "recorded_at_unix_seconds":"-9223372036854775808",
                "current":false
            },
            "limits":limits
        }
    })
}

#[test]
fn source_configuration_observations_preserve_all_three_families_and_decimal_precision() {
    // Wrong-family projection, numeric64 conversion or lost parser ceilings fail here.
    for kind in ["feed", "opds2", "opds12"] {
        let original = observation(kind);
        let value: SourceConfigurationObservation =
            serde_json::from_value(original.clone()).unwrap();
        assert_eq!(value.api_major, 1);
        assert_eq!(serde_json::to_value(value).unwrap(), original);
    }
}

#[test]
fn source_configuration_observations_require_complete_envelopes_metadata_and_limits() {
    // Defaults for omitted head flags, historical references or bounds invent observations.
    for kind in ["feed", "opds2", "opds12"] {
        let original = observation(kind);
        for path in [
            "",
            "/configuration",
            "/configuration/metadata",
            "/configuration/limits",
        ] {
            let fields: Vec<_> = original
                .pointer(path)
                .unwrap()
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            for field in fields {
                let mut value = original.clone();
                value
                    .pointer_mut(path)
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .remove(&field);
                assert!(
                    serde_json::from_value::<SourceConfigurationObservation>(value).is_err(),
                    "{kind} {path}/{field}"
                );
            }
        }
    }
}

#[test]
fn source_configuration_observations_tolerate_additive_response_members() {
    // A future observation extension must not discard today's exact known fields.
    for kind in ["feed", "opds2", "opds12"] {
        let mut extended = observation(kind);
        for path in [
            "",
            "/configuration",
            "/configuration/metadata",
            "/configuration/limits",
        ] {
            extended
                .pointer_mut(path)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert("future_observation".into(), json!(true));
        }
        let value: SourceConfigurationObservation = serde_json::from_value(extended).unwrap();
        assert_eq!(serde_json::to_value(value).unwrap(), observation(kind));
    }
}

#[test]
fn unknown_source_configuration_family_is_explicit_without_fabricated_parser_metadata() {
    // Mapping a future format to a known parser would supply incorrect configuration meaning.
    let value: SourceConfigurationObservation = serde_json::from_value(json!({
        "api_major":1,"configuration":{"kind":"future_format","future_limits":{"limit":3}}
    }))
    .unwrap();
    assert!(matches!(value.configuration, SourceConfiguration::Unknown));
}

#[test]
fn source_configuration_components_keep_existing_default_contract_bytes_and_define_no_routes() {
    let original = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/openapi/v1-components.json"
    ));
    let default = format!(
        "{}\n",
        serde_json::to_string_pretty(&taviolo_api::components_schema()).unwrap()
    );
    assert_eq!(default.as_bytes(), original.as_bytes());
    let doc =
        serde_json::to_value(taviolo_api::v1::source_configurations::components_schema()).unwrap();
    assert_eq!(doc["openapi"], "3.1.0");
    assert!(doc["paths"].as_object().unwrap().is_empty());
    let schemas = doc["components"]["schemas"].as_object().unwrap();
    assert_eq!(schemas.len(), 6);
    assert_eq!(
        schemas["SourceConfigurationObservation"]["required"],
        json!(["api_major", "configuration"])
    );
    assert_eq!(
        schemas["SourceConfigurationMetadata"]["required"],
        json!([
            "source_id",
            "revision",
            "recorded_at_unix_seconds",
            "current"
        ])
    );
    for field in ["source_id", "revision", "recorded_at_unix_seconds"] {
        assert_eq!(
            schemas["SourceConfigurationMetadata"]["properties"][field]["type"],
            "string"
        );
    }
    for (name, fields) in [
        (
            "FeedParserLimits",
            json!(["bytes", "entries", "depth", "text", "representations"]),
        ),
        (
            "Opds2ParserLimits",
            json!(["bytes", "publications", "depth", "text", "links", "nodes"]),
        ),
        (
            "Opds12ParserLimits",
            json!([
                "bytes",
                "entries",
                "depth",
                "text",
                "links",
                "events",
                "attributes",
                "namespaces"
            ]),
        ),
    ] {
        assert_eq!(schemas[name]["required"], fields);
    }
    assert_eq!(
        schemas["SourceConfigurationObservation"]["properties"]["api_major"]["maximum"],
        65535
    );
}
