//! One owned intent through the existing session-aware native admission boundary.
use super::{
    HttpJobAdmissionLimits, Incoming, SelectedCookie, Shared, clear_cookie, failure, id, queue,
    selected_cookie, session_failure,
};
use crate::{
    execution::native::http_job_observation_v1,
    persistence::{
        acquisitions::{AcquisitionError, AcquisitionKey, HttpAcquisitionRequest, SourceUri},
        local_profiles::LibraryId,
        store::RequestError,
    },
};
use axum::{
    Json,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::sync::Arc;
use taviolo_api::v1::job_admission::{HttpJobAdmissionReceipt, HttpJobAdmissionRequest};

fn checked_input(
    input: HttpJobAdmissionRequest,
    limits: HttpJobAdmissionLimits,
) -> Result<(AcquisitionKey, HttpAcquisitionRequest), ()> {
    let (key, source, bytes, attempts) = input.into_parts();
    if bytes > limits.max_bytes || attempts > limits.max_attempts {
        return Err(());
    }
    let key = AcquisitionKey::parse(&key).map_err(|_| ())?;
    let source = SourceUri::from_owned(source.into_secret_string()).map_err(|_| ())?;
    let request = HttpAcquisitionRequest::new(source, bytes, attempts).map_err(|_| ())?;
    Ok((key, request))
}

pub(super) async fn admit(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let request_id = id(&request).to_owned();
    let Some((operator, limits)) = shared.http_queue.zip(shared.http_job_admission) else {
        return failure(StatusCode::NOT_FOUND, "not_found", &request_id);
    };
    let Some(library) = request
        .uri()
        .path()
        .strip_prefix("/api/v1/libraries/")
        .and_then(|path| path.strip_suffix("/http-jobs"))
        .and_then(queue::decimal)
        .filter(|value| *value > 0)
    else {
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
    let Some((key, input)) = request
        .extensions()
        .get::<Incoming>()
        .and_then(|body| serde_json::from_slice::<HttpJobAdmissionRequest>(&body.0).ok())
        .and_then(|input| checked_input(input, limits).ok())
    else {
        return failure(StatusCode::BAD_REQUEST, "invalid_request", &request_id);
    };
    drop(request);
    match shared
        .sessions
        .admit_http_job(
            &current,
            LibraryId(u128::from(library)),
            operator,
            &key,
            input,
            limits.max_pending,
        )
        .await
    {
        Ok(admission) => {
            let observed = http_job_observation_v1(admission.record);
            let status = if admission.replayed {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (
                status,
                Json(HttpJobAdmissionReceipt {
                    api_major: observed.api_major,
                    entry: observed.entry,
                    replayed: admission.replayed,
                }),
            )
                .into_response()
        }
        Err(RequestError::Operation(AcquisitionError::Denied)) => {
            failure(StatusCode::FORBIDDEN, "access_denied", &request_id)
        }
        Err(RequestError::Operation(AcquisitionError::Conflict)) => {
            failure(StatusCode::CONFLICT, "request_conflict", &request_id)
        }
        Err(RequestError::Operation(AcquisitionError::Capacity)) => {
            failure(StatusCode::TOO_MANY_REQUESTS, "capacity", &request_id)
        }
        Err(RequestError::Operation(AcquisitionError::OutcomeUnknown)) => failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "outcome_unknown",
            &request_id,
        ),
        Err(RequestError::Busy) => failure(StatusCode::TOO_MANY_REQUESTS, "busy", &request_id),
        Err(_) => failure(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &request_id),
    }
}
