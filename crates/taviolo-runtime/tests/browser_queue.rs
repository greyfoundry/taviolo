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
    credentials::{CredentialService, LoginName, Password, sessions::SessionService},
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
            &ProvisioningKey::parse("browser-queue").unwrap(),
        )
        .unwrap();
        let other = provision_local_scope(
            directory.path(),
            &ProvisioningKey::parse("browser-other").unwrap(),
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
                    SourceUri::from_owned("https://fixture.invalid/owned-queue-source".into())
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
fn route(library: u128, after: u64, limit: u8) -> String {
    format!("/api/v1/libraries/{library}/http-jobs?after={after}&limit={limit}")
}
async fn read(
    router: &Router,
    cookie: Option<&str>,
    library: u128,
    after: u64,
    limit: u8,
) -> Response<Body> {
    router
        .clone()
        .oneshot(request(
            "GET",
            &route(library, after, limit),
            Body::empty(),
            cookie,
        ))
        .await
        .unwrap()
}

// Missing scope, cursor/lookahead, source independence or native projection breaks this real resource.
#[test]
fn authenticated_queue_resource_pages_only_own_metadata_without_source_material() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        let cookie = login(&router).await;
        let empty = read(&router, Some(&cookie), f.scope.library.0, 0, 1).await;
        assert_eq!(empty.status(), StatusCode::OK);
        assert_eq!(
            value(empty).await,
            serde_json::json!({"api_major":1,"entries":[],"next_after":null})
        );
        let first = f.admit(f.scope, "first").await;
        f.admit(f.other, "other").await;
        let last = f.admit(f.scope, "last").await;
        // Close the owner and session handles before removing the fixture key.
        let Fixture {
            directory,
            scope,
            other,
            owner,
            credentials,
        } = f;
        drop(router);
        drop(credentials);
        owner.shutdown().await.unwrap();
        std::fs::remove_file(directory.path().join("acquisition.key")).unwrap();
        let owner = StoreOwner::open(directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let credentials =
            CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
        let router = queue_router(credentials, true, Duration::from_secs(3600));
        let response = read(&router, Some(&cookie), scope.library.0, 0, 1).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let page = value(response).await;
        assert_eq!(page["entries"].as_array().unwrap().len(), 1);
        assert_eq!(page["entries"][0]["id"], first.get().to_string());
        assert_eq!(page["entries"][0]["max_bytes"], "256");
        assert_eq!(page["entries"][0]["attempts"], 0);
        assert_eq!(page["entries"][0]["state"]["state"], "ready");
        assert_eq!(page["next_after"], first.get().to_string());
        let tail = value(read(&router, Some(&cookie), scope.library.0, first.get(), 1).await).await;
        assert_eq!(tail["entries"][0]["id"], last.get().to_string());
        assert_eq!(tail["next_after"], serde_json::Value::Null);
        let denied = read(&router, Some(&cookie), other.library.0, 0, 1).await;
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        assert!(value(denied).await.get("entries").is_none());
        assert!(!page.to_string().contains("owned-queue-source"));
        assert!(!page.to_string().contains(&cookie));
        assert!(!directory.path().join("acquisition.key").exists());
        drop(router);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn queue_resource_uses_current_grant_and_normal_logout() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        f.admit(f.scope, "observed").await;
        let cookie = login(&router).await;
        assert_eq!(
            read(&router, Some(&cookie), f.scope.library.0, 0, 1)
                .await
                .status(),
            StatusCode::OK
        );
        f.owner
            .client()
            .revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        let denied = read(&router, Some(&cookie), f.scope.library.0, 0, 1).await;
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        assert!(value(denied).await.get("entries").is_none());
        f.owner
            .client()
            .grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            read(&router, Some(&cookie), f.scope.library.0, 0, 1)
                .await
                .status(),
            StatusCode::OK
        );
        let response = router
            .clone()
            .oneshot(request(
                "DELETE",
                "/api/v1/session",
                Body::empty(),
                Some(&cookie),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let denied = read(&router, Some(&cookie), f.scope.library.0, 0, 1).await;
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        assert!(value(denied).await.get("entries").is_none());
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn queue_resource_requires_explicit_feature_and_operator_configuration() {
    let f = Fixture::new();
    let sessions = SessionService::new(f.credentials.clone(), Duration::from_secs(3600)).unwrap();
    let legacy = BrowserAuth::new(
        sessions,
        "https://queue.test",
        NonZeroU32::new(6000).unwrap(),
        NonZeroU16::new(8).unwrap(),
    )
    .unwrap()
    .router();
    let disabled = f.router(false, Duration::from_secs(3600));
    block_on(async {
        let discovery = value(
            legacy
                .clone()
                .oneshot(request("GET", "/api", Body::empty(), None))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(
            discovery["capabilities"],
            serde_json::json!(["browser-session-v1"])
        );
        assert_eq!(
            legacy
                .oneshot(request(
                    "GET",
                    &format!("/api/v1/libraries/{}/http-jobs", f.scope.library.0),
                    Body::empty(),
                    None
                ))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        let cookie = login(&disabled).await;
        assert_eq!(
            read(&disabled, Some(&cookie), f.scope.library.0, 0, 1)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn queue_resource_restores_normal_session_after_owner_reopen() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        let cookie = login(&router).await;
        let id = f.admit(f.scope, "cold").await;
        f.owner.shutdown().await.unwrap();
        let owner = StoreOwner::open(f.directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let credentials =
            CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
        let fresh = queue_router(credentials, true, Duration::from_secs(3600));
        let response = read(&fresh, Some(&cookie), f.scope.library.0, 0, 1).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            value(response).await["entries"][0]["id"],
            id.get().to_string()
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn queue_resource_honors_fixed_native_session_expiry() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(10));
    block_on(async {
        let cookie = login(&router).await;
        tokio::time::sleep(Duration::from_secs(12)).await;
        let denied = read(&router, Some(&cookie), f.scope.library.0, 0, 1).await;
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        assert!(value(denied).await.get("entries").is_none());
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn queue_resource_requires_ordinary_authentication_and_explicit_page_inputs() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        assert_eq!(
            read(&router, None, f.scope.library.0, 0, 1).await.status(),
            StatusCode::UNAUTHORIZED
        );
        let cookie = login(&router).await;
        let missing = router
            .clone()
            .oneshot(request(
                "GET",
                &format!("/api/v1/libraries/{}/http-jobs?limit=1", f.scope.library.0),
                Body::empty(),
                Some(&cookie),
            ))
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::BAD_REQUEST);
        assert!(value(missing).await.get("entries").is_none());
        let discovery = value(
            router
                .oneshot(request("GET", "/api", Body::empty(), None))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(
            discovery["capabilities"],
            serde_json::json!([
                "browser-session-v1",
                "http-queue-read-v1",
                "http-job-read-v1"
            ])
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn queue_resource_observes_normal_password_generation_change() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        let cookie = login(&router).await;
        assert_eq!(
            read(&router, Some(&cookie), f.scope.library.0, 0, 1)
                .await
                .status(),
            StatusCode::OK
        );
        f.credentials
            .set_password(
                f.scope.principal,
                &LoginName::parse("queue-user").unwrap(),
                1,
                Password::new(b"updated owned queue passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap();
        let denied = read(&router, Some(&cookie), f.scope.library.0, 0, 1).await;
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        assert!(denied.headers().contains_key("set-cookie"));
        assert!(value(denied).await.get("entries").is_none());
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn queue_resource_reports_closed_owner_without_metadata_or_internal_errors() {
    let f = Fixture::new();
    let router = f.router(true, Duration::from_secs(3600));
    block_on(async {
        let cookie = login(&router).await;
        f.admit(f.scope, "closed").await;
        f.owner.shutdown().await.unwrap();
        let unavailable = read(&router, Some(&cookie), f.scope.library.0, 0, 255).await;
        assert_eq!(unavailable.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = value(unavailable).await;
        assert!(body.get("entries").is_none());
        assert!(!body.to_string().contains("owned-queue-source"));
        assert!(!body.to_string().contains("sqlite"));
        assert!(!body.to_string().contains(&cookie));
    });
}
