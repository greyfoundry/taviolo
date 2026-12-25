//! Draft wire response models and their generated component schemas.
//!
//! Independent of core rules, runtime state and transport frameworks. No routes
//! or stable client-compatibility guarantee are defined by this crate.

#![forbid(unsafe_code)]

pub mod v1;

#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "Taviolo draft wire components",
        description = "Draft response components only. No endpoints or stable API contract."
    ),
    components(schemas(v1::Capabilities, v1::Problem))
)]
struct DraftComponents;

/// Exports OpenAPI 3.1 components for the implemented draft DTOs, with no routes.
#[must_use]
pub fn components_schema() -> utoipa::openapi::OpenApi {
    let mut schema = <DraftComponents as utoipa::OpenApi>::openapi();
    // No original-code licence has been selected.
    schema.info.license = None;
    schema
}
