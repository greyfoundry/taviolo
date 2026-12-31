//! Opt-in read-only HTTP view of the existing native scoped queue.
use super::{SelectedCookie, Shared, clear_cookie, failure, id, selected_cookie, session_failure};
use crate::{
    execution::native::http_queue_page_v1,
    persistence::{
        acquisitions::{AcquisitionError, AcquisitionId},
        local_profiles::LibraryId,
        store::RequestError,
    },
};
use axum::{
    Json,
    extract::{Request, State},
    http::{Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use std::{num::NonZeroU8, sync::Arc};
use taviolo_core::security::Action;
pub(super) const PATH: &str = "/api/v1/libraries/{library}/http-jobs";
#[derive(Clone, Copy)]
pub(super) struct PageRead {
    library: LibraryId,
    after: Option<AcquisitionId>,
    limit: NonZeroU8,
}
pub(super) fn decimal(value: &str) -> Option<u64> {
    if value.is_empty()
        || !value.bytes().all(|x| x.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return None;
    }
    value.parse::<u64>().ok().filter(|n| *n <= i64::MAX as u64)
}
/// Pure target/representation recognition; positions confer no authority.
/// Queries are admitted only for this exact opt-in GET target after all bounds.
pub(super) fn page_read(method: &Method, uri: &Uri) -> Option<PageRead> {
    if method != Method::GET || uri.path().len() > 2048 {
        return None;
    }
    let library = uri
        .path()
        .strip_prefix("/api/v1/libraries/")?
        .strip_suffix("/http-jobs")?;
    let library = decimal(library).filter(|n| *n > 0)?;
    let query = uri.query()?;
    if query.len() > 64 || !query.is_ascii() {
        return None;
    }
    let (mut after, mut limit) = (None, None);
    for part in query.split('&') {
        let (name, value) = part.split_once('=')?;
        let value = decimal(value)?;
        match name {
            "after" if after.is_none() => after = Some(value),
            "limit" if limit.is_none() => limit = Some(value),
            _ => return None,
        }
    }
    let after = after?;
    let after = if after == 0 {
        None
    } else {
        Some(AcquisitionId::from_u64(after).ok()?)
    };
    let limit = NonZeroU8::new(u8::try_from(limit?).ok()?)?;
    Some(PageRead {
        library: LibraryId(library as u128),
        after,
        limit,
    })
}
pub(super) async fn read(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let request_id = id(&request).to_owned();
    let Some(operator) = shared.http_queue else {
        return failure(StatusCode::NOT_FOUND, "not_found", &request_id);
    };
    let Some(page) = page_read(request.method(), request.uri()) else {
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
        .check_permission(&current, page.library, Action::CreateJob, operator)
        .await
    {
        Ok(true) => {}
        Ok(false) => return failure(StatusCode::FORBIDDEN, "access_denied", &request_id),
        Err(error) => return session_failure(error, &request_id),
    }
    // The session service supplies the same native owner; principal is never a request field.
    // This is an admitted read observation, not permission for a later external effect.
    match shared
        .sessions
        .store_client()
        .list_http_acquisitions(
            current.principal(),
            page.library,
            operator,
            page.after,
            page.limit,
        )
        .await
    {
        Ok(page) => Json(http_queue_page_v1(page)).into_response(),
        Err(RequestError::Operation(AcquisitionError::Denied)) => {
            failure(StatusCode::FORBIDDEN, "access_denied", &request_id)
        }
        Err(_) => failure(StatusCode::SERVICE_UNAVAILABLE, "unavailable", &request_id),
    }
}
