//! Metadata-only draft catalogue responses after acknowledged native closure.
use super::{
    NativeCatalogueError, NativeContentError, find_catalogue_source_item, inspect_catalogue_item,
    inspect_catalogue_source_identity,
};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::DiscoverySourceId,
        catalogue::{
            ContentItemId, ContentItemRecord, SourceItemIdentifier, SourceItemIdentityId,
            SourceItemIdentityRecord,
        },
        local_authority::ProvisionedScope,
    },
};
use taviolo_api::v1::catalogue::{
    CatalogueItem, CatalogueItemObservation, CatalogueSourceIdentity,
    CatalogueSourceIdentityObservation, CatalogueSourceLookupObservation,
    CatalogueSourceProvenance,
};

fn output<T: serde::Serialize>(value: Option<T>) -> Result<Option<String>, NativeCatalogueError> {
    value
        .map(|value| serde_json::to_string(&value))
        .transpose()
        .map_err(|_| NativeCatalogueError::Native(NativeContentError::Output))
}

fn item(record: ContentItemRecord) -> CatalogueItem {
    CatalogueItem {
        id: record.id.get().to_string(),
        registered_at_unix_seconds: record.registered_at.to_string(),
    }
}

fn identity(record: SourceItemIdentityRecord) -> CatalogueSourceIdentity {
    CatalogueSourceIdentity {
        id: record.id.get().to_string(),
        item_id: record.item.get().to_string(),
        registered_at_unix_seconds: record.registered_at.to_string(),
    }
}

/// Reads one own-scope logical item and emits only draft v1 registration metadata
/// after the existing native reader acknowledges owner closure.
///
/// # Errors
/// Preserves current native/catalogue errors; serialization uses a fixed output
/// category. Missing or foreign items remain `None`.
pub fn inspect_catalogue_item_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    id: ContentItemId,
) -> Result<Option<String>, NativeCatalogueError> {
    output(
        inspect_catalogue_item(config, scope, id)?.map(|record| CatalogueItemObservation {
            api_major: 1,
            item: item(record),
        }),
    )
}

/// Reads own-scope local identity linkage after acknowledged closure. The JSON
/// omits private provider namespace/identifier and principal/library inventory.
///
/// # Errors
/// Preserves current native/catalogue errors and optional missing/foreign results.
/// Serialization uses the existing fixed output category.
pub fn inspect_catalogue_source_identity_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    id: SourceItemIdentityId,
) -> Result<Option<String>, NativeCatalogueError> {
    output(
        inspect_catalogue_source_identity(config, scope, id)?.map(|record| {
            CatalogueSourceIdentityObservation {
                api_major: 1,
                identity: identity(record),
            }
        }),
    )
}

/// Finds an exact own-scope identity and emits its metadata-only draft response
/// after acknowledged closure. Source provenance is explicit and remains null
/// when a canonical identity was registered only through another source.
///
/// # Errors
/// Preserves the original native/catalogue request errors; serialization uses a
/// fixed output category. No partial JSON or missing-record fabrication occurs.
pub fn find_catalogue_source_item_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
    identifier: &SourceItemIdentifier,
) -> Result<Option<String>, NativeCatalogueError> {
    output(
        find_catalogue_source_item(config, scope, source, identifier)?.map(|record| {
            CatalogueSourceLookupObservation {
                api_major: 1,
                item: item(record.item),
                identity: identity(record.identity),
                provenance: record.provenance.map(|record| CatalogueSourceProvenance {
                    source_id: record.source.get().to_string(),
                    identity_id: record.identity.get().to_string(),
                    registered_at_unix_seconds: record.registered_at.to_string(),
                }),
            }
        }),
    )
}
