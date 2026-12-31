use super::BrowserAuthError;
use axum::http::{HeaderMap, Method, StatusCode, Uri, uri::Authority};
use url::Url;

pub(super) type Rejection = (StatusCode, &'static str);
pub(super) struct Policy {
    pub origin: String,
}
pub(super) fn one<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Rejection> {
    let mut values = headers.get_all(name).iter();
    let value = values.next();
    if values.next().is_some() {
        return Err((StatusCode::BAD_REQUEST, "invalid_request"));
    }
    value
        .map(|value| {
            value
                .to_str()
                .map_err(|_| (StatusCode::BAD_REQUEST, "invalid_request"))
        })
        .transpose()
}
impl Policy {
    pub fn new(origin: &str) -> Result<Self, BrowserAuthError> {
        if origin.len() > 512 || !origin.is_ascii() {
            return Err(BrowserAuthError::InvalidOrigin);
        }
        let url = Url::parse(origin).map_err(|_| BrowserAuthError::InvalidOrigin)?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || url.origin().ascii_serialization() != origin
        {
            return Err(BrowserAuthError::InvalidOrigin);
        }
        Ok(Self {
            origin: origin.into(),
        })
    }
    fn authority_matches(&self, value: &str) -> bool {
        if value.parse::<Authority>().is_err() {
            return false;
        }
        let Some(expected) = self.origin.strip_prefix("https://") else {
            return false;
        };
        if value.eq_ignore_ascii_case(expected) {
            return true;
        }
        // The sole accepted alias is the explicit standard HTTPS port.
        Url::parse(&self.origin).is_ok_and(|url| url.port().is_none())
            && value.eq_ignore_ascii_case(&format!("{expected}:443"))
    }
    pub fn check(
        &self,
        method: &Method,
        uri: &Uri,
        headers: &HeaderMap,
        validated_queue_query: bool,
    ) -> Result<(), Rejection> {
        if uri.path().len() > 2048
            || uri
                .authority()
                .is_some_and(|value| value.as_str().len() > 512)
        {
            return Err((StatusCode::URI_TOO_LONG, "uri_too_long"));
        }
        let total = headers.iter().try_fold(0usize, |sum, (name, value)| {
            sum.checked_add(name.as_str().len())?
                .checked_add(value.len())
        });
        if headers.iter().count() > 32 || total.is_none_or(|size| size > 8192) {
            return Err((
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "headers_too_large",
            ));
        }
        if uri.query().is_some() && !validated_queue_query {
            return Err((StatusCode::BAD_REQUEST, "invalid_request"));
        }
        let host = one(headers, "host")?;
        let authority = uri.authority().map(Authority::as_str);
        if host.is_none() && authority.is_none()
            || host.is_some_and(|value| !self.authority_matches(value))
            || authority.is_some_and(|value| !self.authority_matches(value))
            || uri.scheme_str().is_some_and(|value| value != "https")
        {
            return Err((StatusCode::FORBIDDEN, "authority_denied"));
        }
        if [
            "forwarded",
            "x-forwarded-for",
            "x-forwarded-host",
            "x-forwarded-proto",
            "x-forwarded-port",
            "x-real-ip",
        ]
        .iter()
        .any(|name| headers.contains_key(*name))
        {
            return Err((StatusCode::FORBIDDEN, "forwarded_headers_denied"));
        }
        if headers.contains_key("authorization") {
            return Err((StatusCode::FORBIDDEN, "unsupported_authentication"));
        }
        let origin = one(headers, "origin")?;
        if origin.is_some_and(|value| value != self.origin) {
            return Err((StatusCode::FORBIDDEN, "origin_denied"));
        }
        if one(headers, "sec-fetch-site")?
            .is_some_and(|value| !matches!(value, "same-origin" | "none"))
        {
            return Err((StatusCode::FORBIDDEN, "origin_denied"));
        }
        if (method == Method::POST || method == Method::DELETE)
            && (origin != Some(self.origin.as_str())
                || one(headers, "x-taviolo-request")? != Some("1"))
        {
            return Err((StatusCode::FORBIDDEN, "origin_denied"));
        }
        if !matches!(*method, Method::GET | Method::POST | Method::DELETE) {
            return Err((StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"));
        }
        if method == Method::POST {
            let content_type = one(headers, "content-type")?
                .ok_or((StatusCode::UNSUPPORTED_MEDIA_TYPE, "json_required"))?;
            if ![
                "application/json",
                "application/json; charset=utf-8",
                "application/json;charset=utf-8",
            ]
            .iter()
            .any(|value| value.eq_ignore_ascii_case(content_type))
            {
                return Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, "json_required"));
            }
        }
        let length = content_length(headers)?;
        if let Some(encoding) = one(headers, "transfer-encoding")?
            && (length.is_some()
                || method != Method::POST
                || !encoding.eq_ignore_ascii_case("chunked"))
        {
            return Err((StatusCode::BAD_REQUEST, "invalid_request"));
        }
        if length.is_some_and(|value| value > 8192) {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "request_too_large"));
        }
        if method != Method::POST && length.is_some_and(|value| value != 0) {
            return Err((StatusCode::BAD_REQUEST, "invalid_request"));
        }
        Ok(())
    }
}
pub(super) fn content_length(headers: &HeaderMap) -> Result<Option<u64>, Rejection> {
    one(headers, "content-length")?
        .map(|value| {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err((StatusCode::BAD_REQUEST, "invalid_request"));
            }
            value
                .parse()
                .map_err(|_| (StatusCode::BAD_REQUEST, "invalid_request"))
        })
        .transpose()
}
