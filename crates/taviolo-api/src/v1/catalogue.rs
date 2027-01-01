//! Draft read-only catalogue metadata. Local IDs and signed registration times
//! are decimal strings so clients retain precision. These records describe the
//! current installation, with no provider-identity or restore portability claim.
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Logical item registration, independent of jobs and physical content.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CatalogueItem {
    pub id: String,
    pub registered_at_unix_seconds: String,
}

/// Local provider-identity linkage, with its private namespace and identifier
/// omitted. This record makes no assertion about source observation or bytes.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CatalogueSourceIdentity {
    pub id: String,
    pub item_id: String,
    pub registered_at_unix_seconds: String,
}

/// Existing registration of an identity through one particular local source.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CatalogueSourceProvenance {
    pub source_id: String,
    pub identity_id: String,
    pub registered_at_unix_seconds: String,
}

/// One logical item returned under the caller's current scope.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CatalogueItemObservation {
    #[schema(maximum = 65535)]
    pub api_major: u16,
    pub item: CatalogueItem,
}

/// One local source-identity record returned under the current scope.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CatalogueSourceIdentityObservation {
    #[schema(maximum = 65535)]
    pub api_major: u16,
    pub identity: CatalogueSourceIdentity,
}

/// Canonical item and identity, plus an explicit source-specific observation.
/// Null provenance means this read found no registration through that source;
/// finding a canonical identity alone must not invent that registration.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CatalogueSourceLookupObservation {
    #[schema(maximum = 65535)]
    pub api_major: u16,
    pub item: CatalogueItem,
    pub identity: CatalogueSourceIdentity,
    #[serde(deserialize_with = "provenance")]
    #[schema(required = true)]
    pub provenance: Option<CatalogueSourceProvenance>,
}

fn provenance<'de, D>(deserializer: D) -> Result<Option<CatalogueSourceProvenance>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<CatalogueSourceProvenance>::deserialize(deserializer)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "Taviolo draft catalogue metadata components",
        description = "Current-scope read-only metadata components. No endpoint definitions or stable-complete API guarantee."
    ),
    components(schemas(
        CatalogueItem,
        CatalogueSourceIdentity,
        CatalogueSourceProvenance,
        CatalogueItemObservation,
        CatalogueSourceIdentityObservation,
        CatalogueSourceLookupObservation
    ))
)]
struct CatalogueComponents;

/// Exports the separate draft catalogue component document, without routes or
/// changes to the existing default component and browser service documents.
#[must_use]
pub fn components_schema() -> utoipa::openapi::OpenApi {
    let mut schema = <CatalogueComponents as utoipa::OpenApi>::openapi();
    schema.info.license = None;
    schema
}
