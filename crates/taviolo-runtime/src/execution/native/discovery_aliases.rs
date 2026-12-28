use super::{NativeContentError, owned, read_operator_document};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            DiscoverySourceAliasInput, DiscoverySourceAliasKey, DiscoverySourceAliasRecord,
            DiscoverySourceAliasRef, DiscoverySourceAliasSaved, DiscoverySourceId,
            DiscoverySourceNamespace,
        },
        local_authority::ProvisionedScope,
    },
};
use std::io::Read;

/// Exact private alias name for trusted offline composition, distinct from identity.
#[derive(Debug)]
pub struct DiscoverySourceAliasNameInput {
    namespace: DiscoverySourceNamespace,
    alias: DiscoverySourceAliasKey,
}
impl DiscoverySourceAliasNameInput {
    /// Reads one strict UTF-8 JSON object, bounded to 8192 raw bytes.
    ///
    /// # Errors
    /// Refuses read/shape/bound failures and invalid exact namespace/name values.
    /// Errors and Debug output omit private input.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            namespace: String,
            alias: String,
        }
        let input: Document = read_operator_document(reader)?;
        Ok(Self {
            namespace: DiscoverySourceNamespace::parse(&input.namespace)
                .map_err(|_| NativeContentError::InvalidInput)?,
            alias: DiscoverySourceAliasKey::parse(&input.alias)
                .map_err(|_| NativeContentError::InvalidInput)?,
        })
    }
}

/// Saves/replays one exact alias observation through existing SDK CAS/history.
///
/// # Errors
/// Requires valid exact input, current scope/grants and acknowledged native close.
/// None is explicit unbinding; output loss requires the identical complete tuple.
pub fn revise_discovery_source_alias(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    name: &DiscoverySourceAliasNameInput,
    expected_revision: u64,
    target: Option<DiscoverySourceId>,
    observed_at: i64,
) -> Result<DiscoverySourceAliasSaved, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: name.namespace.clone(),
                    alias: name.alias.clone(),
                    expected_revision,
                    target,
                    observed_at,
                },
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Observes the current head, including explicit unbinding, without creating one.
///
/// # Errors
/// Requires current scope/grants and acknowledged native owner closure.
pub fn resolve_discovery_source_alias(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    name: &DiscoverySourceAliasNameInput,
) -> Result<Option<DiscoverySourceAliasRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().resolve_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                &name.namespace,
                &name.alias,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Inspects one immutable local alias reference with its current-head observation.
///
/// # Errors
/// Requires current scope/grants and acknowledged native owner closure.
pub fn inspect_discovery_source_alias(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: DiscoverySourceAliasRef,
) -> Result<Option<DiscoverySourceAliasRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                reference,
            ))
            .map_err(NativeContentError::Request)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alias_name_input_uses_exact_sdk_bounds_and_redacted_debug() {
        let namespace = "a".repeat(64);
        let name = "é".repeat(512);
        let bytes =
            serde_json::to_vec(&serde_json::json!({"namespace":namespace,"alias":name})).unwrap();
        let input = DiscoverySourceAliasNameInput::from_reader(bytes.as_slice()).unwrap();
        assert_eq!(input.namespace.as_str(), namespace);
        assert_eq!(input.alias.expose_alias(), name);
        let debug = format!("{input:?}");
        assert!(!debug.contains(&namespace) && !debug.contains(&name));
        for (namespace, name) in [
            ("a".repeat(65), "valid".to_owned()),
            ("valid".to_owned(), "é".repeat(513)),
            ("valid".to_owned(), " surrounding ".to_owned()),
            ("valid".to_owned(), "line\nbreak".to_owned()),
        ] {
            let bytes =
                serde_json::to_vec(&serde_json::json!({"namespace":namespace,"alias":name}))
                    .unwrap();
            assert_eq!(
                DiscoverySourceAliasNameInput::from_reader(bytes.as_slice()).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
    }
    #[test]
    fn alias_name_document_is_strict_and_shares_the_full_raw_byte_bound() {
        for bytes in [
            b"".as_slice(),
            br#"{"namespace":"account"}"#,
            br#"{"namespace":"account","alias":null}"#,
            br#"{"namespace":"account","alias":"name","identifier":"wrong-kind"}"#,
            br#"{"namespace":"account","namespace":"other","alias":"name"}"#,
            br#"{"namespace":"account","alias":"name","alias":"other"}"#,
            br#"{"namespace":"account","alias":"name"} {}"#,
            b"\xff",
        ] {
            assert_eq!(
                DiscoverySourceAliasNameInput::from_reader(bytes).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
        let mut full = br#"{"namespace":"account","alias":"name"}"#.to_vec();
        full.resize(8192, b' ');
        DiscoverySourceAliasNameInput::from_reader(full.as_slice()).unwrap();
        full.push(b' ');
        assert_eq!(
            DiscoverySourceAliasNameInput::from_reader(full.as_slice()).unwrap_err(),
            NativeContentError::InvalidInput
        );
    }
}
