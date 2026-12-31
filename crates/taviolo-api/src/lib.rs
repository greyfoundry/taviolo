//! Draft wire models and their generated component schemas.
//!
//! Independent of core rules, runtime state and transport frameworks. No routes
//! or stable client-compatibility guarantee are defined by this crate.

#![forbid(unsafe_code)]

pub mod v1;

#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "Taviolo draft wire components",
        description = "Draft wire components only. No endpoint definitions or stable API contract."
    ),
    components(schemas(
        v1::Capabilities,
        v1::Problem,
        v1::queue::HttpQueuePage,
        v1::queue::HttpJobObservation,
        v1::queue::HttpQueueEntry,
        v1::queue::HttpJobState,
        v1::session::SessionLogin,
        v1::session::SessionStatus
    ))
)]
struct DraftComponents;

/// Exports OpenAPI 3.1 components for the implemented draft DTOs, with no routes.
#[must_use]
pub fn components_schema() -> utoipa::openapi::OpenApi {
    let mut schema = <DraftComponents as utoipa::OpenApi>::openapi();
    // Component metadata does not define service/API licensing terms.
    schema.info.license = None;
    schema
}
