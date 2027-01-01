//! Draft service description for the accepted native browser composition.
use utoipa::openapi::{
    Content, Header, OpenApi, Ref, Required,
    path::{
        HttpMethod, OperationBuilder, Parameter, ParameterBuilder, ParameterIn, PathItemBuilder,
        PathsBuilder,
    },
    request_body::RequestBodyBuilder,
    response::{Response, ResponseBuilder},
    schema::{ObjectBuilder, Type},
    security::{ApiKey, ApiKeyValue, SecurityRequirement, SecurityScheme},
};

/// Describes discovery, normal browser sessions and explicitly enabled queue/job reads.
/// The host supplies HTTPS and the canonical origin; this document binds no
/// listener, grants no authority and declares no complete stable public API.
/// Components remain available separately through [`crate::components_schema`].
#[must_use]
pub fn browser_service_schema(http_queue: bool) -> OpenApi {
    service_schema(http_queue, false)
}

/// Explicit draft queue observation and durable cancellation composition.
/// Existing session-only and read-only queue documents are unchanged.
#[must_use]
pub fn browser_control_service_schema() -> OpenApi {
    service_schema(true, true)
}

/// Explicit draft queue admission, observation and durable cancellation contract.
/// Existing session, read-only and control documents/components are unchanged.
#[must_use]
pub fn browser_admission_service_schema() -> OpenApi {
    use crate::v1::job_admission::{HttpJobAdmissionReceipt, HttpJobAdmissionRequest};
    use utoipa::PartialSchema;

    let mut document = service_schema(true, true);
    let components = document.components.as_mut().unwrap();
    components.schemas.insert(
        "HttpJobAdmissionRequest".into(),
        HttpJobAdmissionRequest::schema(),
    );
    components.schemas.insert(
        "HttpJobAdmissionReceipt".into(),
        HttpJobAdmissionReceipt::schema(),
    );
    let [library, _, _] = queue_parameters();
    let admission = operation("admitHttpJob", "201", Some("HttpJobAdmissionReceipt"))
        .description(Some("Admits one direct HTTP intent under the current normal session, library grant and explicit operator decision, checked in the same owned transaction as native admission. Supply the same complete request and exact case-sensitive request key for retries; changed input for an existing key is a conflict. Equal-input replay at capacity returns the existing safe job observation and replayed: true with status 200; first admission returns replayed: false with status 201. Pending capacity and request byte/attempt ceilings come from the trusted host, never request-selected capacity. Current host request ceilings also apply to replay. The complete JSON body is at most 8192 bytes; decoded field bounds use UTF-8 bytes. No worker or source transfer is started by this durable intent acknowledgment. Lost delivery may follow commit; retry the same complete request with the same key, never invent a replacement key."))
        .securities(Some([session_requirement()]))
        .parameters(Some(std::iter::once(library).chain(write_headers())))
        .request_body(Some(RequestBodyBuilder::new()
            .required(Some(Required::True))
            .description(Some("Strict owned JSON request: request_key, source, max_bytes and max_attempts. No principal, grant, pending-capacity override or field default. Source is write-only input and never included in the receipt."))
            .content("application/json", Content::new(Some(Ref::from_schema_name("HttpJobAdmissionRequest"))))
            .build()))
        .response("200", response("Identical complete request was already admitted; current safe job observation, not physical transfer completion.", Some(("application/json", "HttpJobAdmissionReceipt"))).build())
        .response("401", response("A current normal browser session is required; an inactive supplied cookie may be deleted.", Some(("application/problem+json", "Problem"))).header("Set-Cookie", session_cookie_header()).build())
        .response("409", problem("The scoped request key already identifies different complete input."))
        .response("415", problem("JSON media type required."));
    document.paths.add_path_operation(
        "/api/v1/libraries/{library}/http-jobs",
        vec![HttpMethod::Post],
        admission,
    );
    document
}

fn service_schema(http_queue: bool, control: bool) -> OpenApi {
    let mut document = crate::components_schema();
    document.info.title = "Taviolo draft browser service".into();
    document.info.description = Some("Implemented native browser routes only. The host supplies authenticated HTTPS and a canonical origin. Current session, library grant and operator decisions remain runtime requirements. Draft contract; no complete stable public API guarantee.".into());
    if let Some(components) = document.components.as_mut() {
        components.add_security_scheme(
            "browserSession",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new("__Host-taviolo-session"))),
        );
    }
    let optional = || vec![SecurityRequirement::default(), session_requirement()];
    let discovery = operation("getCapabilities", "200", Some("Capabilities"))
        .securities(Some(Vec::<SecurityRequirement>::new()));
    let status = operation("getSession", "200", Some("SessionStatus"))
        .response(
            "200",
            response(
                "Current session observation; an inactive supplied cookie may be deleted.",
                Some(("application/json", "SessionStatus")),
            )
            .header("Set-Cookie", session_cookie_header())
            .build(),
        )
        .securities(Some(optional()));
    let login = operation("createSession", "200", Some("SessionStatus"))
        .response("200", response("Session cookie issued.", Some(("application/json", "SessionStatus"))).header("Set-Cookie", session_cookie_header()).build())
        .securities(Some(optional()))
        .parameters(Some(write_headers()))
        .request_body(Some(RequestBodyBuilder::new()
            .required(Some(Required::True))
            .description(Some("Strict JSON login; decoded login/password bounds use UTF-8 bytes. The complete request body is limited to 8192 bytes. Unknown and duplicate fields are rejected by the existing runtime."))
            .content("application/json", Content::new(Some(Ref::from_schema_name("SessionLogin"))))
            .build()))
        .response("400", response("Invalid application request; a supplied invalid cookie may be deleted.", Some(("application/problem+json", "Problem"))).header("Set-Cookie", session_cookie_header()).build())
        .response("401", problem("Authentication failed."))
        .response("415", problem("JSON media type required."));
    let logout = operation("deleteSession", "204", None)
        .response(
            "204",
            response("Session cookie deleted.", None)
                .header("Set-Cookie", session_cookie_header())
                .build(),
        )
        .securities(Some(optional()))
        .parameters(Some(write_headers()));
    let mut paths = PathsBuilder::new()
        .path(
            "/api",
            PathItemBuilder::new()
                .operation(HttpMethod::Get, discovery)
                .build(),
        )
        .path(
            "/api/v1/session",
            PathItemBuilder::new()
                .operation(HttpMethod::Get, status)
                .operation(HttpMethod::Post, login)
                .operation(HttpMethod::Delete, logout)
                .build(),
        );
    if http_queue {
        let queue = operation("listHttpJobs", "200", Some("HttpQueuePage"))
            .securities(Some([session_requirement()]))
            .parameters(Some(queue_parameters()))
            .response("401", response("A current normal browser session is required; an inactive supplied cookie may be deleted.", Some(("application/problem+json", "Problem"))).header("Set-Cookie", session_cookie_header()).build());
        paths = paths.path(
            "/api/v1/libraries/{library}/http-jobs",
            PathItemBuilder::new()
                .operation(HttpMethod::Get, queue)
                .build(),
        );
        let job = operation("getHttpJob", "200", Some("HttpJobObservation"))
            .securities(Some([session_requirement()]))
            .parameters(Some(job_parameters()))
            .response("401", response("A current normal browser session is required; an inactive supplied cookie may be deleted.", Some(("application/problem+json", "Problem"))).header("Set-Cookie", session_cookie_header()).build())
            .response("404", problem("No existing job was found in the current principal/library scope."));
        paths = paths.path(
            "/api/v1/libraries/{library}/http-jobs/{job}",
            PathItemBuilder::new()
                .operation(HttpMethod::Get, job)
                .build(),
        );
    }
    if control {
        let cancel = operation("cancelHttpJob", "200", Some("HttpJobObservation"))
            .description(Some("Requests cancellation of an existing job in the current principal/library scope. Send an empty body with Content-Type application/json, the exact canonical Origin and X-Taviolo-Request: 1. Current session binding, credential generation, expiry, library grant and operator permission are checked in the same owned transaction as the existing native cancellation policy. Repetition is idempotent for the same job. Ready becomes cancelled; running becomes cancelling; reconciling records cancellation intent; terminal state is unchanged. This metadata acknowledgment proves neither physical worker stop nor released capacity. Lost delivery may follow commit; retry or inspect the same job. No source material is read and no worker or grant is created."))
            .securities(Some([session_requirement()]))
            .parameters(Some(job_parameters().into_iter().chain(write_headers())))
            .response("401", response("A current normal browser session is required; an inactive supplied cookie may be deleted.", Some(("application/problem+json", "Problem"))).header("Set-Cookie", session_cookie_header()).build())
            .response("404", problem("No existing job was found in the current principal/library scope."))
            .response("415", problem("JSON media type required, including for the empty cancellation body."));
        paths = paths.path(
            "/api/v1/libraries/{library}/http-jobs/{job}/cancel",
            PathItemBuilder::new()
                .operation(HttpMethod::Post, cancel)
                .build(),
        );
    }
    document.paths = paths.build();
    document
}
fn session_requirement() -> SecurityRequirement {
    SecurityRequirement::new("browserSession", Vec::<String>::new())
}
fn session_cookie_header() -> Header {
    let mut header = Header::new(ObjectBuilder::new().schema_type(Type::String));
    header.description = Some("Opaque host-only browser session cookie; Secure, HttpOnly, SameSite Strict, Path / and no Domain. Issuance has fixed absolute expiry. Logout and inactive-session observations may delete the supplied cookie.".into());
    header
}
fn fixed_header(value: &str) -> Header {
    Header::new(
        ObjectBuilder::new()
            .schema_type(Type::String)
            .enum_values(Some([value])),
    )
}
fn response(description: &str, body: Option<(&str, &str)>) -> ResponseBuilder {
    let mut response = ResponseBuilder::new()
        .description(description)
        .header("Cache-Control", fixed_header("no-store"))
        .header("X-Content-Type-Options", fixed_header("nosniff"))
        .header(
            "X-Request-ID",
            Header::new(ObjectBuilder::new().schema_type(Type::String)),
        );
    if let Some((media, model)) = body {
        response = response.content(media, Content::new(Some(Ref::from_schema_name(model))));
    }
    response
}
fn problem(description: &str) -> Response {
    response(description, Some(("application/problem+json", "Problem"))).build()
}
fn operation(id: &str, success: &str, model: Option<&str>) -> OperationBuilder {
    let mut operation = OperationBuilder::new().operation_id(Some(id)).response(
        success,
        response(
            "Successful application response.",
            model.map(|name| ("application/json", name)),
        )
        .build(),
    );
    for (code, description) in [
        ("400", "Invalid application request."),
        (
            "403",
            "Origin, authority, current scope or trusted operator decision denied.",
        ),
        ("408", "Application body collection deadline exceeded."),
        ("413", "Application request body too large."),
        ("414", "Application request target too long."),
        ("431", "Application headers exceed their bounds."),
        ("500", "Internal application response failure."),
        ("503", "Native state unavailable."),
        (
            "default",
            "Application problem response. Parser or transport failure may precede an application response.",
        ),
    ] {
        operation = operation.response(code, problem(description));
    }
    operation.response(
        "429",
        response(
            "Shared application admission limit reached.",
            Some(("application/problem+json", "Problem")),
        )
        .header("Retry-After", fixed_header("60"))
        .build(),
    )
}
fn write_headers() -> [Parameter; 2] {
    [
        ParameterBuilder::new()
            .name("Origin")
            .parameter_in(ParameterIn::Header)
            .required(Required::True)
            .description(Some(
                "Must exactly match the configured canonical HTTPS origin.",
            ))
            .schema(Some(ObjectBuilder::new().schema_type(Type::String)))
            .build(),
        ParameterBuilder::new()
            .name("X-Taviolo-Request")
            .parameter_in(ParameterIn::Header)
            .required(Required::True)
            .schema(Some(
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .enum_values(Some(["1"])),
            ))
            .build(),
    ]
}
fn queue_parameters() -> [Parameter; 3] {
    [
        ParameterBuilder::new().name("library").parameter_in(ParameterIn::Path).required(Required::True)
            .description(Some("Positive canonical decimal installation-local library ID, at most 9223372036854775807. The position confers no caller authority."))
            .schema(Some(ObjectBuilder::new().schema_type(Type::String).max_length(Some(19)).pattern(Some("^[1-9][0-9]*$")))).build(),
        ParameterBuilder::new().name("after").parameter_in(ParameterIn::Query).required(Required::True)
            .description(Some("Canonical decimal position in 0..=9223372036854775807; 0 starts a page. Both query fields occur exactly once, with no other fields; the complete ASCII query is at most 64 bytes. Paging is live, not a snapshot."))
            .schema(Some(ObjectBuilder::new().schema_type(Type::String).max_length(Some(19)).pattern(Some("^(0|[1-9][0-9]*)$")))).build(),
        ParameterBuilder::new().name("limit").parameter_in(ParameterIn::Query).required(Required::True)
            .description(Some("Canonical decimal page bound, 1..=255, with no default."))
            .schema(Some(ObjectBuilder::new().schema_type(Type::Integer).minimum(Some(1)).maximum(Some(255)))).build(),
    ]
}

fn job_parameters() -> [Parameter; 2] {
    let [library, _, _] = queue_parameters();
    [
        library,
        ParameterBuilder::new().name("job").parameter_in(ParameterIn::Path).required(Required::True)
            .description(Some("Positive canonical decimal installation-local job ID, at most 9223372036854775807. The read accepts no query or body, observes current session/library/operator authority and starts no source. It does not certify physical stop or completion."))
            .schema(Some(ObjectBuilder::new().schema_type(Type::String).max_length(Some(19)).pattern(Some("^[1-9][0-9]*$")))).build(),
    ]
}
