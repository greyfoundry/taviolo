use super::{NativeContentError, owned, read_bounded_operator_document};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            DiscoveryCycleId, DiscoveryEligibility, DiscoveryItemKey, DiscoveryPageEnd,
            DiscoveryPageInput, DiscoveryPageItemInput, DiscoveryPageKey, DiscoveryPageRecord,
            DiscoveryPageRef, DiscoveryPageSaved,
        },
        local_authority::ProvisionedScope,
    },
};
use std::{collections::BTreeSet, io::Read};

/// Exact noncredential page observations for trusted offline composition.
/// Retry/item keys remain private and redacted in Debug.
#[derive(Debug)]
pub struct DiscoveryPageObservationInput {
    key: DiscoveryPageKey,
    items: Vec<DiscoveryPageItemInput>,
}
impl DiscoveryPageObservationInput {
    /// Reads strict piped JSON bounded to 65536 raw bytes and 256 unique items.
    ///
    /// # Errors
    /// Refuses invalid input, including unknown/duplicate fields and SDK key bounds.
    /// Returned errors omit private values.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum Eligibility {
            Undetermined,
            Eligible,
            Ineligible,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Item {
            item: String,
            eligibility: Eligibility,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            key: String,
            items: Vec<Item>,
        }
        let document: Document = read_bounded_operator_document::<_, 65536>(reader)?;
        if document.items.len() > 256 {
            return Err(NativeContentError::InvalidInput);
        }
        let key =
            DiscoveryPageKey::parse(&document.key).map_err(|_| NativeContentError::InvalidInput)?;
        let mut unique = BTreeSet::new();
        let mut items = Vec::with_capacity(document.items.len());
        for value in &document.items {
            if !unique.insert(&value.item) {
                return Err(NativeContentError::InvalidInput);
            }
            items.push(DiscoveryPageItemInput {
                item: DiscoveryItemKey::parse(&value.item)
                    .map_err(|_| NativeContentError::InvalidInput)?,
                eligibility: match value.eligibility {
                    Eligibility::Undetermined => DiscoveryEligibility::Undetermined,
                    Eligibility::Eligible => DiscoveryEligibility::Eligible,
                    Eligibility::Ineligible => DiscoveryEligibility::Ineligible,
                },
            });
        }
        Ok(Self { key, items })
    }
    /// Combines validated observations with caller context for the existing SDK.
    /// The SDK still validates predecessor/time, scope and authoritative page rules.
    pub fn into_request(
        self,
        cycle: DiscoveryCycleId,
        expected_previous: u64,
        observed_at: i64,
        end: DiscoveryPageEnd,
    ) -> DiscoveryPageInput {
        DiscoveryPageInput {
            cycle,
            key: self.key,
            expected_previous,
            observed_at,
            end,
            items: self.items,
        }
    }
}
/// Saves/replays one complete observation tuple without creating or charging work.
///
/// # Errors
/// Requires current grants, a pinned source, exact SDK rules and acknowledged close.
pub fn record_discovery_page(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    input: DiscoveryPageInput,
) -> Result<DiscoveryPageSaved, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().record_discovery_page(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Reads one exact historical page with current original-charge metadata.
///
/// # Errors
/// Requires current grants, valid local metadata and acknowledged close.
pub fn inspect_discovery_page(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: DiscoveryPageRef,
) -> Result<Option<DiscoveryPageRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_discovery_page(
                scope.principal,
                scope.library,
                true,
                reference,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Reads the complete local head without creating or advancing a receipt.
///
/// # Errors
/// Requires current grants, consistent metadata and acknowledged close.
pub fn inspect_discovery_page_head(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    cycle: DiscoveryCycleId,
) -> Result<Option<DiscoveryPageRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_discovery_page_head(
                scope.principal,
                scope.library,
                true,
                cycle,
            ))
            .map_err(NativeContentError::Request)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_observation_input_enforces_both_item_count_and_complete_raw_document_bounds() {
        let items: Vec<_>=(0..256).map(|index|serde_json::json!({"item":format!("{index:064}"),"eligibility":"undetermined"})).collect();
        let key = "p".repeat(64);
        let mut document =
            serde_json::to_vec(&serde_json::json!({"key":key,"items":items})).unwrap();
        assert!(document.len() < 65536);
        document.resize(65536, b' ');
        let parsed = DiscoveryPageObservationInput::from_reader(document.as_slice()).unwrap();
        assert_eq!(parsed.items.len(), 256);
        assert_eq!(parsed.key, DiscoveryPageKey::parse(&key).unwrap());
        assert_eq!(
            parsed.items[255].item,
            DiscoveryItemKey::parse(&format!("{:064}", 255)).unwrap()
        );
        assert_eq!(
            parsed.items[255].eligibility,
            DiscoveryEligibility::Undetermined
        );
        document.push(b' ');
        assert_eq!(
            DiscoveryPageObservationInput::from_reader(document.as_slice()).unwrap_err(),
            NativeContentError::InvalidInput
        );
        let excess: Vec<_> = (0..257)
            .map(
                |index| serde_json::json!({"item":format!("{index:064}"),"eligibility":"eligible"}),
            )
            .collect();
        let document =
            serde_json::to_vec(&serde_json::json!({"key":"page","items":excess})).unwrap();
        assert_eq!(
            DiscoveryPageObservationInput::from_reader(document.as_slice()).unwrap_err(),
            NativeContentError::InvalidInput
        );
        let empty =
            DiscoveryPageObservationInput::from_reader(br#"{"key":"empty","items":[]}"#.as_slice())
                .unwrap();
        assert!(empty.items.is_empty());
    }
    #[test]
    fn page_observation_document_requires_exact_unique_sdk_keys_and_strict_private_shape() {
        for bytes in [b"".as_slice(),b"\xff",br#"[]"#,br#"{"key":"page"}"#,br#"{"key":"page","items":null}"#,
            br#"{"key":"page","key":"other","items":[]}"#,br#"{"key":"page","items":[],"token":"wrong"}"#,
            br#"{"key":"page","items":[]} {}"#,br#"{"key":"","items":[]}"#,
            br#"{"key":"page","items":[{"item":"one","eligibility":"Eligible"}]}"#,
            br#"{"key":"page","items":[{"item":"one"}]}"#,
            br#"{"key":"page","items":[{"item":"one","eligibility":"eligible","extra":0}]}"#,
            br#"{"key":"page","items":[{"item":"one","item":"two","eligibility":"eligible"}]}"#,
            br#"{"key":"page","items":[{"item":"one","eligibility":"eligible","eligibility":"ineligible"}]}"#,
            br#"{"key":"page","items":[{"item":"one","eligibility":"eligible"},{"item":"one","eligibility":"ineligible"}]}"#] {
            assert_eq!(DiscoveryPageObservationInput::from_reader(bytes).unwrap_err(),NativeContentError::InvalidInput);
        }
        for (key, item) in [
            ("x".repeat(65), "one".to_owned()),
            ("page".to_owned(), "x".repeat(65)),
            ("page".to_owned(), "é".to_owned()),
        ] {
            let document = serde_json::to_vec(
                &serde_json::json!({"key":key,"items":[{"item":item,"eligibility":"eligible"}]}),
            )
            .unwrap();
            assert_eq!(
                DiscoveryPageObservationInput::from_reader(document.as_slice()).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
        let parsed=DiscoveryPageObservationInput::from_reader(br#"{"key":"private-page","items":[{"item":"private-item","eligibility":"ineligible"}]}"#.as_slice()).unwrap();
        let debug = format!("{parsed:?}");
        assert!(!debug.contains("private-page") && !debug.contains("private-item"));
        assert_eq!(parsed.key, DiscoveryPageKey::parse("private-page").unwrap());
        assert_eq!(
            parsed.items[0].item,
            DiscoveryItemKey::parse("private-item").unwrap()
        );
        assert_eq!(
            parsed.items[0].eligibility,
            DiscoveryEligibility::Ineligible
        );
    }
}
