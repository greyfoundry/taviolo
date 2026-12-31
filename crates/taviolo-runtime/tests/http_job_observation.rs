use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, Response, StatusCode},
};
use std::{
    num::{NonZeroU16, NonZeroU32},
    time::Duration,
};
use taviolo_core::security::Action;
use taviolo_runtime::{
    configuration::BootstrapConfig,
    credentials::{CredentialService, LoginName, Password, sessions::SessionService},
    execution::native::inspect_http_job_json_v1,
    http::BrowserAuth,
    persistence::{
        acquisitions::{AcquisitionId, AcquisitionKey, HttpAcquisitionRequest, SourceUri},
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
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
struct Fixture {
    directory: tempfile::TempDir,
    scope: ProvisionedScope,
    other: ProvisionedScope,
    owner: StoreOwner,
    credentials: CredentialService,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            directory.path(),
            &ProvisioningKey::parse("job-observation").unwrap(),
        )
        .unwrap();
        let other = provision_local_scope(
            directory.path(),
            &ProvisioningKey::parse("job-observation-other").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let credentials =
            CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
        block_on(async {
            credentials
                .set_password(
                    scope.principal,
                    &LoginName::parse("queue-user").unwrap(),
                    0,
                    Password::new(b"owned queue passphrase".to_vec()).unwrap(),
                )
                .await
                .unwrap();
            owner
                .client()
                .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            owner
                .client()
                .grant_local_action(other.principal, other.library, Action::CreateJob)
                .await
                .unwrap();
        });
        Self {
            directory,
            scope,
            other,
            owner,
            credentials,
        }
    }
    fn router(&self, operator: bool, lifetime: Duration) -> Router {
        queue_router(self.credentials.clone(), operator, lifetime)
    }
    async fn admit(&self, scope: ProvisionedScope, key: &str) -> AcquisitionId {
        self.owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse(key).unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/owned-job-source".into())
                        .unwrap(),
                    256,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap()
            .record
            .id
    }
}
fn queue_router(credentials: CredentialService, operator: bool, lifetime: Duration) -> Router {
    let sessions = SessionService::new(credentials, lifetime).unwrap();
    BrowserAuth::new_with_http_queue(
        sessions,
        "https://queue.test",
        NonZeroU32::new(6000).unwrap(),
        NonZeroU16::new(8).unwrap(),
        operator,
    )
    .unwrap()
    .router()
}
fn request(method: &str, path: &str, body: impl Into<Body>, cookie: Option<&str>) -> Request<Body> {
    let mut r = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "queue.test");
    if method == "POST" || method == "DELETE" {
        r = r
            .header("origin", "https://queue.test")
            .header("x-taviolo-request", "1");
    }
    if method == "POST" {
        r = r.header("content-type", "application/json");
    }
    if let Some(value) = cookie {
        r = r.header("cookie", value);
    }
    r.body(body.into()).unwrap()
}
async fn value(response: Response<Body>) -> serde_json::Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap()
}
async fn login(router: &Router) -> String {
    let response = router
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/session",
            r#"{"login_name":"queue-user","password":"owned queue passphrase"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let raw = response.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .to_owned();
    let cookie = cookie::Cookie::parse(raw).unwrap();
    format!("{}={}", cookie.name(), cookie.value())
}
fn route(library: u128, job: u64) -> String {
    format!("/api/v1/libraries/{library}/http-jobs/{job}")
}
async fn read(router: &Router, cookie: Option<&str>, library: u128, job: u64) -> Response<Body> {
    router
        .clone()
        .oneshot(request("GET", &route(library, job), Body::empty(), cookie))
        .await
        .unwrap()
}

// Wrong projection, extra identity/source fields or an owner left open breaks this consumer contract.
#[test]
fn cold_http_and_sdk_observe_the_same_exact_job_without_source_material() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    let (cookie, job, expected) = block_on(async {
        let cookie = login(&router).await;
        let job = f.admit(f.scope, "first").await;
        let record = f
            .owner
            .client()
            .inspect_acquisition(f.scope.principal, f.scope.library, true, job)
            .await
            .unwrap()
            .unwrap();
        let expected = serde_json::json!({"api_major":1,"entry":{
            "kind":"job","id":job.get().to_string(),"max_bytes":"256","attempts":0,"max_attempts":3,
            "created_at_unix_seconds":record.created_at.to_string(),
            "state":{"state":"ready","not_before_unix_seconds":record.created_at.to_string()}
        }});
        (cookie, job, expected)
    });
    let Fixture {
        directory,
        scope,
        other: _,
        owner,
        credentials,
    } = f;
    drop(router);
    drop(credentials);
    block_on(owner.shutdown()).unwrap();
    std::fs::remove_file(directory.path().join("acquisition.key")).unwrap();
    let owner = StoreOwner::open(directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
    let router = queue_router(credentials, true, Duration::from_secs(3600));
    block_on(async {
        let response = read(&router, Some(&cookie), scope.library.0, job.get()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        let observation = value(response).await;
        assert_eq!(observation, expected);
        let page = router
            .clone()
            .oneshot(request(
                "GET",
                &format!(
                    "/api/v1/libraries/{}/http-jobs?after=0&limit=1",
                    scope.library.0
                ),
                Body::empty(),
                Some(&cookie),
            ))
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(value(page).await["entries"][0], observation["entry"]);
        drop(router);
        owner.shutdown().await.unwrap();
    });
    let config = BootstrapConfig::from_json(&serde_json::to_vec(&serde_json::json!({"schema_version":1,"state_root":directory.path().to_str().unwrap(),"max_parallelism":1})).unwrap()).unwrap();
    let native = inspect_http_job_json_v1(&config, scope, job)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&native).unwrap(),
        expected
    );
    assert_eq!(
        inspect_http_job_json_v1(
            &config,
            scope,
            AcquisitionId::from_u64(job.get() + 1).unwrap()
        )
        .unwrap(),
        None
    );
    assert!(!directory.path().join("acquisition.key").exists());
    let reopened = StoreOwner::open(directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(reopened.shutdown()).unwrap();
}

// An absent own record and a foreign record must not become fabricated job states.
#[test]
fn job_observation_distinguishes_missing_scope_and_missing_records() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        let cookie = login(&router).await;
        let foreign = f.admit(f.other, "other").await;
        for job in [foreign.get(), foreign.get() + 1] {
            let response = read(&router, Some(&cookie), f.scope.library.0, job).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            let body = value(response).await;
            assert_eq!(body["code"], "not_found");
            assert!(body.get("entry").is_none());
        }
        assert_eq!(
            read(&router, Some(&cookie), f.other.library.0, foreign.get())
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            read(&router, None, f.scope.library.0, foreign.get())
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        drop(router);
        drop(f.credentials);
        f.owner.shutdown().await.unwrap();
    });
}

// Ordinary grant removal and logout must affect later reads, without changing session algorithms.
#[test]
fn job_observation_uses_current_grants_and_normal_logout() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        let job = f.admit(f.scope, "observed").await;
        let cookie = login(&router).await;
        assert_eq!(
            read(&router, Some(&cookie), f.scope.library.0, job.get())
                .await
                .status(),
            StatusCode::OK
        );
        f.owner
            .client()
            .revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            read(&router, Some(&cookie), f.scope.library.0, job.get())
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        f.owner
            .client()
            .grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            read(&router, Some(&cookie), f.scope.library.0, job.get())
                .await
                .status(),
            StatusCode::OK
        );
        let logout = router
            .clone()
            .oneshot(request(
                "DELETE",
                "/api/v1/session",
                Body::empty(),
                Some(&cookie),
            ))
            .await
            .unwrap();
        assert_eq!(logout.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            read(&router, Some(&cookie), f.scope.library.0, job.get())
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        drop(router);
        drop(f.credentials);
        f.owner.shutdown().await.unwrap();
    });
}

// Opting out must leave the route/capability absent; operator denial is not a successful read.
#[test]
fn job_observation_requires_explicit_feature_and_operator_configuration() {
    let f = Fixture::new();
    let legacy = BrowserAuth::new(
        SessionService::new(f.credentials.clone(), Duration::from_secs(3600)).unwrap(),
        "https://queue.test",
        NonZeroU32::new(6000).unwrap(),
        NonZeroU16::new(8).unwrap(),
    )
    .unwrap()
    .router();
    let enabled = f.router(true, Duration::from_secs(3600));
    let denied = f.router(false, Duration::from_secs(3600));
    block_on(async {
        let cookie = login(&enabled).await;
        let job = f.admit(f.scope, "configured").await;
        for (router, present) in [(&legacy, false), (&enabled, true)] {
            let discovery = value(
                router
                    .clone()
                    .oneshot(request("GET", "/api", Body::empty(), None))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(
                discovery["capabilities"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!("http-job-read-v1")),
                present
            );
        }
        assert_eq!(
            read(&legacy, Some(&cookie), f.scope.library.0, job.get())
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            read(&denied, Some(&cookie), f.scope.library.0, job.get())
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        drop(legacy);
        drop(enabled);
        drop(denied);
        drop(f.credentials);
        f.owner.shutdown().await.unwrap();
    });
}

// The single resource has no pagination query or POST/DELETE control semantics.
#[test]
fn single_job_resource_has_no_query_or_mutation_contract() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        let cookie = login(&router).await;
        let job = f.admit(f.scope, "read-only").await;
        let path = route(f.scope.library.0, job.get());
        let original =
            value(read(&router, Some(&cookie), f.scope.library.0, job.get()).await).await;
        let query = router
            .clone()
            .oneshot(request(
                "GET",
                &format!("{path}?after=0&limit=1"),
                Body::empty(),
                Some(&cookie),
            ))
            .await
            .unwrap();
        assert_eq!(query.status(), StatusCode::BAD_REQUEST);
        for method in ["POST", "DELETE"] {
            let response = router
                .clone()
                .oneshot(request(
                    method,
                    &path,
                    if method == "POST" { "{}" } else { "" },
                    Some(&cookie),
                ))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        }
        let observed =
            value(read(&router, Some(&cookie), f.scope.library.0, job.get()).await).await;
        assert_eq!(observed, original);
        drop(router);
        drop(f.credentials);
        f.owner.shutdown().await.unwrap();
    });
}

// A stopped native owner cannot yield a successful partial observation.
#[test]
fn job_observation_reports_unavailable_after_owner_closure() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        let cookie = login(&router).await;
        let job = f.admit(f.scope, "closed").await;
        f.owner.shutdown().await.unwrap();
        let response = read(&router, Some(&cookie), f.scope.library.0, job.get()).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = value(response).await;
        assert_eq!(body["code"], "unavailable");
        assert!(body.get("entry").is_none());
    });
}
