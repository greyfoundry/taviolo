//! Read-only single-job observation through the existing scoped native reader.
use super::{
    Incoming, SelectedCookie, Shared, clear_cookie, failure, id, selected_cookie, session_failure,
};
use crate::{
    execution::native::http_job_observation_v1,
    persistence::{
        acquisitions::{AcquisitionError, AcquisitionId},
        local_profiles::LibraryId,
        store::RequestError,
    },
};
use axum::{
    Json,
    extract::{Request, State},
    http::{StatusCode, Uri},
    response::{IntoResponse, Response},
};
use std::sync::Arc;
use taviolo_core::security::Action;

pub(super) const PATH: &str = "/api/v1/libraries/{library}/http-jobs/{job}";
pub(super) const CANCEL_PATH: &str = "/api/v1/libraries/{library}/http-jobs/{job}/cancel";

fn target(uri: &Uri) -> Option<(LibraryId, AcquisitionId)> {
    if uri.query().is_some() || uri.path().len() > 2048 {
        return None;
    }
    target_path(uri.path())
}
fn target_path(path: &str) -> Option<(LibraryId, AcquisitionId)> {
    let (library, job) = path
        .strip_prefix("/api/v1/libraries/")?
        .split_once("/http-jobs/")?;
    let library = super::queue::decimal(library).filter(|n| *n > 0)?;
    let job = AcquisitionId::from_u64(super::queue::decimal(job)?).ok()?;
    Some((LibraryId(u128::from(library)), job))
}

pub(super) async fn cancel(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let request_id = id(&request).to_owned();
    let Some(operator) = shared.http_queue.filter(|_| shared.http_job_control) else {
        return failure(StatusCode::NOT_FOUND, "not_found", &request_id);
    };
    let Some((library, job)) = request
        .uri()
        .path()
        .strip_suffix("/cancel")
        .and_then(target_path)
    else {
        return failure(StatusCode::BAD_REQUEST, "invalid_request", &request_id);
    };
    if request
        .extensions()
        .get::<Incoming>()
        .is_none_or(|body| !body.0.is_empty())
    {
        return failure(StatusCode::BAD_REQUEST, "invalid_request", &request_id);
    }
    let unauthorized = || {
        failure(
            StatusCode::UNAUTHORIZED,
            "authentication_required",
            &request_id,
        )
    };
    let token = match selected_cookie(request.headers()) {
        SelectedCookie::Absent => return unauthorized(),
        SelectedCookie::Invalid => return clear_cookie(unauthorized()),
        SelectedCookie::Present(token) => token,
    };
    let current = match shared.sessions.resume(&token).await {
        Ok(Some(current)) => current,
        Ok(None) => return clear_cookie(unauthorized()),
        Err(error) => return session_failure(error, &request_id),
    };
    match shared
        .sessions
        .cancel_http_job(&current, library, operator, job)
        .await
    {
        Ok(Some(record)) => Json(http_job_observation_v1(record)).into_response(),
        Ok(None) => failure(StatusCode::NOT_FOUND, "not_found", &request_id),
        Err(RequestError::Operation(AcquisitionError::Denied)) => {
            failure(StatusCode::FORBIDDEN, "access_denied", &request_id)
        }
        Err(RequestError::Busy) => failure(StatusCode::TOO_MANY_REQUESTS, "busy", &request_id),
        Err(_) => failure(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &request_id),
    }
}

pub(super) async fn read(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let request_id = id(&request).to_owned();
    let Some(operator) = shared.http_queue else {
        return failure(StatusCode::NOT_FOUND, "not_found", &request_id);
    };
    let Some((library, job)) = target(request.uri()) else {
        return failure(StatusCode::BAD_REQUEST, "invalid_request", &request_id);
    };
    let unauthorized = || {
        failure(
            StatusCode::UNAUTHORIZED,
            "authentication_required",
            &request_id,
        )
    };
    let token = match selected_cookie(request.headers()) {
        SelectedCookie::Absent => return unauthorized(),
        SelectedCookie::Invalid => return clear_cookie(unauthorized()),
        SelectedCookie::Present(token) => token,
    };
    let current = match shared.sessions.resume(&token).await {
        Ok(Some(current)) => current,
        Ok(None) => return clear_cookie(unauthorized()),
        Err(error) => return session_failure(error, &request_id),
    };
    match shared
        .sessions
        .check_permission(&current, library, Action::CreateJob, operator)
        .await
    {
        Ok(true) => {}
        Ok(false) => return failure(StatusCode::FORBIDDEN, "access_denied", &request_id),
        Err(error) => return session_failure(error, &request_id),
    }
    // Identity comes from the normal restored session, never a route parameter.
    // The native owner applies its existing current-scope inspection policy.
    match shared
        .sessions
        .store_client()
        .inspect_acquisition(current.principal(), library, operator, job)
        .await
    {
        Ok(Some(record)) => Json(http_job_observation_v1(record)).into_response(),
        Ok(None) => failure(StatusCode::NOT_FOUND, "not_found", &request_id),
        Err(RequestError::Operation(AcquisitionError::Denied)) => {
            failure(StatusCode::FORBIDDEN, "access_denied", &request_id)
        }
        Err(_) => failure(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &request_id),
    }
}
