use serde_json::{Value, json};

const PATH: &str = "/api/v1/libraries/{library}/http-jobs";

#[test]
fn admission_snapshot_matches_the_explicit_service_document_exactly() {
    let actual = serde_json::to_string_pretty(&taviolo_api::browser_admission_service_schema())
        .unwrap()
        + "\n";
    let expected = include_str!("../../../contracts/openapi/v1-browser-http-queue-admission.json")
        .replace("\r\n", "\n");
    assert_eq!(actual, expected);
}

#[test]
fn explicit_admission_adds_only_one_operation_and_two_owned_components() {
    let mut admission =
        serde_json::to_value(taviolo_api::browser_admission_service_schema()).unwrap();
    let control = serde_json::to_value(taviolo_api::browser_control_service_schema()).unwrap();
    let operations = admission["paths"]
        .as_object()
        .unwrap()
        .values()
        .map(|path| {
            ["get", "post", "delete"]
                .into_iter()
                .filter(|method| path.get(method).is_some())
                .count()
        })
        .sum::<usize>();
    assert_eq!(operations, 8);
    let operation = admission["paths"][PATH]["post"].clone();
    assert_eq!(operation["operationId"], "admitHttpJob");
    assert_eq!(operation["security"], json!([{"browserSession":[]}]));
    admission["paths"][PATH]
        .as_object_mut()
        .unwrap()
        .remove("post")
        .unwrap();
    for name in ["HttpJobAdmissionRequest", "HttpJobAdmissionReceipt"] {
        admission["components"]["schemas"]
            .as_object_mut()
            .unwrap()
            .remove(name)
            .unwrap();
    }
    assert_eq!(admission, control);
}

#[test]
fn admission_documents_exact_retry_receipts_and_trusted_capacity() {
    let value: Value =
        serde_json::to_value(taviolo_api::browser_admission_service_schema()).unwrap();
    let operation = &value["paths"][PATH]["post"];
    let parameters = operation["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), 3);
    for name in ["library", "Origin", "X-Taviolo-Request"] {
        let parameter = parameters.iter().find(|p| p["name"] == name).unwrap();
        assert_eq!(parameter["required"], true);
        assert!(parameter["schema"].get("default").is_none());
    }
    assert_eq!(operation["requestBody"]["required"], true);
    assert_eq!(
        operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/HttpJobAdmissionRequest"
    );
    for code in ["200", "201"] {
        assert_eq!(
            operation["responses"][code]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/HttpJobAdmissionReceipt"
        );
    }
    for code in ["400", "401", "403", "409", "415", "429", "503"] {
        assert_eq!(
            operation["responses"][code]["content"]["application/problem+json"]["schema"]["$ref"],
            "#/components/schemas/Problem"
        );
        assert_eq!(
            operation["responses"][code]["headers"]["Cache-Control"]["schema"]["enum"],
            json!(["no-store"])
        );
    }
    assert!(operation["responses"]["401"]["headers"]["Set-Cookie"].is_object());
    let description = operation["description"].as_str().unwrap();
    for fact in [
        "same owned transaction",
        "same complete request",
        "replay at capacity",
        "trusted host",
        "No worker",
        "Lost delivery may follow commit",
    ] {
        assert!(description.contains(fact), "missing consumer fact: {fact}");
    }
}
