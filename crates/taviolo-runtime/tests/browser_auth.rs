use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, Response, StatusCode},
};
use std::{
    num::{NonZeroU16, NonZeroU32},
    time::Duration,
};
use taviolo_runtime::{
    credentials::{CredentialService, LoginName, Password, sessions::SessionService},
    http::BrowserAuth,
    persistence::{
        local_authority::{ProvisioningKey, provision_local_scope},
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
fn setup(root: &std::path::Path) -> (StoreOwner, CredentialService, Router) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("browser-fixture").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
    block_on(credentials.set_password(
        scope.principal,
        &LoginName::parse("user").unwrap(),
        0,
        Password::new(b"synthetic browser passphrase".to_vec()).unwrap(),
    ))
    .unwrap();
    let sessions = SessionService::new(credentials.clone(), Duration::from_secs(3600)).unwrap();
    let auth = BrowserAuth::new(
        sessions,
        "https://example.test",
        NonZeroU32::new(6000).unwrap(),
        NonZeroU16::new(8).unwrap(),
    )
    .unwrap();
    (owner, credentials, auth.router())
}
fn request(method: &str, route: &str, body: impl Into<Body>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(route)
        .header("host", "example.test");
    if method == "POST" || method == "DELETE" {
        builder = builder
            .header("origin", "https://example.test")
            .header("x-taviolo-request", "1");
    }
    if method == "POST" {
        builder = builder.header("content-type", "application/json");
    }
    builder.body(body.into()).unwrap()
}
async fn json(response: Response<Body>) -> serde_json::Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 16384).await.unwrap()).unwrap()
}
const LOGIN: &str = r#"{"login_name":"user","password":"synthetic browser passphrase"}"#;

#[test]
fn actual_login_cookie_replay_and_logout_use_current_native_sessions() {
    let root = tempfile::tempdir().unwrap();
    let (owner, _, router) = setup(root.path());
    block_on(async {
        let response = router
            .clone()
            .oneshot(request("POST", "/api/v1/session", LOGIN))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers()["set-cookie"].is_sensitive());
        let raw = response.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .to_owned();
        let cookie = cookie::Cookie::parse(raw).unwrap();
        assert_eq!(cookie.name(), "__Host-taviolo-session");
        assert_eq!(cookie.secure(), Some(true));
        assert_eq!(cookie.http_only(), Some(true));
        assert_eq!(cookie.same_site(), Some(cookie::SameSite::Strict));
        assert_eq!(cookie.path(), Some("/"));
        assert_eq!(cookie.domain(), None);
        let bearer = cookie.value().to_owned();
        let header = format!("{}={}", cookie.name(), bearer);
        let value = json(response).await;
        assert_eq!(value["authenticated"], true);
        assert!(value["expires_at"].is_i64());
        assert!(!value.to_string().contains(&bearer));
        let mut current = request("GET", "/api/v1/session", Body::empty());
        current
            .headers_mut()
            .insert("cookie", header.parse().unwrap());
        assert_eq!(
            json(router.clone().oneshot(current).await.unwrap()).await["authenticated"],
            true
        );
        let mut logout = request("DELETE", "/api/v1/session", Body::empty());
        logout
            .headers_mut()
            .insert("cookie", header.parse().unwrap());
        let response = router.clone().oneshot(logout).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let mut stale = request("GET", "/api/v1/session", Body::empty());
        stale
            .headers_mut()
            .insert("cookie", header.parse().unwrap());
        assert_eq!(
            json(router.oneshot(stale).await.unwrap()).await["authenticated"],
            false
        );
        owner.shutdown().await.unwrap();
    });
}

async fn sign_in(router: &Router, old: Option<&str>) -> String {
    let mut req = request("POST", "/api/v1/session", LOGIN);
    if let Some(cookie) = old {
        req.headers_mut().insert("cookie", cookie.parse().unwrap());
    }
    let response = router.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    let cookie = cookie::Cookie::parse(
        response.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .to_owned(),
    )
    .unwrap();
    format!("{}={}", cookie.name(), cookie.value())
}
async fn observed(router: &Router, cookie: &str) -> serde_json::Value {
    let mut req = request("GET", "/api/v1/session", Body::empty());
    req.headers_mut().insert("cookie", cookie.parse().unwrap());
    let response = router.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    json(response).await
}
fn fixture_sql(root: &std::path::Path, sql: &'static str) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
}
fn session_count(root: &std::path::Path) -> i64 {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let count = sqlx::query_scalar("SELECT count(*) FROM local_authenticated_sessions")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        count
    })
}

#[test]
fn discovery_reports_only_protocol_and_local_password_setup_without_account_inventory() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("discovery-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    let sessions = SessionService::new(credentials.clone(), Duration::from_secs(3600)).unwrap();
    let router = BrowserAuth::new(
        sessions,
        "https://example.test",
        NonZeroU32::new(60).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap()
    .router();
    block_on(async {
        let value = json(
            router
                .clone()
                .oneshot(request("GET", "/api", Body::empty()))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(
            value,
            serde_json::json!({"api_major":1,"capabilities":["browser-session-v1"],"local_password_setup_needed":true})
        );
        credentials
            .set_password(
                scope.principal,
                &LoginName::parse("private-user-sentinel").unwrap(),
                0,
                Password::new(b"synthetic passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap();
        let value = json(
            router
                .clone()
                .oneshot(request("GET", "/api", Body::empty()))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(value["local_password_setup_needed"], false);
        assert!(!value.to_string().contains("sentinel"));
        credentials
            .revoke_password(scope.principal, 1)
            .await
            .unwrap();
        assert_eq!(
            json(
                router
                    .oneshot(request("GET", "/api", Body::empty()))
                    .await
                    .unwrap()
            )
            .await["local_password_setup_needed"],
            true
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn origin_custom_header_fetch_metadata_and_json_type_are_checked_before_session_creation() {
    let root = tempfile::tempdir().unwrap();
    let (owner, _, router) = setup(root.path());
    block_on(async {
        for (header, value, expected) in [
            ("origin", Some("https://evil.test"), 403),
            ("origin", None, 403),
            ("origin", Some("null"), 403),
            ("x-taviolo-request", None, 403),
            ("x-taviolo-request", Some("wrong"), 403),
            ("sec-fetch-site", Some("cross-site"), 403),
            ("content-type", Some("text/plain"), 415),
            (
                "content-type",
                Some("application/x-www-form-urlencoded"),
                415,
            ),
        ] {
            let mut req = request("POST", "/api/v1/session", LOGIN);
            if let Some(value) = value {
                req.headers_mut().insert(header, value.parse().unwrap());
            } else {
                req.headers_mut().remove(header);
            }
            let response = router.clone().oneshot(req).await.unwrap();
            assert_eq!(response.status().as_u16(), expected, "{header}");
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert!(response.headers().get("set-cookie").is_none());
            assert!(!json(response).await.to_string().contains("synthetic"));
        }
        let mut req = request("POST", "/api/v1/session", LOGIN);
        req.headers_mut()
            .append("origin", "https://example.test".parse().unwrap());
        assert_eq!(
            router.clone().oneshot(req).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        let mut preflight = request("OPTIONS", "/api/v1/session", Body::empty());
        preflight
            .headers_mut()
            .insert("origin", "https://evil.test".parse().unwrap());
        let response = router.oneshot(preflight).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(
            response
                .headers()
                .get("access-control-allow-origin")
                .is_none()
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(session_count(root.path()), 0);
}

#[test]
fn host_authority_proxy_queries_methods_and_header_sizes_fail_with_safe_metadata() {
    let root = tempfile::tempdir().unwrap();
    let (owner, _, router) = setup(root.path());
    block_on(async {
        for header in [
            "forwarded",
            "x-forwarded-for",
            "x-forwarded-host",
            "x-forwarded-proto",
            "x-forwarded-port",
            "x-real-ip",
            "authorization",
        ] {
            let mut req = request("GET", "/api", Body::empty());
            req.headers_mut()
                .insert(header, "private-header-sentinel".parse().unwrap());
            let response = router.clone().oneshot(req).await.unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert!(!json(response).await.to_string().contains("sentinel"));
        }
        for (route, host, status) in [
            ("/api", None, 403),
            ("/api", Some("evil.test"), 403),
            ("http://example.test/api", Some("example.test"), 403),
            ("https://evil.test/api", Some("example.test"), 403),
            (
                "/api?password=private-query-sentinel",
                Some("example.test"),
                400,
            ),
        ] {
            let mut req = request("GET", route, Body::empty());
            if let Some(host) = host {
                req.headers_mut().insert("host", host.parse().unwrap());
            } else {
                req.headers_mut().remove("host");
            }
            let response = router.clone().oneshot(req).await.unwrap();
            assert_eq!(response.status().as_u16(), status);
            assert!(!json(response).await.to_string().contains("sentinel"));
        }
        let mut absolute = request("GET", "https://example.test/api", Body::empty());
        absolute.headers_mut().remove("host");
        assert_eq!(
            router.clone().oneshot(absolute).await.unwrap().status(),
            StatusCode::OK
        );
        let mut standard_port = request("GET", "/api", Body::empty());
        standard_port
            .headers_mut()
            .insert("host", "example.test:443".parse().unwrap());
        assert_eq!(
            router
                .clone()
                .oneshot(standard_port)
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let mut duplicate = request("GET", "/api", Body::empty());
        duplicate
            .headers_mut()
            .append("host", "example.test".parse().unwrap());
        assert_eq!(
            router.clone().oneshot(duplicate).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        let mut large = request("GET", "/api", Body::empty());
        large
            .headers_mut()
            .insert("x-large", "x".repeat(8193).parse().unwrap());
        assert_eq!(
            router.clone().oneshot(large).await.unwrap().status(),
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE
        );
        let long_path = format!("/{}", "x".repeat(2049));
        assert_eq!(
            router
                .clone()
                .oneshot(request("GET", &long_path, Body::empty()))
                .await
                .unwrap()
                .status(),
            StatusCode::URI_TOO_LONG
        );
        for (method, route, expected) in [
            ("OPTIONS", "/api/v1/session", 405),
            ("HEAD", "/api", 405),
            ("GET", "/private-route-sentinel", 404),
        ] {
            let response = router
                .clone()
                .oneshot(request(method, route, Body::empty()))
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), expected);
            if method == "HEAD" {
                assert!(
                    to_bytes(response.into_body(), 16384)
                        .await
                        .unwrap()
                        .is_empty()
                );
            } else {
                assert!(!json(response).await.to_string().contains("sentinel"));
            }
        }
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn malformed_duplicate_oversized_and_ambiguous_body_input_never_reaches_authentication() {
    let root = tempfile::tempdir().unwrap();
    let (owner, _, router) = setup(root.path());
    block_on(async {
        for body in [
            "",
            r#"{"login_name":"user","password":"x","extra":true}"#,
            r#"{"login_name":"user","password":"x","password":"y"}"#,
            r#"{"login_name":"user","password":42}"#,
            r#"{"login_name":"user","password":""}"#,
        ] {
            assert_eq!(
                router
                    .clone()
                    .oneshot(request("POST", "/api/v1/session", body))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
        assert_eq!(
            router
                .clone()
                .oneshot(request("POST", "/api/v1/session", vec![0xff]))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            router
                .clone()
                .oneshot(request("POST", "/api/v1/session", "x".repeat(8193)))
                .await
                .unwrap()
                .status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        let mut declared = request("POST", "/api/v1/session", LOGIN);
        declared
            .headers_mut()
            .insert("content-length", "8193".parse().unwrap());
        assert_eq!(
            router.clone().oneshot(declared).await.unwrap().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        let mut mismatch = request("POST", "/api/v1/session", LOGIN);
        mismatch
            .headers_mut()
            .insert("content-length", "1".parse().unwrap());
        assert_eq!(
            router.clone().oneshot(mismatch).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        let mut duplicate = request("POST", "/api/v1/session", LOGIN);
        duplicate
            .headers_mut()
            .append("content-length", "1".parse().unwrap());
        duplicate
            .headers_mut()
            .append("content-length", "1".parse().unwrap());
        assert_eq!(
            router.clone().oneshot(duplicate).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        let mut ambiguous = request("POST", "/api/v1/session", LOGIN);
        ambiguous
            .headers_mut()
            .insert("content-length", "1".parse().unwrap());
        ambiguous
            .headers_mut()
            .insert("transfer-encoding", "chunked".parse().unwrap());
        assert_eq!(
            router.clone().oneshot(ambiguous).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            router
                .clone()
                .oneshot(request("GET", "/api/v1/session", "unexpected"))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(session_count(root.path()), 0);
}

#[test]
fn wrong_unknown_and_disabled_logins_are_uniform_and_forged_or_duplicate_cookies_deny() {
    let root = tempfile::tempdir().unwrap();
    let (owner, credentials, router) = setup(root.path());
    block_on(async {
        for name in ["user", "unknown-user", "USER"] {
            let body =
                serde_json::json!({"login_name":name,"password":"synthetic wrong passphrase"})
                    .to_string();
            let response = router
                .clone()
                .oneshot(request("POST", "/api/v1/session", body))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            assert!(response.headers().get("set-cookie").is_none());
            let value = json(response).await;
            assert_eq!(value["code"], "authentication_failed");
            assert!(!value.to_string().contains("passphrase"));
        }
        let principal = credentials
            .authenticate(
                &LoginName::parse("user").unwrap(),
                Password::new(b"synthetic browser passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
            .principal();
        credentials.revoke_password(principal, 1).await.unwrap();
        assert_eq!(
            router
                .clone()
                .oneshot(request("POST", "/api/v1/session", LOGIN))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        for cookie in [
            "__Host-taviolo-session=AAAAAAAAAAAAAAAAAAAAAA",
            "__Host-taviolo-session=synthetic-invalid-value",
            "__Host-taviolo-session=AAAAAAAAAAAAAAAAAAAAAA; __Host-taviolo-session=AAAAAAAAAAAAAAAAAAAAAA",
        ] {
            let mut req = request("GET", "/api/v1/session", Body::empty());
            req.headers_mut().insert("cookie", cookie.parse().unwrap());
            let response = router.clone().oneshot(req).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert!(response.headers().get("set-cookie").is_some());
            assert_eq!(
                json(response).await,
                serde_json::json!({"authenticated":false})
            );
        }
        assert_eq!(
            json(
                router
                    .oneshot(request("GET", "/api/v1/session", Body::empty()))
                    .await
                    .unwrap()
            )
            .await,
            serde_json::json!({"authenticated":false})
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn fresh_login_rotates_old_cookie_and_password_changes_never_restore_old_sessions() {
    let root = tempfile::tempdir().unwrap();
    let (owner, credentials, router) = setup(root.path());
    block_on(async {
        let principal = credentials
            .authenticate(
                &LoginName::parse("user").unwrap(),
                Password::new(b"synthetic browser passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
            .principal();
        let old = sign_in(&router, None).await;
        let current = sign_in(&router, Some(&old)).await;
        assert_ne!(old, current);
        assert_eq!(observed(&router, &old).await["authenticated"], false);
        assert_eq!(observed(&router, &current).await["authenticated"], true);
        credentials
            .set_password(
                principal,
                &LoginName::parse("user").unwrap(),
                1,
                Password::new(b"synthetic browser passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(observed(&router, &current).await["authenticated"], false);
        let current = sign_in(&router, None).await;
        credentials.revoke_password(principal, 2).await.unwrap();
        assert_eq!(observed(&router, &current).await["authenticated"], false);
        credentials
            .set_password(
                principal,
                &LoginName::parse("user").unwrap(),
                3,
                Password::new(b"synthetic browser passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(observed(&router, &current).await["authenticated"], false);
        let fresh = sign_in(&router, None).await;
        assert_eq!(observed(&router, &fresh).await["authenticated"], true);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn expired_persisted_bearer_is_cleared_through_actual_http_and_native_storage() {
    let root = tempfile::tempdir().unwrap();
    let (owner, _, _) = setup(root.path());
    block_on(owner.shutdown()).unwrap();
    fixture_sql(
        root.path(),
        "INSERT INTO local_authenticated_sessions VALUES('AAAAAAAAAAAAAAAAAAAAAA',1,1,0,1);",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    let router = BrowserAuth::new(
        SessionService::new(credentials, Duration::from_secs(3600)).unwrap(),
        "https://example.test",
        NonZeroU32::new(60).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap()
    .router();
    block_on(async {
        assert_eq!(
            observed(&router, "__Host-taviolo-session=AAAAAAAAAAAAAAAAAAAAAA").await["authenticated"],
            false
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(session_count(root.path()), 0);
}

#[test]
fn escaped_password_bytes_are_not_normalized_and_cookie_expiry_is_absolute() {
    let root = tempfile::tempdir().unwrap();
    let (owner, credentials, router) = setup(root.path());
    block_on(async {
        let principal = credentials
            .authenticate(
                &LoginName::parse("user").unwrap(),
                Password::new(b"synthetic browser passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
            .principal();
        let secret = "synthetic\0\n🧪passphrase";
        credentials
            .set_password(
                principal,
                &LoginName::parse("user").unwrap(),
                1,
                Password::new(secret.as_bytes().to_vec()).unwrap(),
            )
            .await
            .unwrap();
        let response = router
            .clone()
            .oneshot(request(
                "POST",
                "/api/v1/session",
                serde_json::json!({"login_name":"user","password":secret}).to_string(),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cookie = cookie::Cookie::parse(
            response.headers()["set-cookie"]
                .to_str()
                .unwrap()
                .to_owned(),
        )
        .unwrap();
        let expiry = cookie.expires_datetime().unwrap().unix_timestamp();
        assert!(cookie.max_age().unwrap().whole_seconds() <= 3600);
        assert!(cookie.max_age().unwrap().whole_seconds() > 0);
        let header = format!("{}={}", cookie.name(), cookie.value());
        let value = json(response).await;
        assert_eq!(value["expires_at"], expiry);
        assert_eq!(observed(&router, &header).await["expires_at"], expiry);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn native_statement_and_commit_failures_map_to_fixed_http_without_source_or_secret_echo() {
    for deferred in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (owner, _, _) = setup(root.path());
        block_on(owner.shutdown()).unwrap();
        fixture_sql(
            root.path(),
            if deferred {
                "CREATE TABLE fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE fixture_child(id INTEGER REFERENCES fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER fixture_bad_session AFTER INSERT ON local_authenticated_sessions BEGIN INSERT INTO fixture_child VALUES(999); END;"
            } else {
                "CREATE TRIGGER fixture_bad_session BEFORE INSERT ON local_authenticated_sessions BEGIN SELECT RAISE(ABORT,'private-database-sentinel'); END;"
            },
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let credentials =
            CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
        let router = BrowserAuth::new(
            SessionService::new(credentials, Duration::from_secs(3600)).unwrap(),
            "https://example.test",
            NonZeroU32::new(60).unwrap(),
            NonZeroU16::new(2).unwrap(),
        )
        .unwrap()
        .router();
        block_on(async {
            let response = router
                .clone()
                .oneshot(request("POST", "/api/v1/session", LOGIN))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            let value = json(response).await;
            assert_eq!(value["code"], "unavailable");
            assert!(!value.to_string().contains("sentinel"));
            assert_eq!(
                router
                    .clone()
                    .oneshot(request("GET", "/api", Body::empty()))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::OK
            );
            owner.shutdown().await.unwrap();
            assert_eq!(
                router
                    .oneshot(request("GET", "/api", Body::empty()))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::SERVICE_UNAVAILABLE
            );
        });
        assert_eq!(session_count(root.path()), 0);
    }
}
