//! Complete supplied catalogs, separate from canonical pages and stopped HTTP effects.
mod backend;
mod codec;
#[cfg(test)]
mod transaction_tests;
use super::*;
use crate::{
    adapters::sources::opds::{OpdsCatalog, OpdsNavigationState},
    persistence::acquisitions::{SourceRuntime, SourceUri},
};
use zeroize::Zeroizing;

const PART_BYTES: usize = 4096;
const MAX_CATALOG_BYTES: usize = 4 * 1024 * 1024;

/// Complete original supplied JSON and its supplied resolution base. No HTTP claim.
pub struct Opds2CatalogInput {
    configuration: Opds2SourceConfigurationRef,
    document: SourceUri,
    bytes: Zeroizing<Vec<u8>>,
}
impl Opds2CatalogInput {
    /// # Errors
    /// Refuses empty or larger-than-4MiB input and out-of-domain configuration revisions.
    /// The exact pinned configuration's six parser ceilings are checked by the owner.
    pub fn new(
        configuration: Opds2SourceConfigurationRef,
        document: SourceUri,
        bytes: Vec<u8>,
    ) -> Result<Self, AcquisitionError> {
        let bytes = Zeroizing::new(bytes);
        if bytes.is_empty() || bytes.len() > MAX_CATALOG_BYTES {
            return Err(AcquisitionError::InvalidOpds2Catalog);
        }
        validate_revision(configuration.revision.get())?;
        Ok(Self {
            configuration,
            document,
            bytes,
        })
    }
}
/// Native source observation position, neither a canonical page nor an effect grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2CatalogRef {
    pub source: DiscoverySourceId,
    pub revision: NonZeroU64,
}
/// This interface acknowledges supplied input only; it cannot claim HTTP completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds2CatalogOrigin {
    Supplied,
}
/// Key-independent custody metadata. Counts do not imply canonical selection or capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2CatalogRecord {
    pub reference: Opds2CatalogRef,
    pub configuration: Opds2SourceConfigurationRef,
    pub origin: Opds2CatalogOrigin,
    pub byte_count: u32,
    pub root_publications: u16,
    pub publications: u16,
    pub groups: u8,
    pub continuation: OpdsNavigationState,
    pub recorded_at: i64,
    pub current: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2CatalogSaved {
    pub catalog: Opds2CatalogRecord,
    pub replayed: bool,
}
/// Explicit private original bytes plus the complete bounded decoded observation.
/// Decoded JSON strings do not provide a guaranteed memory-erasure contract.
pub struct ResolvedOpds2Catalog {
    pub record: Opds2CatalogRecord,
    document: SourceUri,
    bytes: Zeroizing<Vec<u8>>,
    catalog: OpdsCatalog,
}
impl ResolvedOpds2Catalog {
    #[must_use]
    pub fn private_bytes(&self) -> &[u8] {
        &self.bytes
    }
    #[must_use]
    pub fn document(&self) -> &SourceUri {
        &self.document
    }
    #[must_use]
    pub fn catalog(&self) -> &OpdsCatalog {
        &self.catalog
    }
}
macro_rules! redacted { ($($name:ty),+) => {$ (impl fmt::Debug for $name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(concat!(stringify!($name), "([REDACTED])"))
    }
})+}; }
redacted!(Opds2CatalogInput, ResolvedOpds2Catalog);

pub(in crate::persistence) enum CatalogOperation {
    Record {
        scope: Scope,
        expected: u64,
        input: Opds2CatalogInput,
    },
    Inspect {
        scope: Scope,
        reference: Opds2CatalogRef,
    },
    Head {
        scope: Scope,
        source: DiscoverySourceId,
    },
    Resolve {
        scope: Scope,
        reference: Opds2CatalogRef,
    },
}
impl CatalogOperation {
    pub(in crate::persistence) fn scope(&self) -> Scope {
        match self {
            Self::Record { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Head { scope, .. }
            | Self::Resolve { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum CatalogOutcome {
    Saved(Opds2CatalogSaved),
    Record(Option<Opds2CatalogRecord>),
    Resolved(Option<Box<ResolvedOpds2Catalog>>),
}
fn validate_revision(value: u64) -> Result<(), AcquisitionError> {
    if value == 0 || value > i64::MAX as u64 {
        return Err(AcquisitionError::InvalidOpds2Catalog);
    }
    Ok(())
}
fn validate_expected(value: u64) -> Result<(), AcquisitionError> {
    if value >= i64::MAX as u64 {
        return Err(AcquisitionError::InvalidOpds2Catalog);
    }
    Ok(())
}
impl StoreClient {
    async fn opds2_catalog(
        &self,
        op: CatalogOperation,
    ) -> Result<CatalogOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Opds2Catalog(
                op,
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds2Catalog(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Retains a complete supplied catalog on its stable source and exact typed configuration.
    /// No HTTP receipt, canonical page, source run, charge or job is created.
    /// # Errors
    /// Requires current scope/grants, original key, exact retry input, all pinned parser
    /// ceilings and complete native companions. Later configuration heads never retarget it.
    pub async fn record_supplied_opds2_catalog(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        expected_revision: u64,
        input: Opds2CatalogInput,
    ) -> Result<Opds2CatalogSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_expected(expected_revision).map_err(RequestError::Operation)?;
        match self
            .opds2_catalog(CatalogOperation::Record {
                scope,
                expected: expected_revision,
                input,
            })
            .await?
        {
            CatalogOutcome::Saved(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies complete native custody metadata without opening the original key or JSON.
    /// # Errors
    /// Requires current scoped grants and consistent native positions/companions.
    pub async fn inspect_opds2_catalog(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds2CatalogRef,
    ) -> Result<Option<Opds2CatalogRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_revision(reference.revision.get()).map_err(RequestError::Operation)?;
        match self
            .opds2_catalog(CatalogOperation::Inspect { scope, reference })
            .await?
        {
            CatalogOutcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the current complete supplied-observation position, not the declared input head.
    /// # Errors
    /// Requires current scoped grants and consistent native metadata; no key is opened.
    pub async fn inspect_opds2_catalog_head(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
    ) -> Result<Option<Opds2CatalogRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_catalog(CatalogOperation::Head { scope, source })
            .await?
        {
            CatalogOutcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Explicitly reconstructs every original private byte and decodes under its pinned limits.
    /// # Errors
    /// Requires current scoped grants, compatible original key and complete matching material.
    pub async fn resolve_opds2_catalog(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds2CatalogRef,
    ) -> Result<Option<ResolvedOpds2Catalog>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_revision(reference.revision.get()).map_err(RequestError::Operation)?;
        match self
            .opds2_catalog(CatalogOperation::Resolve { scope, reference })
            .await?
        {
            CatalogOutcome::Resolved(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: CatalogOperation,
) -> Result<CatalogOutcome, AcquisitionError> {
    backend::apply(c, runtime, op).await
}
pub(in crate::persistence) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: Opds2CatalogRef,
) -> Result<Option<Opds2CatalogRecord>, AcquisitionError> {
    backend::metadata(c, scope, reference).await
}
pub(in crate::persistence) async fn resolve(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: Opds2CatalogRef,
) -> Result<Option<ResolvedOpds2Catalog>, AcquisitionError> {
    backend::resolve(c, runtime, scope, reference).await
}
