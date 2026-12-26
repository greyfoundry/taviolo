use super::*;
use crate::persistence::{prepare_database, store::StoreOwner};
use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
};
use tower::ServiceExt;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(future)
}
fn fixture(root: &std::path::Path, quota: u32) -> (StoreOwner, BrowserAuth) {
    prepare_database(root).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(8).unwrap()).unwrap();
    let credentials =
        crate::credentials::CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap())
            .unwrap();
    let sessions = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
    let browser = BrowserAuth::new(
        sessions,
        "https://example.test",
        NonZeroU32::new(quota).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    (owner, browser)
}
fn request(method: &str, body: Body) -> Request {
    let mut request = Request::builder()
        .method(method)
        .uri("/api/v1/session")
        .header("host", "example.test");
    if method == "POST" {
        request = request
            .header("origin", "https://example.test")
            .header("x-taviolo-request", "1")
            .header("content-type", "application/json");
    }
    request.body(body).unwrap()
}
struct PendingBody;
impl http_body::Body for PendingBody {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        Poll::Pending
    }
}

#[test]
fn configured_origin_is_canonical_and_has_fixed_redacted_failures() {
    for origin in [
        "http://example.test",
        "https://example.test/",
        "https://EXAMPLE.test",
        "https://example.test:443",
        "https://user:pass@example.test",
        "https://example.test/path",
        "https://example.test?secret=synthetic",
        "https://example.test#fragment",
        "null",
        "",
    ] {
        let error = Policy::new(origin).err().unwrap();
        assert_eq!(error, BrowserAuthError::InvalidOrigin);
        assert!(!format!("{error} {error:?}").contains("synthetic"));
    }
    for origin in [
        "https://example.test",
        "https://example.test:8443",
        "https://127.0.0.1",
        "https://[::1]",
    ] {
        assert!(Policy::new(origin).is_ok());
    }
}

#[test]
fn actual_router_global_rate_limit_recovers_on_maintained_fake_clock_and_is_clone_shared() {
    let root = tempfile::tempdir().unwrap();
    let (owner, mut browser) = fixture(root.path(), 2);
    let clock = governor::clock::FakeRelativeClock::default();
    Arc::get_mut(&mut browser.shared).unwrap().admission =
        Arc::new(RateLimiter::direct_with_clock(
            Quota::per_minute(NonZeroU32::new(2).unwrap()),
            clock.clone(),
        ));
    block_on(async {
        let one = browser.router();
        let two = browser.clone().router();
        assert_eq!(
            one.clone()
                .oneshot(request("GET", Body::empty()))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            two.clone()
                .oneshot(request("GET", Body::empty()))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let response = one
            .clone()
            .oneshot(request("GET", Body::empty()))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()["retry-after"], "60");
        clock.advance(Duration::from_secs(30));
        assert_eq!(
            two.oneshot(request("GET", Body::empty()))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn pending_body_deadline_and_cancelled_request_release_only_the_http_slot() {
    let root = tempfile::tempdir().unwrap();
    let (owner, browser) = fixture(root.path(), 6000);
    block_on(async {
        tokio::time::pause();
        let router = browser.router();
        let mut pending = Box::pin(
            router
                .clone()
                .oneshot(request("POST", Body::new(PendingBody))),
        );
        assert!(
            pending
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(
            router
                .clone()
                .oneshot(request("GET", Body::empty()))
                .await
                .unwrap()
                .status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        drop(pending);
        assert_eq!(
            router
                .clone()
                .oneshot(request("GET", Body::empty()))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let before = tokio::time::Instant::now();
        let response = router
            .clone()
            .oneshot(request("POST", Body::new(PendingBody)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
        assert!(tokio::time::Instant::now() - before >= BODY_TIMEOUT);
        assert_eq!(
            router
                .oneshot(request("GET", Body::empty()))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn configuration_limits_fail_before_any_request_and_debug_hides_origin() {
    let root = tempfile::tempdir().unwrap();
    let (owner, browser) = fixture(root.path(), 6000);
    assert!(!format!("{browser:?}").contains("example.test"));
    for (quota, inflight) in [(6001, 1), (1, 65)] {
        assert_eq!(
            BrowserAuth::new(
                browser.shared.sessions.clone(),
                "https://example.test",
                NonZeroU32::new(quota).unwrap(),
                NonZeroU16::new(inflight).unwrap()
            )
            .unwrap_err(),
            BrowserAuthError::InvalidLimits
        );
    }
    block_on(owner.shutdown()).unwrap();
}

struct FailedBody;
impl http_body::Body for FailedBody {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        Poll::Ready(Some(Err(std::io::Error::other(
            "synthetic-body-private-sentinel",
        ))))
    }
}
#[test]
fn transport_body_failure_does_not_echo_raw_source_and_header_count_is_bounded() {
    let root = tempfile::tempdir().unwrap();
    let (owner, browser) = fixture(root.path(), 6000);
    block_on(async {
        let router = browser.router();
        let response = router
            .clone()
            .oneshot(request("POST", Body::new(FailedBody)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("sentinel"));
        let mut req = request("GET", Body::empty());
        for index in 0..33 {
            req.headers_mut().insert(
                axum::http::HeaderName::from_bytes(format!("x-test-{index}").as_bytes()).unwrap(),
                HeaderValue::from_static("bounded"),
            );
        }
        assert_eq!(
            router.oneshot(req).await.unwrap().status(),
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE
        );
        owner.shutdown().await.unwrap();
    });
}
