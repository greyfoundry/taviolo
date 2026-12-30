//! Declared source inputs and metadata through the existing acknowledged owner.
use super::{NativeContentError, owned};
use crate::{
    adapters::sources::{
        feeds::FeedLimits,
        opds::{Opds12Bounds, Opds12Limits, OpdsLimits},
    },
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            DiscoverySourceId, FeedSourceConfigurationInput, FeedSourceConfigurationRecord,
            FeedSourceConfigurationRef, FeedSourceConfigurationSaved,
            Opds2SourceConfigurationInput, Opds2SourceConfigurationRecord,
            Opds2SourceConfigurationRef, Opds2SourceConfigurationSaved,
            Opds12SourceConfigurationInput, Opds12SourceConfigurationRecord,
            Opds12SourceConfigurationRef, Opds12SourceConfigurationSaved, SourceUri,
        },
        local_authority::ProvisionedScope,
    },
};
use std::io::Read;

/// One bounded private desired feed document; saving it starts no request.
#[derive(Debug)]
pub struct FeedSourceConfigurationDesiredInput(FeedSourceConfigurationInput);
impl FeedSourceConfigurationDesiredInput {
    /// Reads one strict 8192-raw-byte document with every parser ceiling explicit.
    /// # Errors
    /// Refuses malformed, duplicate, unknown or invalid values with fixed diagnostics.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Limits {
            bytes: u32,
            entries: u16,
            depth: u8,
            text: u32,
            representations: u8,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            document: String,
            limits: Limits,
        }
        let d: Document = super::read_operator_document(reader)?;
        let limits = FeedLimits::new(
            d.limits.bytes,
            d.limits.entries,
            d.limits.depth,
            d.limits.text,
            d.limits.representations,
        )
        .map_err(|_| NativeContentError::InvalidInput)?;
        let document =
            SourceUri::from_owned(d.document).map_err(|_| NativeContentError::InvalidInput)?;
        Ok(Self(FeedSourceConfigurationInput { document, limits }))
    }
}
/// Saves/replays an exact declared feed input through the existing scoped SDK.
/// # Errors
/// Requires current grants and original input identity; success follows acknowledged close.
/// Retry the original predecessor/body after uncertain output, including after later edits.
pub fn revise_feed_source_configuration(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
    expected: u64,
    input: FeedSourceConfigurationDesiredInput,
) -> Result<FeedSourceConfigurationSaved, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                expected,
                input.0,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies exact feed revision metadata without resolving its private input.
/// # Errors
/// Requires current scope/grants and acknowledged owner close. This grants no effect.
pub fn inspect_feed_source_configuration(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: FeedSourceConfigurationRef,
) -> Result<Option<FeedSourceConfigurationRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                reference,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies the current feed head metadata; original histories remain independently selected.
/// # Errors
/// Requires current scope/grants and acknowledged close; no private body is resolved.
pub fn inspect_feed_source_configuration_head(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
) -> Result<Option<FeedSourceConfigurationRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_feed_source_configuration_head(
                scope.principal,
                scope.library,
                true,
                source,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// One bounded private desired opds2 document; saving it starts no request.
#[derive(Debug)]
pub struct Opds2SourceConfigurationDesiredInput(Opds2SourceConfigurationInput);
impl Opds2SourceConfigurationDesiredInput {
    /// Reads one strict 8192-raw-byte document with every parser ceiling explicit.
    /// # Errors
    /// Refuses malformed, duplicate, unknown or invalid values with fixed diagnostics.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Limits {
            bytes: u32,
            publications: u16,
            depth: u8,
            text: u32,
            links: u16,
            nodes: u32,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            document: String,
            limits: Limits,
        }
        let d: Document = super::read_operator_document(reader)?;
        let limits = OpdsLimits::new(
            d.limits.bytes,
            d.limits.publications,
            d.limits.depth,
            d.limits.text,
            d.limits.links,
            d.limits.nodes,
        )
        .map_err(|_| NativeContentError::InvalidInput)?;
        let document =
            SourceUri::from_owned(d.document).map_err(|_| NativeContentError::InvalidInput)?;
        Ok(Self(Opds2SourceConfigurationInput { document, limits }))
    }
}
/// Saves/replays an exact declared opds2 input through the existing scoped SDK.
/// # Errors
/// Requires current grants and original input identity; success follows acknowledged close.
/// Retry the original predecessor/body after uncertain output, including after later edits.
pub fn revise_opds2_source_configuration(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
    expected: u64,
    input: Opds2SourceConfigurationDesiredInput,
) -> Result<Opds2SourceConfigurationSaved, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                expected,
                input.0,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies exact opds2 revision metadata without resolving its private input.
/// # Errors
/// Requires current scope/grants and acknowledged owner close. This grants no effect.
pub fn inspect_opds2_source_configuration(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: Opds2SourceConfigurationRef,
) -> Result<Option<Opds2SourceConfigurationRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                reference,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies the current opds2 head metadata; original histories remain independently selected.
/// # Errors
/// Requires current scope/grants and acknowledged close; no private body is resolved.
pub fn inspect_opds2_source_configuration_head(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
) -> Result<Option<Opds2SourceConfigurationRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_opds2_source_configuration_head(
                scope.principal,
                scope.library,
                true,
                source,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// One bounded private desired opds12 document; saving it starts no request.
#[derive(Debug)]
pub struct Opds12SourceConfigurationDesiredInput(Opds12SourceConfigurationInput);
impl Opds12SourceConfigurationDesiredInput {
    /// Reads one strict 8192-raw-byte document with every parser ceiling explicit.
    /// # Errors
    /// Refuses malformed, duplicate, unknown or invalid values with fixed diagnostics.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Limits {
            bytes: u32,
            entries: u16,
            depth: u8,
            text: u32,
            links: u16,
            events: u32,
            attributes: u16,
            namespaces: u16,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            document: String,
            limits: Limits,
        }
        let d: Document = super::read_operator_document(reader)?;
        let limits = Opds12Limits::new(Opds12Bounds {
            bytes: d.limits.bytes,
            entries: d.limits.entries,
            depth: d.limits.depth,
            text: d.limits.text,
            links: d.limits.links,
            events: d.limits.events,
            attributes: d.limits.attributes,
            namespaces: d.limits.namespaces,
        })
        .map_err(|_| NativeContentError::InvalidInput)?;
        let document =
            SourceUri::from_owned(d.document).map_err(|_| NativeContentError::InvalidInput)?;
        Ok(Self(Opds12SourceConfigurationInput { document, limits }))
    }
}
/// Saves/replays an exact declared opds12 input through the existing scoped SDK.
/// # Errors
/// Requires current grants and original input identity; success follows acknowledged close.
/// Retry the original predecessor/body after uncertain output, including after later edits.
pub fn revise_opds12_source_configuration(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
    expected: u64,
    input: Opds12SourceConfigurationDesiredInput,
) -> Result<Opds12SourceConfigurationSaved, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                expected,
                input.0,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies exact opds12 revision metadata without resolving its private input.
/// # Errors
/// Requires current scope/grants and acknowledged owner close. This grants no effect.
pub fn inspect_opds12_source_configuration(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: Opds12SourceConfigurationRef,
) -> Result<Option<Opds12SourceConfigurationRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                reference,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies the current opds12 head metadata; original histories remain independently selected.
/// # Errors
/// Requires current scope/grants and acknowledged close; no private body is resolved.
pub fn inspect_opds12_source_configuration_head(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
) -> Result<Option<Opds12SourceConfigurationRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_opds12_source_configuration_head(
                scope.principal,
                scope.library,
                true,
                source,
            ))
            .map_err(NativeContentError::Request)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const FEED: &str = r#"{"document":"https://source.example.test/feed.xml?owned-private-original","limits":{"bytes":65536,"entries":64,"depth":16,"text":4096,"representations":4}}"#;
    const JSON: &str = r#"{"document":"https://source.example.test/catalog.json?owned-private-original","limits":{"bytes":65536,"publications":64,"depth":16,"text":4096,"links":32,"nodes":8192}}"#;
    const XML: &str = r#"{"document":"https://source.example.test/catalog.xml?owned-private-original","limits":{"bytes":65536,"entries":64,"depth":16,"text":4096,"links":32,"events":8192,"attributes":32,"namespaces":256}}"#;
    #[test]
    fn feed_desired_input_keeps_every_explicit_limit_and_redacts_the_private_document() {
        let input = FeedSourceConfigurationDesiredInput::from_reader(FEED.as_bytes()).unwrap();
        let l = input.0.limits;
        assert_eq!(
            (
                l.max_bytes(),
                l.max_entries(),
                l.max_depth(),
                l.max_text_bytes(),
                l.max_representations()
            ),
            (65536, 64, 16, 4096, 4)
        );
        let debug = format!("{input:?}");
        assert!(!debug.contains("source.example.test") && !debug.contains("owned-private"));
    }
    #[test]
    fn json_desired_input_keeps_publication_and_node_limits_without_feed_substitutions() {
        let input = Opds2SourceConfigurationDesiredInput::from_reader(JSON.as_bytes()).unwrap();
        let l = input.0.limits;
        assert_eq!(
            (
                l.max_bytes(),
                l.max_publications(),
                l.max_depth(),
                l.max_text_bytes(),
                l.max_links(),
                l.max_nodes()
            ),
            (65536, 64, 16, 4096, 32, 8192)
        );
        assert!(!format!("{input:?}").contains("owned-private"));
    }
    #[test]
    fn xml_desired_input_keeps_all_eight_independent_bounds_and_redacts_the_document() {
        let input = Opds12SourceConfigurationDesiredInput::from_reader(XML.as_bytes()).unwrap();
        assert_eq!(
            input.0.limits.bounds(),
            Opds12Bounds {
                bytes: 65536,
                entries: 64,
                depth: 16,
                text: 4096,
                links: 32,
                events: 8192,
                attributes: 32,
                namespaces: 256
            }
        );
        assert!(!format!("{input:?}").contains("owned-private"));
    }
    type Reader = fn(&[u8]) -> Result<(), NativeContentError>;
    fn readers() -> [(Reader, &'static str); 3] {
        [
            (
                |b| FeedSourceConfigurationDesiredInput::from_reader(b).map(|_| ()),
                FEED,
            ),
            (
                |b| Opds2SourceConfigurationDesiredInput::from_reader(b).map(|_| ()),
                JSON,
            ),
            (
                |b| Opds12SourceConfigurationDesiredInput::from_reader(b).map(|_| ()),
                XML,
            ),
        ]
    }
    #[test]
    fn every_configuration_reader_counts_trailing_whitespace_in_the_raw_eight_kibibytes() {
        for (read, doc) in readers() {
            let mut body = doc.to_owned();
            body.push_str(&" ".repeat(8192 - body.len()));
            assert_eq!(body.len(), 8192);
            assert!(read(body.as_bytes()).is_ok());
            body.push(' ');
            assert_eq!(read(body.as_bytes()), Err(NativeContentError::InvalidInput));
        }
    }
    #[test]
    fn missing_duplicate_unknown_and_invalid_limits_fail_without_retaining_private_values() {
        for (read, doc) in readers() {
            let value: serde_json::Value = serde_json::from_str(doc).unwrap();
            let mut cases = vec![
                "{}".to_owned(),
                doc.replacen(
                    "\"document\":",
                    "\"document\":\"https://duplicate.example.test/\",\"document\":",
                    1,
                ),
            ];
            let mut extra = value.clone();
            extra["unexpected"] = "owned-private-extra".into();
            cases.push(extra.to_string());
            let mut extra = value.clone();
            extra["limits"]["unexpected"] = 1.into();
            cases.push(extra.to_string());
            let mut empty = value.clone();
            empty["document"] = "".into();
            cases.push(empty.to_string());
            for key in value["limits"].as_object().unwrap().keys() {
                let mut missing = value.clone();
                missing["limits"].as_object_mut().unwrap().remove(key);
                cases.push(missing.to_string());
                for invalid in [0u64, u64::MAX] {
                    let mut invalid_body = value.clone();
                    invalid_body["limits"][key] = invalid.into();
                    cases.push(invalid_body.to_string());
                }
            }
            for body in cases {
                let error = read(body.as_bytes()).unwrap_err();
                assert_eq!(error, NativeContentError::InvalidInput);
                let text = error.to_string();
                assert!(!text.contains("owned-private") && !text.contains("source.example.test"));
            }
        }
    }
}
