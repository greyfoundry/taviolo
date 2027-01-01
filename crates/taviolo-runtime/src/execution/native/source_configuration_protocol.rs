//! Read-only configuration observations after the existing native readers close.
use super::{NativeContentError, source_configurations as read};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            DiscoverySourceId, FeedSourceConfigurationRecord, FeedSourceConfigurationRef,
            Opds2SourceConfigurationRecord, Opds2SourceConfigurationRef,
            Opds12SourceConfigurationRecord, Opds12SourceConfigurationRef,
        },
        local_authority::ProvisionedScope,
    },
};
use std::num::NonZeroU64;
use taviolo_api::v1::source_configurations as wire;

fn metadata(
    source: DiscoverySourceId,
    revision: NonZeroU64,
    recorded_at: i64,
    current: bool,
) -> wire::SourceConfigurationMetadata {
    wire::SourceConfigurationMetadata {
        source_id: source.get().to_string(),
        revision: revision.get().to_string(),
        recorded_at_unix_seconds: recorded_at.to_string(),
        current,
    }
}
fn feed(record: FeedSourceConfigurationRecord) -> wire::SourceConfiguration {
    let limits = record.limits;
    wire::SourceConfiguration::Feed {
        metadata: metadata(
            record.reference.source,
            record.reference.revision,
            record.recorded_at,
            record.current,
        ),
        limits: wire::FeedParserLimits {
            bytes: limits.max_bytes(),
            entries: limits.max_entries(),
            depth: limits.max_depth(),
            text: limits.max_text_bytes(),
            representations: limits.max_representations(),
        },
    }
}
fn opds2(record: Opds2SourceConfigurationRecord) -> wire::SourceConfiguration {
    let limits = record.limits;
    wire::SourceConfiguration::Opds2 {
        metadata: metadata(
            record.reference.source,
            record.reference.revision,
            record.recorded_at,
            record.current,
        ),
        limits: wire::Opds2ParserLimits {
            bytes: limits.max_bytes(),
            publications: limits.max_publications(),
            depth: limits.max_depth(),
            text: limits.max_text_bytes(),
            links: limits.max_links(),
            nodes: limits.max_nodes(),
        },
    }
}
fn opds12(record: Opds12SourceConfigurationRecord) -> wire::SourceConfiguration {
    let limits = record.limits.bounds();
    wire::SourceConfiguration::Opds12 {
        metadata: metadata(
            record.reference.source,
            record.reference.revision,
            record.recorded_at,
            record.current,
        ),
        limits: wire::Opds12ParserLimits {
            bytes: limits.bytes,
            entries: limits.entries,
            depth: limits.depth,
            text: limits.text,
            links: limits.links,
            events: limits.events,
            attributes: limits.attributes,
            namespaces: limits.namespaces,
        },
    }
}
fn output(value: Option<wire::SourceConfiguration>) -> Result<Option<String>, NativeContentError> {
    value
        .map(|configuration| {
            serde_json::to_string(&wire::SourceConfigurationObservation {
                api_major: 1,
                configuration,
            })
        })
        .transpose()
        .map_err(|_| NativeContentError::Output)
}

/// Copies one exact feed configuration observation after acknowledged closure.
/// Private configured document locations are never resolved by this read.
/// # Errors
/// Preserves native/request errors; serialization uses a fixed output category.
pub fn inspect_feed_source_configuration_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: FeedSourceConfigurationRef,
) -> Result<Option<String>, NativeContentError> {
    output(read::inspect_feed_source_configuration(config, scope, reference)?.map(feed))
}

/// Copies the current feed head observation after acknowledged closure.
/// The current flag is an observation, not a future execution permit.
/// # Errors
/// Preserves native/request errors; serialization uses a fixed output category.
pub fn inspect_feed_source_configuration_head_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
) -> Result<Option<String>, NativeContentError> {
    output(read::inspect_feed_source_configuration_head(config, scope, source)?.map(feed))
}

/// Copies one exact OPDS2 configuration observation after acknowledged closure.
/// Private configured document locations are never resolved by this read.
/// # Errors
/// Preserves native/request errors; serialization uses a fixed output category.
pub fn inspect_opds2_source_configuration_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: Opds2SourceConfigurationRef,
) -> Result<Option<String>, NativeContentError> {
    output(read::inspect_opds2_source_configuration(config, scope, reference)?.map(opds2))
}

/// Copies the current OPDS2 head observation after acknowledged closure.
/// The current flag is an observation, not a future execution permit.
/// # Errors
/// Preserves native/request errors; serialization uses a fixed output category.
pub fn inspect_opds2_source_configuration_head_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
) -> Result<Option<String>, NativeContentError> {
    output(read::inspect_opds2_source_configuration_head(config, scope, source)?.map(opds2))
}

/// Copies one exact OPDS1.2 configuration observation after acknowledged closure.
/// Private configured document locations are never resolved by this read.
/// # Errors
/// Preserves native/request errors; serialization uses a fixed output category.
pub fn inspect_opds12_source_configuration_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: Opds12SourceConfigurationRef,
) -> Result<Option<String>, NativeContentError> {
    output(read::inspect_opds12_source_configuration(config, scope, reference)?.map(opds12))
}

/// Copies the current OPDS1.2 head observation after acknowledged closure.
/// The current flag is an observation, not a future execution permit.
/// # Errors
/// Preserves native/request errors; serialization uses a fixed output category.
pub fn inspect_opds12_source_configuration_head_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
) -> Result<Option<String>, NativeContentError> {
    output(read::inspect_opds12_source_configuration_head(config, scope, source)?.map(opds12))
}
