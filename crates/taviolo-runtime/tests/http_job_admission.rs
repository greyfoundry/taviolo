//! Ordinary owned HTTP intent contracts; admission never contacts the source.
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
    http::{BrowserAuth, HttpJobAdmissionLimits},
    persistence::{
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use tower::ServiceExt;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(future)
}
struct Fixture {
    directory: tempfile::TempDir,
    scope: ProvisionedScope,
    owner: StoreOwner,
    credentials: CredentialService,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            directory.path(),
            &ProvisioningKey::parse("owned-http-admission").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let credentials = CredentialService::new(owner.client(), NonZeroU16::MIN).unwrap();
        block_on(async {
            credentials
                .set_password(
                    scope.principal,
                    &LoginName::parse("owned").unwrap(),
                    0,
                    Password::new(b"owned admission passphrase".to_vec()).unwrap(),
                )
                .await
                .unwrap();
            owner
                .client()
                .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
        });
        Self {
            directory,
            scope,
            owner,
            credentials,
        }
    }
    fn sessions(&self) -> SessionService {
        SessionService::new(self.credentials.clone(), Duration::from_secs(3600)).unwrap()
    }
    fn router(&self, pending: u32, bytes: u64, attempts: u32) -> Router {
        admission_router(self.sessions(), pending, bytes, attempts)
    }
    fn path(&self) -> String {
        format!("/api/v1/libraries/{}/http-jobs", self.scope.library.0)
    }
}
fn admission_router(sessions: SessionService, pending: u32, bytes: u64, attempts: u32) -> Router {
    BrowserAuth::new_with_http_job_admission(
        sessions,
        "https://admission.test",
        NonZeroU32::new(6000).unwrap(),
        NonZeroU16::new(8).unwrap(),
        true,
        HttpJobAdmissionLimits::new(NonZeroU32::new(pending).unwrap(), bytes, attempts).unwrap(),
    )
    .unwrap()
    .router()
}
fn body(key: &str, bytes: &str, attempts: u32) -> String {
    serde_json::json!({
        "request_key": key,
        "source": "https://fixture.invalid/owned-admission",
        "max_bytes": bytes,
        "max_attempts": attempts,
    })
    .to_string()
}
async fn request(
    router: &Router,
    method: &str,
    path: &str,
    body: &str,
    cookie: Option<&str>,
) -> Response<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "admission.test");
    if method == "POST" || method == "DELETE" {
        request = request
            .header("origin", "https://admission.test")
            .header("x-taviolo-request", "1")
            .header("content-type", "application/json");
    }
    if let Some(cookie) = cookie {
        request = request.header("cookie", cookie);
    }
    router
        .clone()
        .oneshot(request.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap()
}
async fn json(response: Response<Body>) -> serde_json::Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap()
}
async fn login(router: &Router) -> String {
    let response = request(
        router,
        "POST",
        "/api/v1/session",
        r#"{"login_name":"owned","password":"owned admission passphrase"}"#,
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    response.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}
async fn receipt(response: Response<Body>) -> serde_json::Value {
    let value = json(response).await;
    let dto: taviolo_api::v1::job_admission::HttpJobAdmissionReceipt =
        serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(dto).unwrap(), value);
    assert!(!value.to_string().contains("fixture.invalid"));
    value
}

#[test]
fn ordinary_admission_retry_at_capacity_and_cold_session_restore_are_exact() {
    let f = Fixture::new();
    let router = f.router(1, 512, 3);
    let path = f.path();
    let (cookie, original) = block_on(async {
        let cookie = login(&router).await;
        let response = request(
            &router,
            "POST",
            &path,
            &body("first", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let original = receipt(response).await;
        assert_eq!(original["replayed"], false);
        let response = request(
            &router,
            "POST",
            &path,
            &body("first", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let replay = receipt(response).await;
        assert_eq!(replay["entry"], original["entry"]);
        assert_eq!(replay["replayed"], true);
        let response = request(
            &router,
            "POST",
            &path,
            &body("second", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(json(response).await["code"], "capacity");
        let response = request(
            &router,
            "POST",
            &path,
            &body("first", "129", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert_eq!(json(response).await["code"], "request_conflict");
        (cookie, original)
    });
    drop(router);
    drop(f.credentials);
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f.directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::MIN).unwrap();
    let sessions = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
    let router = admission_router(sessions, 1, 512, 3);
    block_on(async {
        let response = request(
            &router,
            "POST",
            &path,
            &body("first", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let replay = receipt(response).await;
        assert_eq!(replay["entry"], original["entry"]);
        assert_eq!(replay["replayed"], true);
    });
    drop(router);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn existing_session_read_and_control_compositions_do_not_enable_admission() {
    let f = Fixture::new();
    let router = f.router(4, 512, 3);
    block_on(async {
        let cookie = login(&router).await;
        let sessions = || f.sessions();
        let origin = "https://admission.test";
        let rate = NonZeroU32::new(6000).unwrap();
        let slots = NonZeroU16::new(8).unwrap();
        let compositions = [
            (
                BrowserAuth::new(sessions(), origin, rate, slots).unwrap(),
                StatusCode::NOT_FOUND,
            ),
            (
                BrowserAuth::new_with_http_queue(sessions(), origin, rate, slots, true).unwrap(),
                StatusCode::METHOD_NOT_ALLOWED,
            ),
            (
                BrowserAuth::new_with_http_queue_control(sessions(), origin, rate, slots, true)
                    .unwrap(),
                StatusCode::METHOD_NOT_ALLOWED,
            ),
        ];
        for (auth, expected) in compositions {
            let response = request(
                &auth.router(),
                "POST",
                &f.path(),
                &body("selected", "128", 2),
                Some(&cookie),
            )
            .await;
            assert_eq!(response.status(), expected);
        }
        let response = request(
            &router,
            "POST",
            &f.path(),
            &body("selected", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        assert_eq!(receipt(response).await["replayed"], false);
    });
    drop(router);
    drop(f.credentials);
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn normal_logout_and_current_grant_decisions_prevent_further_intents() {
    let f = Fixture::new();
    let router = f.router(4, 512, 3);
    block_on(async {
        let cookie = login(&router).await;
        assert_eq!(
            request(&router, "DELETE", "/api/v1/session", "", Some(&cookie))
                .await
                .status(),
            StatusCode::NO_CONTENT
        );
        let response = request(
            &router,
            "POST",
            &f.path(),
            &body("after-logout", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().contains_key("set-cookie"));
        let cookie = login(&router).await;
        f.owner
            .client()
            .revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        let response = request(
            &router,
            "POST",
            &f.path(),
            &body("after-logout", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(json(response).await["code"], "access_denied");
        f.owner
            .client()
            .grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        let response = request(
            &router,
            "POST",
            &f.path(),
            &body("after-logout", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        assert_eq!(receipt(response).await["replayed"], false);
    });
    drop(router);
    drop(f.credentials);
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn trusted_request_ceilings_and_acknowledged_owner_closure_are_explicit() {
    let f = Fixture::new();
    let router = f.router(4, 128, 2);
    let cookie = block_on(async {
        let cookie = login(&router).await;
        for input in [
            body("byte-ceiling", "129", 2),
            body("attempt-ceiling", "128", 3),
        ] {
            let response = request(&router, "POST", &f.path(), &input, Some(&cookie)).await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            assert_eq!(json(response).await["code"], "invalid_request");
        }
        cookie
    });
    drop(f.credentials);
    block_on(f.owner.shutdown()).unwrap();
    block_on(async {
        let response = request(
            &router,
            "POST",
            &format!("/api/v1/libraries/{}/http-jobs", f.scope.library.0),
            &body("closed", "128", 2),
            Some(&cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(json(response).await["code"], "unavailable");
    });
}
