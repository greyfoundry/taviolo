use serde_json::{Value, json};
use std::collections::BTreeSet;
use taviolo_api::browser_service_schema;

fn document(queue: bool) -> Value {
    serde_json::to_value(browser_service_schema(queue)).unwrap()
}
fn operations(value: &Value) -> BTreeSet<String> {
    value["paths"]
        .as_object()
        .unwrap()
        .iter()
        .flat_map(|(path, item)| {
            ["get", "post", "delete"]
                .into_iter()
                .filter_map(move |method| item.get(method).map(|_| format!("{method} {path}")))
        })
        .collect()
}

// An absent accepted route, a fictional endpoint or unconditional opt-in route breaks this contract.
#[test]
fn browser_contract_covers_all_accepted_operations_and_explicit_queue_configuration() {
    let session = document(false);
    let queue = document(true);
    let base = BTreeSet::from([
        "get /api".to_owned(),
        "get /api/v1/session".to_owned(),
        "post /api/v1/session".to_owned(),
        "delete /api/v1/session".to_owned(),
    ]);
    assert_eq!(operations(&session), base);
    assert_eq!(
        operations(&queue),
        BTreeSet::from([
            "get /api".to_owned(),
            "get /api/v1/session".to_owned(),
            "post /api/v1/session".to_owned(),
            "delete /api/v1/session".to_owned(),
            "get /api/v1/libraries/{library}/http-jobs".to_owned(),
            "get /api/v1/libraries/{library}/http-jobs/{job}".to_owned(),
        ])
    );
    assert!(
        session["paths"]
            .get("/api/v1/libraries/{library}/http-jobs")
            .is_none()
    );
    assert_eq!(queue["openapi"], "3.1.0");
    assert!(queue["info"]["title"].as_str().unwrap().contains("draft"));
    assert!(queue.get("servers").is_none());
    assert!(queue["info"].get("license").is_none());
}

// An API-token scheme, blanket authentication or optional queue authentication misstates the real router.
#[test]
fn browser_cookie_scheme_and_operation_authentication_match_the_existing_service() {
    let value = document(true);
    let scheme = &value["components"]["securitySchemes"]["browserSession"];
    assert_eq!(scheme["type"], "apiKey");
    assert_eq!(scheme["in"], "cookie");
    assert_eq!(scheme["name"], "__Host-taviolo-session");
    assert!(value.get("security").is_none());
    assert_eq!(
        value["paths"]["/api/v1/libraries/{library}/http-jobs"]["get"]["security"],
        json!([{"browserSession":[]}])
    );
    assert_eq!(
        value["paths"]["/api/v1/session"]["get"]["security"],
        json!([{}, {"browserSession":[]}])
    );
    assert_eq!(value["paths"]["/api"]["get"]["security"], json!([]));
    for method in ["post", "delete"] {
        let parameters = value["paths"]["/api/v1/session"][method]["parameters"]
            .as_array()
            .unwrap();
        for name in ["Origin", "X-Taviolo-Request"] {
            let header = parameters.iter().find(|p| p["name"] == name).unwrap();
            assert_eq!(header["in"], "header");
            assert_eq!(header["required"], true);
        }
        assert_eq!(
            parameters
                .iter()
                .find(|p| p["name"] == "X-Taviolo-Request")
                .unwrap()["schema"]["enum"],
            json!(["1"])
        );
    }
}

// Wrong DTO references or a JSON logout body would give generated consumers an incompatible response.
#[test]
fn browser_success_and_login_request_bodies_use_the_real_wire_models() {
    let value = document(true);
    for (path, method, name) in [
        ("/api", "get", "Capabilities"),
        ("/api/v1/session", "get", "SessionStatus"),
        ("/api/v1/session", "post", "SessionStatus"),
        (
            "/api/v1/libraries/{library}/http-jobs",
            "get",
            "HttpQueuePage",
        ),
    ] {
        assert_eq!(
            value["paths"][path][method]["responses"]["200"]["content"]["application/json"]["schema"]
                ["$ref"],
            format!("#/components/schemas/{name}")
        );
        assert!(value["components"]["schemas"][name].is_object());
    }
    let login = &value["paths"]["/api/v1/session"]["post"]["requestBody"];
    assert_eq!(login["required"], true);
    assert_eq!(
        login["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/SessionLogin"
    );
    let logout = &value["paths"]["/api/v1/session"]["delete"]["responses"]["204"];
    assert!(logout.is_object());
    assert!(logout.get("content").is_none());
    assert!(
        value["components"]["schemas"]["SessionLogin"]["properties"]["password"]["writeOnly"]
            .as_bool()
            .unwrap()
    );
}

// Missing or optional query positions would silently change paging semantics for generated consumers.
#[test]
fn queue_path_and_both_required_page_inputs_keep_the_native_scalar_bounds() {
    let value = document(true);
    let params = value["paths"]["/api/v1/libraries/{library}/http-jobs"]["get"]["parameters"]
        .as_array()
        .unwrap();
    assert_eq!(params.len(), 3);
    let get = |name| params.iter().find(|p| p["name"] == name).unwrap();
    for name in ["library", "after", "limit"] {
        assert_eq!(get(name)["required"], true);
    }
    assert_eq!(get("library")["in"], "path");
    assert_eq!(get("library")["schema"]["type"], "string");
    assert_eq!(get("library")["schema"]["maxLength"], 19);
    assert_eq!(get("after")["in"], "query");
    assert_eq!(get("after")["schema"]["type"], "string");
    assert_eq!(get("after")["schema"]["maxLength"], 19);
    assert_eq!(get("limit")["schema"]["type"], "integer");
    assert_eq!(get("limit")["schema"]["minimum"], 1);
    assert_eq!(get("limit")["schema"]["maximum"], 255);
    assert!(get("limit")["schema"].get("default").is_none());
}

// An omitted problem media type or cache policy would mislead normal error-handling consumers.
#[test]
fn browser_application_errors_and_shared_response_headers_remain_explicit() {
    let value = document(true);
    for (path, method) in [
        ("/api", "get"),
        ("/api/v1/session", "get"),
        ("/api/v1/session", "post"),
        ("/api/v1/session", "delete"),
        ("/api/v1/libraries/{library}/http-jobs", "get"),
    ] {
        let responses = value["paths"][path][method]["responses"]
            .as_object()
            .unwrap();
        for (code, response) in responses {
            assert_eq!(
                response["headers"]["Cache-Control"]["schema"]["enum"],
                json!(["no-store"])
            );
            assert_eq!(
                response["headers"]["X-Content-Type-Options"]["schema"]["enum"],
                json!(["nosniff"])
            );
            assert!(response["headers"]["X-Request-ID"].is_object());
            if code != "200" && code != "204" {
                assert_eq!(
                    response["content"]["application/problem+json"]["schema"]["$ref"],
                    "#/components/schemas/Problem"
                );
            }
        }
        for code in ["400", "403", "429", "503"] {
            assert!(responses.contains_key(code));
        }
        assert_eq!(
            responses["429"]["headers"]["Retry-After"]["schema"]["enum"],
            json!(["60"])
        );
    }
    assert!(
        value["paths"]["/api/v1/libraries/{library}/http-jobs"]["get"]["responses"]["401"]
            .is_object()
    );
    assert!(value["paths"]["/api/v1/session"]["post"]["responses"]["401"].is_object());
}

// Cookie issuance/deletion belongs to the header boundary; response bodies carry observations only.
#[test]
fn session_creation_and_logout_describe_cookie_transport_without_body_credentials() {
    let value = document(false);
    for (method, code) in [
        ("get", "200"),
        ("post", "200"),
        ("post", "400"),
        ("delete", "204"),
    ] {
        let header =
            &value["paths"]["/api/v1/session"][method]["responses"][code]["headers"]["Set-Cookie"];
        assert!(header.is_object());
        assert_eq!(header["schema"]["type"], "string");
    }
    let status = value["components"]["schemas"]["SessionStatus"]["properties"]
        .as_object()
        .unwrap();
    for name in ["bearer", "token", "password", "principal"] {
        assert!(!status.contains_key(name));
    }
}

// Consumers must receive reproducible reviewed artifacts with resolvable component references.
#[test]
fn reviewed_browser_service_snapshots_match_both_compositions() {
    for (queue, name) in [
        (false, "v1-browser-session.json"),
        (true, "v1-browser-http-queue.json"),
    ] {
        let generated = || {
            format!(
                "{}\n",
                serde_json::to_string_pretty(&browser_service_schema(queue)).unwrap()
            )
        };
        let first = generated();
        assert_eq!(
            first,
            generated(),
            "service generation must be deterministic"
        );
        let snapshot = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../contracts/openapi")
                .join(name),
        )
        .expect("generate and review both browser-service snapshots");
        assert_eq!(first, snapshot.replace("\r\n", "\n"));
        let value = document(queue);
        fn check_references(root: &Value, value: &Value) {
            match value {
                Value::Object(fields) => {
                    for (key, value) in fields {
                        if key == "$ref" {
                            let reference = value.as_str().unwrap();
                            assert!(
                                root.pointer(
                                    reference
                                        .strip_prefix('#')
                                        .expect("local component reference")
                                )
                                .is_some()
                            );
                        } else {
                            check_references(root, value);
                        }
                    }
                }
                Value::Array(items) => {
                    for item in items {
                        check_references(root, item);
                    }
                }
                _ => {}
            }
        }
        check_references(&value, &value);
    }
}
