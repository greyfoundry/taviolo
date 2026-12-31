use serde_json::{Value, json};

const CANCEL: &str = "/api/v1/libraries/{library}/http-jobs/{job}/cancel";

#[test]
fn control_is_a_separate_composition_with_one_additional_operation_and_strict_scope() {
    let value = serde_json::to_value(taviolo_api::browser_control_service_schema()).unwrap();
    let mut read_only = serde_json::to_value(taviolo_api::browser_service_schema(true)).unwrap();
    let operation = &value["paths"][CANCEL]["post"];
    assert_eq!(value["paths"][CANCEL].as_object().unwrap().len(), 1);
    assert_eq!(operation["operationId"], "cancelHttpJob");
    assert_eq!(operation["security"], json!([{"browserSession":[]}]));
    assert!(operation.get("requestBody").is_none());
    let parameters = operation["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), 4);
    for name in ["library", "job", "Origin", "X-Taviolo-Request"] {
        let parameter = parameters.iter().find(|p| p["name"] == name).unwrap();
        assert_eq!(parameter["required"], true);
        assert!(parameter["schema"].get("default").is_none());
        if name == "library" || name == "job" {
            assert_eq!(parameter["in"], "path");
            assert_eq!(parameter["schema"]["type"], "string");
            assert_eq!(parameter["schema"]["pattern"], "^[1-9][0-9]*$");
            assert_eq!(parameter["schema"]["maxLength"], 19);
        } else {
            assert_eq!(parameter["in"], "header");
        }
    }
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/HttpJobObservation"
    );
    for code in ["400", "401", "403", "404", "415", "429", "503"] {
        assert_eq!(
            operation["responses"][code]["content"]["application/problem+json"]["schema"]["$ref"],
            "#/components/schemas/Problem"
        );
        assert_eq!(
            operation["responses"][code]["headers"]["Cache-Control"]["schema"]["enum"],
            json!(["no-store"])
        );
        assert!(operation["responses"][code]["headers"]["X-Request-ID"].is_object());
    }
    assert!(operation["responses"]["401"]["headers"]["Set-Cookie"].is_object());
    assert_eq!(
        operation["responses"]["429"]["headers"]["Retry-After"]["schema"]["enum"],
        json!(["60"])
    );
    assert!(read_only["paths"].get(CANCEL).is_none());
    assert!(
        serde_json::to_value(taviolo_api::browser_service_schema(false)).unwrap()["paths"]
            .get(CANCEL)
            .is_none()
    );
    read_only["paths"]
        .as_object_mut()
        .unwrap()
        .insert(CANCEL.into(), value["paths"][CANCEL].clone());
    assert_eq!(
        value, read_only,
        "existing read-only service bytes/operations must not change"
    );
}

#[test]
fn control_snapshot_is_exact_and_describes_intent_without_physical_stop_guarantees() {
    let value = taviolo_api::browser_control_service_schema();
    let actual = serde_json::to_string_pretty(&value).unwrap() + "\n";
    let expected = include_str!("../../../contracts/openapi/v1-browser-http-queue-control.json")
        .replace("\r\n", "\n");
    assert_eq!(actual, expected);
    let value: Value = serde_json::from_str(&actual).unwrap();
    let description = value["paths"][CANCEL]["post"]["description"]
        .as_str()
        .unwrap();
    for fact in [
        "empty body",
        "Content-Type application/json",
        "same owned transaction",
        "idempotent",
        "running becomes cancelling",
        "reconciling",
        "terminal state is unchanged",
        "neither physical worker stop nor released capacity",
        "Lost delivery may follow commit",
    ] {
        assert!(
            description.contains(fact),
            "missing consumer contract fact: {fact}"
        );
    }
}
