//! Draft declared-source configuration metadata, separate from private input,
//! source identity and execution permission. These responses select no defaults.
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Exact installation-local position. `current` is observed at read time, not
/// immutable revision content or a promise that this remains the current head.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct SourceConfigurationMetadata {
    pub source_id: String,
    pub revision: String,
    pub recorded_at_unix_seconds: String,
    pub current: bool,
}

/// Selected RSS2/Atom1 parser ceilings, not transfer limits or discovery budgets.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct FeedParserLimits {
    pub bytes: u32,
    pub entries: u16,
    pub depth: u8,
    pub text: u32,
    pub representations: u8,
}

/// Selected OPDS2 JSON parser ceilings; no network or completion assertion.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct Opds2ParserLimits {
    pub bytes: u32,
    pub publications: u16,
    pub depth: u8,
    pub text: u32,
    pub links: u16,
    pub nodes: u32,
}

/// Selected OPDS1.2 XML parser ceilings, including events, attributes and namespaces.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct Opds12ParserLimits {
    pub bytes: u32,
    pub entries: u16,
    pub depth: u8,
    pub text: u32,
    pub links: u16,
    pub events: u32,
    pub attributes: u16,
    pub namespaces: u16,
}

/// Read-only metadata for an explicitly selected configured-source family.
/// Unknown future kinds remain unknown rather than acquiring a parser meaning.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceConfiguration {
    Feed {
        metadata: SourceConfigurationMetadata,
        limits: FeedParserLimits,
    },
    Opds2 {
        metadata: SourceConfigurationMetadata,
        limits: Opds2ParserLimits,
    },
    Opds12 {
        metadata: SourceConfigurationMetadata,
        limits: Opds12ParserLimits,
    },
    #[serde(other)]
    Unknown,
}

/// Metadata copied after the existing native reader acknowledges owner closure.
/// Private configured document locations and principal/library fields are omitted.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct SourceConfigurationObservation {
    #[schema(maximum = 65535)]
    pub api_major: u16,
    pub configuration: SourceConfiguration,
}

#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "Taviolo draft source-configuration observation components",
        description = "Read-only current or exact historical metadata, not desired inputs, source resolution or effect permission. No endpoints or complete stable API guarantee."
    ),
    components(schemas(
        SourceConfigurationMetadata,
        FeedParserLimits,
        Opds2ParserLimits,
        Opds12ParserLimits,
        SourceConfiguration,
        SourceConfigurationObservation
    ))
)]
struct SourceConfigurationComponents;

/// Exports separate draft metadata components without routes or changes to
/// existing default and browser service documents.
#[must_use]
pub fn components_schema() -> utoipa::openapi::OpenApi {
    let mut schema = <SourceConfigurationComponents as utoipa::OpenApi>::openapi();
    schema.info.license = None;
    schema
}
