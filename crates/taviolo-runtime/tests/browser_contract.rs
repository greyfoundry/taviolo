use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, Response, StatusCode},
};
use std::{
    num::{NonZeroU16, NonZeroU32},
    time::Duration,
};
use taviolo_api::{
    browser_service_schema,
    v1::{
        Capabilities, Problem,
        queue::{HttpJobObservation, HttpQueuePage},
        session::SessionStatus,
    },
};
use taviolo_core::security::Action;
use taviolo_runtime::{
    credentials::{CredentialService, LoginName, Password, sessions::SessionService},
    http::BrowserAuth,
    persistence::{
        acquisitions::{AcquisitionKey, HttpAcquisitionRequest, SourceUri},
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use tower::ServiceExt;

fn block_on<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(f)
}
fn request(method: &str, target: &str, body: &str, cookie: Option<&str>) -> Request<Body> {
    let mut r = Request::builder()
        .method(method)
        .uri(target)
        .header("host", "contract.test");
    if matches!(method, "POST" | "DELETE") {
        r = r
            .header("origin", "https://contract.test")
            .header("x-taviolo-request", "1");
    }
    if method == "POST" {
        r = r.header("content-type", "application/json");
    }
    if let Some(value) = cookie {
        r = r.header("cookie", value);
    }
    r.body(Body::from(body.to_owned())).unwrap()
}
fn operation_template<'a>(
    document: &'a serde_json::Value,
    operation_id: &str,
) -> (&'a str, &'a str) {
    let mut found = Vec::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        for method in ["get", "post", "delete"] {
            if item[method]["operationId"] == operation_id {
                found.push((path.as_str(), method));
            }
        }
    }
    assert_eq!(found.len(), 1);
    found[0]
}
fn target(document: &serde_json::Value, operation_id: &str, library: u128) -> (String, String) {
    let (path, method) = operation_template(document, operation_id);
    let mut path = path.replace("{library}", &library.to_string());
    if operation_id == "listHttpJobs" {
        path.push_str("?after=0&limit=50");
    }
    (method.to_uppercase(), path)
}
async fn exchange(
    router: &Router,
    document: &serde_json::Value,
    id: &str,
    library: u128,
    body: &str,
    cookie: Option<&str>,
) -> Response<Body> {
    let (method, target) = target(document, id, library);
    router
        .clone()
        .oneshot(request(&method, &target, body, cookie))
        .await
        .unwrap()
}
async fn exchange_job(
    router: &Router,
    document: &serde_json::Value,
    library: u128,
    job: u64,
    cookie: Option<&str>,
) -> Response<Body> {
    let (method, target) = target(document, "getHttpJob", library);
    assert!(target.contains("{job}"));
    let target = target.replace("{job}", &job.to_string());
    router
        .clone()
        .oneshot(request(&method, &target, "", cookie))
        .await
        .unwrap()
}
async fn contract_response(
    document: &serde_json::Value,
    id: &str,
    response: Response<Body>,
    expected_status: StatusCode,
    _library: u128,
) -> serde_json::Value {
    assert_eq!(response.status(), expected_status);
    let (template, method) = operation_template(document, id);
    let description =
        &document["paths"][template][method.to_lowercase()]["responses"][expected_status.as_str()];
    assert!(description.is_object());
    for name in ["Cache-Control", "X-Content-Type-Options"] {
        let actual = response.headers()[name].to_str().unwrap();
        assert!(
            description["headers"][name]["schema"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x == actual)
        );
    }
    assert!(response.headers().contains_key("x-request-id"));
    if response.headers().contains_key("set-cookie") {
        assert!(description["headers"]["Set-Cookie"].is_object());
    }
    let content_type = response
        .headers()
        .get("content-type")
        .map(|value| value.to_str().unwrap().to_owned());
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    if expected_status == StatusCode::NO_CONTENT {
        assert!(bytes.is_empty());
        assert!(description.get("content").is_none());
        return serde_json::Value::Null;
    }
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let media = if expected_status.is_success() {
        "application/json"
    } else {
        "application/problem+json"
    };
    assert_eq!(content_type.as_deref(), Some(media));
    let reference = description["content"][media]["schema"]["$ref"]
        .as_str()
        .unwrap();
    let parsed = match reference {
        "#/components/schemas/Capabilities" => {
            serde_json::to_value(serde_json::from_value::<Capabilities>(body.clone()).unwrap())
                .unwrap()
        }
        "#/components/schemas/SessionStatus" => {
            serde_json::to_value(serde_json::from_value::<SessionStatus>(body.clone()).unwrap())
                .unwrap()
        }
        "#/components/schemas/HttpQueuePage" => {
            serde_json::to_value(serde_json::from_value::<HttpQueuePage>(body.clone()).unwrap())
                .unwrap()
        }
        "#/components/schemas/HttpJobObservation" => serde_json::to_value(
            serde_json::from_value::<HttpJobObservation>(body.clone()).unwrap(),
        )
        .unwrap(),
        "#/components/schemas/Problem" => {
            serde_json::to_value(serde_json::from_value::<Problem>(body.clone()).unwrap()).unwrap()
        }
        _ => panic!("unexpected contract response model"),
    };
    assert_eq!(parsed, body);
    body
}

// A wrong documented method/path/DTO/header or normal lifecycle response fails against the real native router.
#[test]
fn documented_browser_exchange_matches_native_discovery_sessions_and_queue() {
    let directory = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        directory.path(),
        &ProvisioningKey::parse("service-contract").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
    let document = serde_json::to_value(browser_service_schema(true)).unwrap();
    block_on(async {
        credentials
            .set_password(
                scope.principal,
                &LoginName::parse("service-user").unwrap(),
                0,
                Password::new(b"owned contract passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap();
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let sessions = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
        let router = BrowserAuth::new_with_http_queue(
            sessions,
            "https://contract.test",
            NonZeroU32::new(6000).unwrap(),
            NonZeroU16::new(8).unwrap(),
            true,
        )
        .unwrap()
        .router();
        let response = exchange(
            &router,
            &document,
            "getCapabilities",
            scope.library.0,
            "",
            None,
        )
        .await;
        let capabilities = contract_response(
            &document,
            "getCapabilities",
            response,
            StatusCode::OK,
            scope.library.0,
        )
        .await;
        assert_eq!(capabilities["api_major"], 1);
        assert!(
            capabilities["capabilities"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("http-queue-read-v1"))
        );
        let response = exchange(&router, &document, "getSession", scope.library.0, "", None).await;
        assert_eq!(
            contract_response(
                &document,
                "getSession",
                response,
                StatusCode::OK,
                scope.library.0
            )
            .await,
            serde_json::json!({"authenticated":false})
        );
        let response = exchange(
            &router,
            &document,
            "createSession",
            scope.library.0,
            r#"{"login_name":"service-user","password":"owned contract passphrase"}"#,
            None,
        )
        .await;
        let issued = cookie::Cookie::parse(
            response.headers()["set-cookie"]
                .to_str()
                .unwrap()
                .to_owned(),
        )
        .unwrap();
        assert_eq!(issued.secure(), Some(true));
        assert_eq!(issued.http_only(), Some(true));
        assert_eq!(issued.same_site(), Some(cookie::SameSite::Strict));
        assert_eq!(issued.path(), Some("/"));
        assert!(issued.domain().is_none());
        let cookie = format!("{}={}", issued.name(), issued.value());
        let login = contract_response(
            &document,
            "createSession",
            response,
            StatusCode::OK,
            scope.library.0,
        )
        .await;
        assert_eq!(login["authenticated"], true);
        assert!(
            login["expires_at"]
                .as_i64()
                .is_some_and(|x| x > 0 && x <= 253402300799)
        );
        let response = exchange(
            &router,
            &document,
            "getSession",
            scope.library.0,
            "",
            Some(&cookie),
        )
        .await;
        assert_eq!(
            contract_response(
                &document,
                "getSession",
                response,
                StatusCode::OK,
                scope.library.0
            )
            .await,
            login
        );
        let response = exchange(
            &router,
            &document,
            "listHttpJobs",
            scope.library.0,
            "",
            Some(&cookie),
        )
        .await;
        assert_eq!(
            contract_response(
                &document,
                "listHttpJobs",
                response,
                StatusCode::OK,
                scope.library.0
            )
            .await,
            serde_json::json!({"api_major":1,"entries":[],"next_after":null})
        );
        // Admission stores owned synthetic metadata only; this harness starts no source request.
        let job = owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("contract-job").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/contract-input".into()).unwrap(),
                    256,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap()
            .record
            .id;
        let response = exchange(
            &router,
            &document,
            "listHttpJobs",
            scope.library.0,
            "",
            Some(&cookie),
        )
        .await;
        let page = contract_response(
            &document,
            "listHttpJobs",
            response,
            StatusCode::OK,
            scope.library.0,
        )
        .await;
        assert_eq!(page["entries"].as_array().unwrap().len(), 1);
        assert_eq!(page["entries"][0]["id"], job.get().to_string());
        assert_eq!(page["next_after"], serde_json::Value::Null);
        let response = exchange_job(
            &router,
            &document,
            scope.library.0,
            job.get(),
            Some(&cookie),
        )
        .await;
        let observation = contract_response(
            &document,
            "getHttpJob",
            response,
            StatusCode::OK,
            scope.library.0,
        )
        .await;
        assert_eq!(
            observation,
            serde_json::json!({"api_major":1,"entry":page["entries"][0]})
        );
        let response = exchange_job(
            &router,
            &document,
            scope.library.0,
            job.get().checked_add(1).unwrap(),
            Some(&cookie),
        )
        .await;
        let missing = contract_response(
            &document,
            "getHttpJob",
            response,
            StatusCode::NOT_FOUND,
            scope.library.0,
        )
        .await;
        assert_eq!(missing["code"], "not_found");
        let response = exchange(
            &router,
            &document,
            "deleteSession",
            scope.library.0,
            "",
            Some(&cookie),
        )
        .await;
        let deletion = cookie::Cookie::parse(
            response.headers()["set-cookie"]
                .to_str()
                .unwrap()
                .to_owned(),
        )
        .unwrap();
        assert_eq!(deletion.max_age(), Some(time::Duration::ZERO));
        contract_response(
            &document,
            "deleteSession",
            response,
            StatusCode::NO_CONTENT,
            scope.library.0,
        )
        .await;
        let response = exchange(
            &router,
            &document,
            "getSession",
            scope.library.0,
            "",
            Some(&cookie),
        )
        .await;
        assert_eq!(
            contract_response(
                &document,
                "getSession",
                response,
                StatusCode::OK,
                scope.library.0
            )
            .await,
            serde_json::json!({"authenticated":false})
        );
        let response = exchange(
            &router,
            &document,
            "listHttpJobs",
            scope.library.0,
            "",
            Some(&cookie),
        )
        .await;
        let problem = contract_response(
            &document,
            "listHttpJobs",
            response,
            StatusCode::UNAUTHORIZED,
            scope.library.0,
        )
        .await;
        assert_eq!(problem["status"], 401);
        assert_eq!(problem["code"], "authentication_required");
        let response = exchange_job(
            &router,
            &document,
            scope.library.0,
            job.get(),
            Some(&cookie),
        )
        .await;
        let deletion = cookie::Cookie::parse(
            response.headers()["set-cookie"]
                .to_str()
                .unwrap()
                .to_owned(),
        )
        .unwrap();
        assert_eq!(deletion.max_age(), Some(time::Duration::ZERO));
        let inactive = contract_response(
            &document,
            "getHttpJob",
            response,
            StatusCode::UNAUTHORIZED,
            scope.library.0,
        )
        .await;
        assert_eq!(inactive["code"], "authentication_required");
        drop(router);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn session_only_service_contract_and_native_configuration_both_omit_the_queue() {
    let directory = tempfile::tempdir().unwrap();
    provision_local_scope(
        directory.path(),
        &ProvisioningKey::parse("session-contract").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(directory.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
    let sessions = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
    let router = BrowserAuth::new(
        sessions,
        "https://contract.test",
        NonZeroU32::new(6000).unwrap(),
        NonZeroU16::new(8).unwrap(),
    )
    .unwrap()
    .router();
    let session = serde_json::to_value(browser_service_schema(false)).unwrap();
    let queue = serde_json::to_value(browser_service_schema(true)).unwrap();
    assert!(
        session["paths"]
            .get("/api/v1/libraries/{library}/http-jobs")
            .is_none()
    );
    assert!(
        session["paths"]
            .get("/api/v1/libraries/{library}/http-jobs/{job}")
            .is_none()
    );
    block_on(async {
        let response = exchange(&router, &queue, "listHttpJobs", 1, "", None).await;
        // The disabled composition does not admit the queue query at its shared boundary.
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = router
            .clone()
            .oneshot(request("GET", "/api/v1/libraries/1/http-jobs", "", None))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let response = exchange_job(&router, &queue, 1, 1, None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        drop(router);
        owner.shutdown().await.unwrap();
    });
}
