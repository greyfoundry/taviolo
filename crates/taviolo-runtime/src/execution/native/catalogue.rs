//! Exact catalogue metadata through the existing acknowledged native owner.
use super::NativeContentError;
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::DiscoverySourceId,
        catalogue::{
            CatalogueError, ContentItemId, ContentItemRecord, SourceItemIdentifier,
            SourceItemIdentityId, SourceItemIdentityRecord, SourceItemLookup,
        },
        local_authority::ProvisionedScope,
        store::{RequestError, StoreOwner},
    },
};
use std::fmt;

/// Keeps native startup/closure separate from the original catalogue request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeCatalogueError {
    Native(NativeContentError),
    Request(RequestError<CatalogueError>),
}
impl fmt::Display for NativeCatalogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native(error) => error.fmt(f),
            Self::Request(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for NativeCatalogueError {}

fn request<T>(
    config: &BootstrapConfig,
    operation: impl FnOnce(
        &StoreOwner,
        &tokio::runtime::Runtime,
    ) -> Result<T, RequestError<CatalogueError>>,
) -> Result<T, NativeCatalogueError> {
    // Keep the request result nested until the existing owner acknowledges close.
    super::owned(config, |owner, runtime| Ok(operation(owner, runtime)))
        .map_err(NativeCatalogueError::Native)?
        .map_err(NativeCatalogueError::Request)
}

/// Finds an exact own-scope provider identity and its optional source provenance.
/// A canonical identity found through another source does not imply observation
/// by that source. Returned identifiers remain private trusted Rust metadata;
/// callers must select an appropriate projection for wire output or diagnostics.
///
/// # Errors
/// Preserves current catalogue SDK scope/grants and typed request errors after
/// acknowledged native closure. Native startup/close failures remain separate.
pub fn find_catalogue_source_item(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
    identifier: &SourceItemIdentifier,
) -> Result<Option<SourceItemLookup>, NativeCatalogueError> {
    request(config, |owner, runtime| {
        runtime.block_on(owner.client().find_source_item(
            scope.principal,
            scope.library,
            true,
            source,
            identifier,
        ))
    })
}

/// Reads one exact own-scope logical item independently of bytes or jobs.
///
/// # Errors
/// Requires current catalogue SDK grants and acknowledged native closure.
/// Missing/foreign items remain `None`; request and native errors stay distinct.
pub fn inspect_catalogue_item(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    id: ContentItemId,
) -> Result<Option<ContentItemRecord>, NativeCatalogueError> {
    request(config, |owner, runtime| {
        runtime.block_on(owner.client().inspect_content_item(
            scope.principal,
            scope.library,
            true,
            id,
        ))
    })
}

/// Reads one exact own-scope provider identity through the native owner.
/// The record retains its redacted Debug and explicit private identifier getter;
/// this trusted Rust result is not a serialized public API projection.
///
/// # Errors
/// Preserves current catalogue SDK grants, optional missing/foreign observations
/// and typed request errors after acknowledged closure.
pub fn inspect_catalogue_source_identity(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    id: SourceItemIdentityId,
) -> Result<Option<SourceItemIdentityRecord>, NativeCatalogueError> {
    request(config, |owner, runtime| {
        runtime.block_on(owner.client().inspect_source_item_identity(
            scope.principal,
            scope.library,
            true,
            id,
        ))
    })
}
