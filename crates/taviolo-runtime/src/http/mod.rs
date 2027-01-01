//! Browser session HTTP mapping for an explicitly secured host composition.
//! BrowserAuth binds nothing; BrowserServer supplies explicit native TLS hosting.
mod admission;
mod job;
mod policy;
mod queue;
mod server;
mod tls;
use crate::credentials::{
    CredentialError, LoginName, Password,
    sessions::{SessionError, SessionService, SessionToken},
};
use axum::{
    Json, Router,
    body::{Body, Bytes, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use cookie::{Cookie, SameSite};
use governor::{
    Quota, RateLimiter,
    clock::Clock,
    middleware::NoOpMiddleware,
    state::{InMemoryState, direct::NotKeyed},
};
use policy::{Policy, Rejection};
pub use server::{BrowserServer, ServerError};
use std::{
    error::Error,
    fmt,
    num::{NonZeroU16, NonZeroU32},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use taviolo_api::v1::{
    Capabilities, Problem,
    session::{SessionLogin, SessionStatus},
};
use time::OffsetDateTime;
pub use tls::{TlsError, TlsIdentity};
use tokio::sync::Semaphore;

const COOKIE_NAME: &str = "__Host-taviolo-session";
const BODY_TIMEOUT: Duration = Duration::from_secs(5);
/// Value-free configuration errors; no origin, host or raw URL source is retained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserAuthError {
    InvalidOrigin,
    InvalidLimits,
}
impl fmt::Display for BrowserAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidOrigin => "invalid canonical HTTPS origin",
            Self::InvalidLimits => "invalid HTTP admission limits",
        })
    }
}
impl Error for BrowserAuthError {}
/// Trusted installation limits for explicit HTTP intent admission.
/// Request fields cannot select pending capacity or raise these ceilings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpJobAdmissionLimits {
    max_pending: NonZeroU32,
    max_bytes: u64,
    max_attempts: u32,
}
impl HttpJobAdmissionLimits {
    /// Checks the existing positive native byte and finite attempt ranges.
    ///
    /// # Errors
    /// Invalid host ceilings return the existing fixed configuration category.
    pub fn new(
        max_pending: NonZeroU32,
        max_bytes: u64,
        max_attempts: u32,
    ) -> Result<Self, BrowserAuthError> {
        if max_bytes == 0 || max_bytes > i64::MAX as u64 || !(1..=65535).contains(&max_attempts) {
            return Err(BrowserAuthError::InvalidLimits);
        }
        Ok(Self {
            max_pending,
            max_bytes,
            max_attempts,
        })
    }
}
trait Admission: Send + Sync {
    fn check(&self) -> bool;
}
impl<C> Admission for RateLimiter<NotKeyed, InMemoryState, C, NoOpMiddleware<C::Instant>>
where
    C: Clock + Send + Sync,
    C::Instant: Send + Sync,
{
    fn check(&self) -> bool {
        RateLimiter::check(self).is_ok()
    }
}
struct Shared {
    sessions: SessionService,
    http_queue: Option<bool>,
    http_job_control: bool,
    http_job_admission: Option<HttpJobAdmissionLimits>,
    policy: Policy,
    admission: Arc<dyn Admission>,
    slots: Arc<Semaphore>,
    sequence: AtomicU64,
}
/// Native-backed browser routes. Construct once and share clones per installation.
/// The host must supply authenticated HTTPS or a separately verified trusted adapter.
#[derive(Clone)]
pub struct BrowserAuth {
    shared: Arc<Shared>,
}
impl fmt::Debug for BrowserAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BrowserAuth([REDACTED])")
    }
}
impl BrowserAuth {
    /// Requires a canonical HTTPS origin,1..=6000requests/min and1..=64inflight.
    /// No listener, proxy trust, default credential or idle renewal is created.
    ///
    /// # Errors
    /// Invalid origin/resource bounds return fixed diagnostics before state access.
    pub fn new(
        sessions: SessionService,
        origin: &str,
        requests_per_minute: NonZeroU32,
        max_in_flight: NonZeroU16,
    ) -> Result<Self, BrowserAuthError> {
        Self::construct(
            sessions,
            origin,
            requests_per_minute,
            max_in_flight,
            None,
            false,
            None,
        )
    }
    /// Enables the bounded read-only queue resource with an explicit trusted
    /// operator decision. Share clones/router views of one installation instance.
    ///
    /// # Errors
    /// Preserves the existing origin and shared admission bounds.
    pub fn new_with_http_queue(
        sessions: SessionService,
        origin: &str,
        requests_per_minute: NonZeroU32,
        max_in_flight: NonZeroU16,
        operator_permits: bool,
    ) -> Result<Self, BrowserAuthError> {
        Self::construct(
            sessions,
            origin,
            requests_per_minute,
            max_in_flight,
            Some(operator_permits),
            false,
            None,
        )
    }
    /// Explicitly enables queue/job observation and durable job cancellation.
    /// Session validity and current library authority are checked in the same
    /// owned transaction as cancellation. No worker or new grant is created.
    ///
    /// # Errors
    /// Preserves the existing origin and shared admission bounds.
    pub fn new_with_http_queue_control(
        sessions: SessionService,
        origin: &str,
        requests_per_minute: NonZeroU32,
        max_in_flight: NonZeroU16,
        operator_permits: bool,
    ) -> Result<Self, BrowserAuthError> {
        Self::construct(
            sessions,
            origin,
            requests_per_minute,
            max_in_flight,
            Some(operator_permits),
            true,
            None,
        )
    }
    /// Explicitly enables bounded durable admission, observation and cancellation.
    /// The existing session-aware SDK checks current authority in the admission
    /// transaction. No source transfer, worker or implicit grant is started.
    ///
    /// # Errors
    /// Preserves the existing origin and shared transport admission bounds.
    pub fn new_with_http_job_admission(
        sessions: SessionService,
        origin: &str,
        requests_per_minute: NonZeroU32,
        max_in_flight: NonZeroU16,
        operator_permits: bool,
        limits: HttpJobAdmissionLimits,
    ) -> Result<Self, BrowserAuthError> {
        Self::construct(
            sessions,
            origin,
            requests_per_minute,
            max_in_flight,
            Some(operator_permits),
            true,
            Some(limits),
        )
    }
    fn construct(
        sessions: SessionService,
        origin: &str,
        requests_per_minute: NonZeroU32,
        max_in_flight: NonZeroU16,
        http_queue: Option<bool>,
        http_job_control: bool,
        http_job_admission: Option<HttpJobAdmissionLimits>,
    ) -> Result<Self, BrowserAuthError> {
        let policy = Policy::new(origin)?;
        if requests_per_minute.get() > 6000 || max_in_flight.get() > 64 {
            return Err(BrowserAuthError::InvalidLimits);
        }
        let admission = Arc::new(RateLimiter::direct(Quota::per_minute(requests_per_minute)));
        Ok(Self {
            shared: Arc::new(Shared {
                sessions,
                http_queue,
                http_job_control,
                http_job_admission,
                policy,
                admission,
                slots: Arc::new(Semaphore::new(usize::from(max_in_flight.get()))),
                sequence: AtomicU64::new(1),
            }),
        })
    }
    /// Builds discovery and session routes sharing this instance's admission state.
    /// Requires a Tokio host with its timer enabled; does not bind any address.
    pub fn router(&self) -> Router {
        let mut router = Router::new()
            .route("/api", get(discovery))
            .route("/api/v1/session", get(status).post(login).delete(logout));
        if self.shared.http_queue.is_some() {
            router = router
                .route(queue::PATH, get(queue::read))
                .route(job::PATH, get(job::read));
        }
        if self.shared.http_job_control {
            router = router.route(job::CANCEL_PATH, post(job::cancel));
        }
        if self.shared.http_job_admission.is_some() {
            router = router.route(queue::PATH, post(admission::admit));
        }
        router
            .fallback(not_found)
            .method_not_allowed_fallback(method_not_allowed)
            .layer(middleware::from_fn_with_state(
                Arc::clone(&self.shared),
                boundary,
            ))
            .with_state(Arc::clone(&self.shared))
    }
}
#[derive(Clone)]
struct RequestId(String);
#[derive(Clone)]
struct Incoming(Bytes);
fn id(request: &Request) -> &str {
    request
        .extensions()
        .get::<RequestId>()
        .map_or("unavailable", |id| id.0.as_str())
}
fn failure(status: StatusCode, code: &str, id: &str) -> Response {
    let mut response = (
        status,
        Json(Problem {
            problem_type: "about:blank".into(),
            title: status.canonical_reason().unwrap_or("Request failed").into(),
            status: status.as_u16(),
            code: code.into(),
            request_id: id.into(),
        }),
    )
        .into_response();
    response.headers_mut().insert(
        "content-type",
        HeaderValue::from_static("application/problem+json"),
    );
    if status == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers_mut()
            .insert("retry-after", HeaderValue::from_static("60"));
    }
    response
}
async fn boundary(State(shared): State<Arc<Shared>>, mut request: Request, next: Next) -> Response {
    for (name, value) in request.headers_mut().iter_mut() {
        if name == "cookie" || name == "authorization" {
            value.set_sensitive(true);
        }
    }
    let sequence = shared
        .sequence
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            value.checked_add(1)
        });
    let request_id =
        sequence.map_or_else(|_| "unavailable".to_owned(), |value| format!("r{value}"));
    request
        .extensions_mut()
        .insert(RequestId(request_id.clone()));
    let mut response = if sequence.is_err() {
        failure(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &request_id)
    } else {
        run_boundary(&shared, request, next).await
    };
    response
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(value) = HeaderValue::from_str(&request_id) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}
async fn run_boundary(shared: &Shared, request: Request, next: Next) -> Response {
    let request_id = id(&request).to_owned();
    if let Err((status, code)) = shared.policy.check(
        request.method(),
        request.uri(),
        request.headers(),
        shared.http_queue.is_some() && queue::page_read(request.method(), request.uri()).is_some(),
    ) {
        return failure(status, code, &request_id);
    }
    if !shared.admission.check() {
        return failure(StatusCode::TOO_MANY_REQUESTS, "rate_limited", &request_id);
    }
    let Ok(_slot) = Arc::clone(&shared.slots).try_acquire_owned() else {
        return failure(StatusCode::TOO_MANY_REQUESTS, "busy", &request_id);
    };
    let (mut parts, body) = request.into_parts();
    let limit = if parts.method == Method::POST {
        8192
    } else {
        0
    };
    let bytes = match tokio::time::timeout(BODY_TIMEOUT, to_bytes(body, limit)).await {
        Ok(Ok(bytes)) => bytes,
        Err(_) => return failure(StatusCode::REQUEST_TIMEOUT, "request_timeout", &request_id),
        Ok(Err(error)) => {
            let oversized = limit > 0
                && error
                    .source()
                    .is_some_and(|source| source.is::<http_body_util::LengthLimitError>());
            return failure(
                if oversized {
                    StatusCode::PAYLOAD_TOO_LARGE
                } else {
                    StatusCode::BAD_REQUEST
                },
                if oversized {
                    "request_too_large"
                } else {
                    "invalid_request"
                },
                &request_id,
            );
        }
    };
    if policy::content_length(&parts.headers)
        .ok()
        .flatten()
        .is_some_and(|length| length != bytes.len() as u64)
    {
        return failure(StatusCode::BAD_REQUEST, "invalid_request", &request_id);
    }
    parts.extensions.insert(Incoming(bytes));
    next.run(Request::from_parts(parts, Body::empty())).await
}
fn session_failure(error: SessionError, id: &str) -> Response {
    let (status, code) = match error {
        SessionError::Inactive => (StatusCode::UNAUTHORIZED, "authentication_failed"),
        SessionError::Busy
        | SessionError::Capacity
        | SessionError::Credential(CredentialError::Busy) => {
            (StatusCode::TOO_MANY_REQUESTS, "busy")
        }
        SessionError::InvalidToken
        | SessionError::InvalidLifetime
        | SessionError::Credential(
            CredentialError::InvalidLoginName
            | CredentialError::InvalidPassword
            | CredentialError::InvalidRequest
            | CredentialError::Input,
        ) => (StatusCode::BAD_REQUEST, "invalid_request"),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
    };
    failure(status, code, id)
}
async fn discovery(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    match shared.sessions.password_setup_needed().await {
        Ok(needed) => Json(Capabilities {
            api_major: 1,
            capabilities: {
                let mut capabilities = vec!["browser-session-v1".into()];
                if shared.http_queue.is_some() {
                    capabilities.push("http-queue-read-v1".into());
                    capabilities.push("http-job-read-v1".into());
                }
                if shared.http_job_control {
                    capabilities.push("http-job-cancel-v1".into());
                }
                if shared.http_job_admission.is_some() {
                    capabilities.push("http-job-admit-v1".into());
                }
                capabilities
            },
            local_password_setup_needed: Some(needed),
        })
        .into_response(),
        Err(error) => session_failure(error, id(&request)),
    }
}
enum SelectedCookie {
    Absent,
    Invalid,
    Present(SessionToken),
}
fn selected_cookie(headers: &HeaderMap) -> SelectedCookie {
    let mut token = None;
    for value in headers.get_all("cookie") {
        let Ok(value) = value.to_str() else {
            return SelectedCookie::Invalid;
        };
        for cookie in Cookie::split_parse(value) {
            let Ok(cookie) = cookie else {
                return SelectedCookie::Invalid;
            };
            if cookie.name() != COOKIE_NAME {
                continue;
            }
            if token.is_some() {
                return SelectedCookie::Invalid;
            }
            match SessionToken::from_owned(cookie.value().to_owned()) {
                Ok(value) => token = Some(value),
                Err(_) => return SelectedCookie::Invalid,
            }
        }
    }
    token.map_or(SelectedCookie::Absent, SelectedCookie::Present)
}
fn cookie_header(value: String, expires: i64, max_age: i64) -> Result<HeaderValue, Rejection> {
    let date = OffsetDateTime::from_unix_timestamp(expires)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"))?;
    let cookie = Cookie::build((COOKIE_NAME, value))
        .secure(true)
        .http_only(true)
        .same_site(SameSite::Strict)
        .path("/")
        .expires(date)
        .max_age(time::Duration::seconds(max_age))
        .build();
    let mut value = HeaderValue::from_str(&cookie.to_string())
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"))?;
    value.set_sensitive(true);
    Ok(value)
}
fn clear_cookie(mut response: Response) -> Response {
    if let Ok(cookie) = cookie_header(String::new(), 0, 0) {
        response.headers_mut().insert("set-cookie", cookie);
    }
    response
}
fn anonymous(clear: bool) -> Response {
    let response = Json(SessionStatus {
        authenticated: false,
        expires_at: None,
    })
    .into_response();
    if clear {
        clear_cookie(response)
    } else {
        response
    }
}
async fn status(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let token = match selected_cookie(request.headers()) {
        SelectedCookie::Absent => return anonymous(false),
        SelectedCookie::Invalid => return anonymous(true),
        SelectedCookie::Present(token) => token,
    };
    match shared.sessions.resume(&token).await {
        Ok(Some(current)) => Json(SessionStatus {
            authenticated: true,
            expires_at: Some(current.expires_at_unix_seconds()),
        })
        .into_response(),
        Ok(None) => anonymous(true),
        Err(error) => session_failure(error, id(&request)),
    }
}
async fn login(State(shared): State<Arc<Shared>>, mut request: Request) -> Response {
    let request_id = id(&request).to_owned();
    let old = selected_cookie(request.headers());
    if matches!(old, SelectedCookie::Invalid) {
        return clear_cookie(failure(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            &request_id,
        ));
    }
    let Some(Incoming(bytes)) = request.extensions_mut().remove::<Incoming>() else {
        return failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            &request_id,
        );
    };
    let input: SessionLogin = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return failure(StatusCode::BAD_REQUEST, "invalid_request", &request_id),
    };
    drop(bytes);
    let (name, password) = input.into_parts();
    let name = match LoginName::parse(&name) {
        Ok(value) => value,
        Err(_) => return failure(StatusCode::BAD_REQUEST, "invalid_request", &request_id),
    };
    let password = match Password::new(password.into_secret_bytes()) {
        Ok(value) => value,
        Err(_) => return failure(StatusCode::BAD_REQUEST, "invalid_request", &request_id),
    };
    let token = match shared.sessions.login(&name, password).await {
        Ok(Some(token)) => token,
        Ok(None) => {
            return failure(
                StatusCode::UNAUTHORIZED,
                "authentication_failed",
                &request_id,
            );
        }
        Err(error) => return session_failure(error, &request_id),
    };
    let current = match shared.sessions.resume(&token).await {
        Ok(Some(value)) => value,
        Ok(None) => {
            return failure(
                StatusCode::UNAUTHORIZED,
                "authentication_failed",
                &request_id,
            );
        }
        Err(error) => return session_failure(error, &request_id),
    };
    if let SelectedCookie::Present(old) = old
        && let Err(error) = shared.sessions.logout(&old).await
    {
        return session_failure(error, &request_id);
    }
    let expires = current.expires_at_unix_seconds();
    let age = expires - OffsetDateTime::now_utc().unix_timestamp();
    if age <= 0 {
        return failure(
            StatusCode::UNAUTHORIZED,
            "authentication_failed",
            &request_id,
        );
    }
    let cookie = match cookie_header(token.expose_secret().to_owned(), expires, age) {
        Ok(value) => value,
        Err((status, code)) => return failure(status, code, &request_id),
    };
    let mut response = Json(SessionStatus {
        authenticated: true,
        expires_at: Some(expires),
    })
    .into_response();
    response.headers_mut().insert("set-cookie", cookie);
    response
}
async fn logout(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    if let SelectedCookie::Present(token) = selected_cookie(request.headers())
        && let Err(error) = shared.sessions.logout(&token).await
    {
        return session_failure(error, id(&request));
    }
    clear_cookie(StatusCode::NO_CONTENT.into_response())
}
async fn not_found(request: Request) -> Response {
    failure(StatusCode::NOT_FOUND, "not_found", id(&request))
}
async fn method_not_allowed(request: Request) -> Response {
    failure(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        id(&request),
    )
}

#[cfg(test)]
mod tests;
