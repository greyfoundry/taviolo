use super::{NativeContentError, owned};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            DiscoverySourceId, DiscoverySourceIdentifier, DiscoverySourceNamespace,
            DiscoverySourceRecord, DiscoverySourceRegistered,
        },
        local_authority::ProvisionedScope,
    },
};
use std::io::Read;

/// Bounded exact identity input for trusted local composition; no source address.
#[derive(Debug)]
pub struct DiscoverySourceIdentityInput {
    namespace: DiscoverySourceNamespace,
    identifier: DiscoverySourceIdentifier,
}
impl DiscoverySourceIdentityInput {
    /// Reads exactly one strict JSON document, bounded to 8192 raw bytes.
    ///
    /// # Errors
    /// Refuses read failures, oversized documents, unknown/duplicate fields and
    /// values outside the existing exact identity grammar. Errors omit input.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            namespace: String,
            identifier: String,
        }
        let mut bytes = Vec::new();
        reader
            .take(8193)
            .read_to_end(&mut bytes)
            .map_err(|_| NativeContentError::InvalidInput)?;
        if bytes.len() > 8192 {
            return Err(NativeContentError::InvalidInput);
        }
        let input: Document =
            serde_json::from_slice(&bytes).map_err(|_| NativeContentError::InvalidInput)?;
        Ok(Self {
            namespace: DiscoverySourceNamespace::parse(&input.namespace)
                .map_err(|_| NativeContentError::InvalidInput)?,
            identifier: DiscoverySourceIdentifier::parse(&input.identifier)
                .map_err(|_| NativeContentError::InvalidInput)?,
        })
    }
}

/// Registers/replays an exact scoped identity, without starting source effects.
///
/// # Errors
/// Requires current permission, prepared native state and acknowledged closure.
/// Repeat the exact identity after lost output to recover the original record.
pub fn register_discovery_source(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    input: &DiscoverySourceIdentityInput,
) -> Result<DiscoverySourceRegistered, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &input.namespace,
                &input.identifier,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Finds an exact scoped identity without creating one or opening source keys.
///
/// # Errors
/// Requires current permission and acknowledged native owner closure.
pub fn find_discovery_source(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    input: &DiscoverySourceIdentityInput,
) -> Result<Option<DiscoverySourceRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().find_discovery_source(
                scope.principal,
                scope.library,
                true,
                &input.namespace,
                &input.identifier,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Inspects an own-scope local handle without reading identity input or keys.
///
/// # Errors
/// Requires current permission and acknowledged native owner closure.
pub fn inspect_discovery_source(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    id: DiscoverySourceId,
) -> Result<Option<DiscoverySourceRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_discovery_source(
                scope.principal,
                scope.library,
                true,
                id,
            ))
            .map_err(NativeContentError::Request)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_document_preserves_exact_sdk_bounds_and_redacts_debug_output() {
        let namespace = "a".repeat(64);
        let identifier = "é".repeat(512);
        let bytes =
            serde_json::to_vec(&serde_json::json!({"namespace":namespace,"identifier":identifier}))
                .unwrap();
        let input = DiscoverySourceIdentityInput::from_reader(bytes.as_slice()).unwrap();
        assert_eq!(input.namespace.as_str(), namespace);
        assert_eq!(input.identifier.expose_identifier(), identifier);
        let debug = format!("{input:?}");
        assert!(!debug.contains(&namespace) && !debug.contains(&identifier));
        for (namespace, identifier) in [
            ("a".repeat(65), "valid".to_owned()),
            ("valid".to_owned(), "é".repeat(513)),
            ("valid".to_owned(), " surrounding-space ".to_owned()),
            ("valid".to_owned(), "line\nbreak".to_owned()),
        ] {
            let bytes = serde_json::to_vec(
                &serde_json::json!({"namespace":namespace,"identifier":identifier}),
            )
            .unwrap();
            assert_eq!(
                DiscoverySourceIdentityInput::from_reader(bytes.as_slice()).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
    }

    #[test]
    fn identity_document_requires_one_complete_strict_object_and_bounded_input() {
        for bytes in [
            b"".as_slice(),
            br#"{"namespace":"account"}"#,
            br#"{"namespace":"account","identifier":null}"#,
            br#"{"namespace":"account","identifier":"stable","extra":1}"#,
            br#"{"namespace":"account","namespace":"other","identifier":"stable"}"#,
            br#"{"namespace":"account","identifier":"stable","identifier":"other"}"#,
            br#"{"namespace":"account","identifier":"stable"} {}"#,
            b"\xff",
        ] {
            assert_eq!(
                DiscoverySourceIdentityInput::from_reader(bytes).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
        let mut full = br#"{"namespace":"account","identifier":"stable"}"#.to_vec();
        full.resize(8192, b' ');
        DiscoverySourceIdentityInput::from_reader(full.as_slice()).unwrap();
        full.push(b' ');
        assert_eq!(
            DiscoverySourceIdentityInput::from_reader(full.as_slice()).unwrap_err(),
            NativeContentError::InvalidInput
        );
        struct Counting {
            read: usize,
        }
        impl Read for Counting {
            fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
                bytes.fill(b' ');
                self.read += bytes.len();
                Ok(bytes.len())
            }
        }
        let mut input = Counting { read: 0 };
        assert_eq!(
            DiscoverySourceIdentityInput::from_reader(&mut input).unwrap_err(),
            NativeContentError::InvalidInput
        );
        assert_eq!(input.read, 8193);
        struct FailedRead;
        impl Read for FailedRead {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("synthetic private input error"))
            }
        }
        assert_eq!(
            DiscoverySourceIdentityInput::from_reader(FailedRead).unwrap_err(),
            NativeContentError::InvalidInput
        );
    }
}
