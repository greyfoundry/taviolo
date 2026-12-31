use serde_json::{Value, json};

const JOB_PATH: &str = "/api/v1/libraries/{library}/http-jobs/{job}";

fn document(queue: bool) -> Value {
    serde_json::to_value(taviolo_api::browser_service_schema(queue)).unwrap()
}

// Omitting this implemented route, substituting paging, or rounding its handles
// would misdescribe the existing native job resource to SDK consumers.
#[test]
fn single_job_service_is_explicit_and_preserves_the_native_target_and_wire_model() {
    assert!(document(false)["paths"].get(JOB_PATH).is_none());
    let value = document(true);
    let path = &value["paths"][JOB_PATH];
    assert!(path.is_object(), "implemented job operation is missing");
    assert_eq!(path.as_object().unwrap().len(), 1);
    let operation = &path["get"];
    assert_eq!(operation["operationId"], "getHttpJob");
    assert_eq!(operation["security"], json!([{"browserSession":[]}]));
    assert!(operation.get("requestBody").is_none());
    let parameters = operation["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), 2);
    for name in ["library", "job"] {
        let parameter = parameters.iter().find(|p| p["name"] == name).unwrap();
        assert_eq!(parameter["in"], "path");
        assert_eq!(parameter["required"], true);
        assert_eq!(parameter["schema"]["type"], "string");
        assert_eq!(parameter["schema"]["maxLength"], 19);
        assert_eq!(parameter["schema"]["pattern"], "^[1-9][0-9]*$");
        assert!(
            parameter["description"]
                .as_str()
                .unwrap()
                .contains("9223372036854775807")
        );
        assert!(parameter["schema"].get("default").is_none());
    }
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/HttpJobObservation"
    );
    assert_eq!(
        value["components"]["schemas"]["HttpJobObservation"]["properties"]["entry"]["$ref"],
        "#/components/schemas/HttpQueueEntry"
    );
}

// Losing the missing-record problem or cookie-clearing header would break normal
// not-found and expired-session handling in a generated consumer.
#[test]
fn single_job_service_describes_missing_records_and_inactive_session_headers() {
    let value = document(true);
    let responses = &value["paths"][JOB_PATH]["get"]["responses"];
    for code in ["400", "401", "403", "404", "429", "503"] {
        let response = &responses[code];
        assert!(response.is_object(), "documented job response is missing");
        assert_eq!(
            response["content"]["application/problem+json"]["schema"]["$ref"],
            "#/components/schemas/Problem"
        );
        assert_eq!(
            response["headers"]["Cache-Control"]["schema"]["enum"],
            json!(["no-store"])
        );
        assert_eq!(
            response["headers"]["X-Content-Type-Options"]["schema"]["enum"],
            json!(["nosniff"])
        );
        assert!(response["headers"]["X-Request-ID"].is_object());
    }
    assert_eq!(
        responses["401"]["headers"]["Set-Cookie"]["schema"]["type"],
        "string"
    );
    assert_eq!(
        responses["429"]["headers"]["Retry-After"]["schema"]["enum"],
        json!(["60"])
    );
}
