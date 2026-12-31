//! Ordinary cancellation contracts over disposable owned state and normal sessions.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, Response, StatusCode},
};
use std::{
    num::{NonZeroU16, NonZeroU32},
    time::Duration,
};
use taviolo_core::{jobs::JobState, security::Action};
use taviolo_runtime::{
    credentials::{CredentialService, LoginName, Password, sessions::SessionService},
    http::BrowserAuth,
    persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionId, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
        },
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
    other: ProvisionedScope,
    owner: StoreOwner,
    credentials: CredentialService,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            directory.path(),
            &ProvisioningKey::parse("cancel-controller").unwrap(),
        )
        .unwrap();
        let other = provision_local_scope(
            directory.path(),
            &ProvisioningKey::parse("cancel-other").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let credentials = CredentialService::new(owner.client(), NonZeroU16::MIN).unwrap();
        block_on(async {
            credentials
                .set_password(
                    scope.principal,
                    &LoginName::parse("controller").unwrap(),
                    0,
                    Password::new(b"owned cancel passphrase".to_vec()).unwrap(),
                )
                .await
                .unwrap();
            for scope in [scope, other] {
                owner
                    .client()
                    .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                    .await
                    .unwrap();
            }
        });
        Self {
            directory,
            scope,
            other,
            owner,
            credentials,
        }
    }
    fn router(&self, control: bool, operator: bool) -> Router {
        let sessions =
            SessionService::new(self.credentials.clone(), Duration::from_secs(3600)).unwrap();
        let constructor = if control {
            BrowserAuth::new_with_http_queue_control
        } else {
            BrowserAuth::new_with_http_queue
        };
        constructor(
            sessions,
            "https://cancel.test",
            NonZeroU32::new(6000).unwrap(),
            NonZeroU16::new(8).unwrap(),
            operator,
        )
        .unwrap()
        .router()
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
                    SourceUri::from_owned("https://fixture.invalid/owned-cancel".into()).unwrap(),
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
        .header("host", "cancel.test");
    if method == "POST" || method == "DELETE" {
        request = request
            .header("origin", "https://cancel.test")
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
    let value: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    if value.get("entry").is_some() {
        let document = serde_json::to_value(taviolo_api::browser_control_service_schema()).unwrap();
        assert_eq!(
            document["paths"]["/api/v1/libraries/{library}/http-jobs/{job}/cancel"]["post"]["responses"]
                ["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/HttpJobObservation"
        );
        let dto: taviolo_api::v1::queue::HttpJobObservation =
            serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(dto).unwrap(), value);
    }
    value
}
async fn login(router: &Router) -> String {
    let response = request(
        router,
        "POST",
        "/api/v1/session",
        r#"{"login_name":"controller","password":"owned cancel passphrase"}"#,
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = cookie::Cookie::parse(response.headers()["set-cookie"].to_str().unwrap()).unwrap();
    format!("{}={}", cookie.name(), cookie.value())
}
fn path(scope: ProvisionedScope, job: AcquisitionId) -> String {
    let document = serde_json::to_value(taviolo_api::browser_control_service_schema()).unwrap();
    let matches = document["paths"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, item)| item["post"]["operationId"] == "cancelHttpJob")
        .collect::<Vec<_>>();
    assert_eq!(matches.len(), 1);
    matches[0]
        .0
        .replace("{library}", &scope.library.0.to_string())
        .replace("{job}", &job.get().to_string())
}

#[test]
fn ready_cancellation_is_idempotent_and_survives_cold_reopen_without_source_key() {
    let f = Fixture::new();
    let router = f.router(true, true);
    let (cookie, job, observation) = block_on(async {
        let job = f.admit(f.scope, "ready").await;
        let cookie = login(&router).await;
        let response = request(&router, "POST", &path(f.scope, job), "", Some(&cookie)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        assert!(response.headers().contains_key("x-request-id"));
        let observation = json(response).await;
        assert_eq!(observation["api_major"], 1);
        assert_eq!(observation["entry"]["id"], job.get().to_string());
        assert_eq!(
            observation["entry"]["state"],
            serde_json::json!({"state":"cancelled"})
        );
        assert_eq!(observation["entry"]["attempts"], 0);
        let repeated = request(&router, "POST", &path(f.scope, job), "", Some(&cookie)).await;
        assert_eq!(repeated.status(), StatusCode::OK);
        assert_eq!(json(repeated).await, observation);
        (cookie, job, observation)
    });
    drop(router);
    drop(f.credentials);
    block_on(f.owner.shutdown()).unwrap();
    std::fs::remove_file(f.directory.path().join("acquisition.key")).unwrap();
    let owner = StoreOwner::open(f.directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::MIN).unwrap();
    let sessions = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
    let router = BrowserAuth::new_with_http_queue_control(
        sessions,
        "https://cancel.test",
        NonZeroU32::new(60).unwrap(),
        NonZeroU16::new(8).unwrap(),
        true,
    )
    .unwrap()
    .router();
    block_on(async {
        let response = request(&router, "POST", &path(f.scope, job), "", Some(&cookie)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(json(response).await, observation);
        drop(router);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn cancellation_keeps_running_reservations_and_reports_intent_only() {
    let f = Fixture::new();
    let router = f.router(true, true);
    block_on(async {
        let job = f.admit(f.scope, "running").await;
        let claim = f
            .owner
            .client()
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::MIN, 256).unwrap(),
                NonZeroU16::new(60).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.record.id, job);
        let cookie = login(&router).await;
        for _ in 0..2 {
            let response = request(&router, "POST", &path(f.scope, job), "", Some(&cookie)).await;
            assert_eq!(response.status(), StatusCode::OK);
            let observation = json(response).await;
            assert_eq!(
                observation["entry"]["state"],
                serde_json::json!({"state":"cancelling"})
            );
            assert_eq!(observation["entry"]["attempts"], 1);
        }
        f.admit(f.scope, "waiting").await;
        assert!(
            f.owner
                .client()
                .claim_http_acquisition(
                    true,
                    AcquisitionCapacity::new(NonZeroU16::MIN, 256).unwrap(),
                    NonZeroU16::new(60).unwrap()
                )
                .await
                .unwrap()
                .is_none()
        );
        drop(claim);
        drop(router);
        drop(f.credentials);
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn prior_owner_reconciliation_retains_and_repeats_cancellation_intent() {
    let f = Fixture::new();
    let router = f.router(true, true);
    let (job, cookie) = block_on(async {
        let job = f.admit(f.scope, "prior-owner").await;
        let claim = f
            .owner
            .client()
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::MIN, 256).unwrap(),
                NonZeroU16::new(60).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.record.id, job);
        drop(claim);
        (job, login(&router).await)
    });
    drop(router);
    drop(f.credentials);
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f.directory.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::MIN).unwrap();
    let sessions = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
    let router = BrowserAuth::new_with_http_queue_control(
        sessions,
        "https://cancel.test",
        NonZeroU32::new(60).unwrap(),
        NonZeroU16::new(8).unwrap(),
        true,
    )
    .unwrap()
    .router();
    block_on(async {
        let reconciled = owner
            .client()
            .reconcile_acquisition_leases(std::num::NonZeroU8::MIN)
            .await
            .unwrap();
        assert_eq!(reconciled.len(), 1);
        assert_eq!(
            reconciled[0].snapshot.state,
            JobState::Reconciling {
                cancel_requested: false
            }
        );
        let mut first = None;
        for _ in 0..2 {
            let response = request(&router, "POST", &path(f.scope, job), "", Some(&cookie)).await;
            assert_eq!(response.status(), StatusCode::OK);
            let observation = json(response).await;
            assert_eq!(
                observation["entry"]["state"],
                serde_json::json!({"state":"reconciling", "cancel_requested":true})
            );
            assert_eq!(observation["entry"]["attempts"], 1);
            if let Some(first) = &first {
                assert_eq!(&observation, first);
            } else {
                first = Some(observation);
            }
        }
        drop(router);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn control_requires_explicit_composition_and_current_normal_scope() {
    let f = Fixture::new();
    block_on(async {
        let job = f.admit(f.scope, "scoped").await;
        let foreign_job = f.admit(f.other, "other").await;
        let read_only = f.router(false, true);
        let cookie = login(&read_only).await;
        assert_eq!(
            request(&read_only, "POST", &path(f.scope, job), "", Some(&cookie))
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            json(request(&read_only, "GET", "/api", "", None).await).await["capabilities"],
            serde_json::json!([
                "browser-session-v1",
                "http-queue-read-v1",
                "http-job-read-v1"
            ])
        );
        let denied = f.router(true, false);
        assert_eq!(
            request(&denied, "POST", &path(f.scope, job), "", Some(&cookie))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        let router = f.router(true, true);
        assert_eq!(
            request(&router, "POST", &path(f.scope, job), "", None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            request(
                &router,
                "POST",
                &path(f.other, foreign_job),
                "",
                Some(&cookie)
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(
                &router,
                "POST",
                &path(f.scope, foreign_job),
                "",
                Some(&cookie)
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );
        f.owner
            .client()
            .revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            request(&router, "POST", &path(f.scope, job), "", Some(&cookie))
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
            request(&router, "DELETE", "/api/v1/session", "", Some(&cookie))
                .await
                .status(),
            StatusCode::NO_CONTENT
        );
        let response = request(&router, "POST", &path(f.scope, job), "", Some(&cookie)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().contains_key("set-cookie"));
        let unchanged = f
            .owner
            .client()
            .inspect_acquisition(f.scope.principal, f.scope.library, true, job)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(unchanged.snapshot.state, JobState::Ready { .. }));
        drop(read_only);
        drop(denied);
        drop(router);
        drop(f.credentials);
        f.owner.shutdown().await.unwrap();
    });
}
