//! Complete supplied documents, separate from canonical pages and stopped HTTP effects.
mod backend;
mod codec;
#[cfg(test)]
mod transaction_tests;
use super::*;
use crate::{
    adapters::sources::opds::{Opds12DocumentKind, Opds12Observation, OpdsNavigationState},
    persistence::acquisitions::{SourceRuntime, SourceUri},
};
use zeroize::Zeroizing;

const PART_BYTES: usize = 4096;
const MAX_DOCUMENT_BYTES: usize = 4 * 1024 * 1024;

/// Complete original supplied XML and its supplied resolution base. No HTTP claim.
pub struct Opds12DocumentInput {
    configuration: Opds12SourceConfigurationRef,
    document: SourceUri,
    bytes: Zeroizing<Vec<u8>>,
}
impl Opds12DocumentInput {
    /// # Errors
    /// Refuses empty or larger-than-4MiB input and out-of-domain configuration revisions.
    /// The exact pinned configuration's eight parser ceilings are checked by the owner.
    pub fn new(
        configuration: Opds12SourceConfigurationRef,
        document: SourceUri,
        bytes: Vec<u8>,
    ) -> Result<Self, AcquisitionError> {
        let bytes = Zeroizing::new(bytes);
        if bytes.is_empty() || bytes.len() > MAX_DOCUMENT_BYTES {
            return Err(AcquisitionError::InvalidOpds12Document);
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
pub struct Opds12DocumentRef {
    pub source: DiscoverySourceId,
    pub revision: NonZeroU64,
}
/// This interface acknowledges supplied input only; it cannot claim HTTP completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12DocumentOrigin {
    Supplied,
}
/// Key-independent custody metadata. Counts do not imply canonical selection or capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12DocumentRecord {
    pub reference: Opds12DocumentRef,
    pub configuration: Opds12SourceConfigurationRef,
    pub origin: Opds12DocumentOrigin,
    pub byte_count: u32,
    pub kind: Opds12DocumentKind,
    pub entries: u16,
    pub continuation: OpdsNavigationState,
    pub recorded_at: i64,
    pub current: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12DocumentSaved {
    pub document: Opds12DocumentRecord,
    pub replayed: bool,
}
/// Explicit private original bytes plus the complete bounded decoded observation.
/// Decoded XML strings do not provide a guaranteed memory-erasure contract.
pub struct ResolvedOpds12Document {
    pub record: Opds12DocumentRecord,
    document: SourceUri,
    bytes: Zeroizing<Vec<u8>>,
    observation: Opds12Observation,
}
impl ResolvedOpds12Document {
    #[must_use]
    pub fn private_bytes(&self) -> &[u8] {
        &self.bytes
    }
    #[must_use]
    pub fn document(&self) -> &SourceUri {
        &self.document
    }
    #[must_use]
    pub fn observation(&self) -> &Opds12Observation {
        &self.observation
    }
}
macro_rules! redacted { ($($name:ty),+) => {$ (impl fmt::Debug for $name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(concat!(stringify!($name), "([REDACTED])"))
    }
})+}; }
redacted!(Opds12DocumentInput, ResolvedOpds12Document);

pub(in crate::persistence) enum DocumentOperation {
    Record {
        scope: Scope,
        expected: u64,
        input: Opds12DocumentInput,
    },
    Inspect {
        scope: Scope,
        reference: Opds12DocumentRef,
    },
    Head {
        scope: Scope,
        source: DiscoverySourceId,
    },
    Resolve {
        scope: Scope,
        reference: Opds12DocumentRef,
    },
}
impl DocumentOperation {
    pub(in crate::persistence) fn scope(&self) -> Scope {
        match self {
            Self::Record { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Head { scope, .. }
            | Self::Resolve { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum DocumentOutcome {
    Saved(Opds12DocumentSaved),
    Record(Option<Opds12DocumentRecord>),
    Resolved(Option<Box<ResolvedOpds12Document>>),
}
fn validate_revision(value: u64) -> Result<(), AcquisitionError> {
    if value == 0 || value > i64::MAX as u64 {
        return Err(AcquisitionError::InvalidOpds12Document);
    }
    Ok(())
}
fn validate_expected(value: u64) -> Result<(), AcquisitionError> {
    if value >= i64::MAX as u64 {
        return Err(AcquisitionError::InvalidOpds12Document);
    }
    Ok(())
}
impl StoreClient {
    async fn opds12_document(
        &self,
        op: DocumentOperation,
    ) -> Result<DocumentOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Opds12Document(
                op,
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds12Document(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Retains a complete supplied document on its stable source and exact typed configuration.
    /// No HTTP receipt, canonical page, source run, charge or job is created.
    /// # Errors
    /// Requires current scope/grants, original key, exact retry input, all pinned parser
    /// ceilings and complete native companions. Later configuration heads never retarget it.
    pub async fn record_supplied_opds12_document(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        expected_revision: u64,
        input: Opds12DocumentInput,
    ) -> Result<Opds12DocumentSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_expected(expected_revision).map_err(RequestError::Operation)?;
        match self
            .opds12_document(DocumentOperation::Record {
                scope,
                expected: expected_revision,
                input,
            })
            .await?
        {
            DocumentOutcome::Saved(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies complete native custody metadata without opening the original key or XML.
    /// # Errors
    /// Requires current scoped grants and consistent native positions/companions.
    pub async fn inspect_opds12_document(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds12DocumentRef,
    ) -> Result<Option<Opds12DocumentRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_revision(reference.revision.get()).map_err(RequestError::Operation)?;
        match self
            .opds12_document(DocumentOperation::Inspect { scope, reference })
            .await?
        {
            DocumentOutcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the current complete supplied-observation position, not the declared input head.
    /// # Errors
    /// Requires current scoped grants and consistent native metadata; no key is opened.
    pub async fn inspect_opds12_document_head(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
    ) -> Result<Option<Opds12DocumentRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_document(DocumentOperation::Head { scope, source })
            .await?
        {
            DocumentOutcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Explicitly reconstructs every original private byte and decodes under its pinned limits.
    /// # Errors
    /// Requires current scoped grants, compatible original key and complete matching material.
    pub async fn resolve_opds12_document(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds12DocumentRef,
    ) -> Result<Option<ResolvedOpds12Document>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_revision(reference.revision.get()).map_err(RequestError::Operation)?;
        match self
            .opds12_document(DocumentOperation::Resolve { scope, reference })
            .await?
        {
            DocumentOutcome::Resolved(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: DocumentOperation,
) -> Result<DocumentOutcome, AcquisitionError> {
    backend::apply(c, runtime, op).await
}

// Internal composition retains the original document owner and caller-held transaction.
pub(in crate::persistence) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: Opds12DocumentRef,
) -> Result<Option<Opds12DocumentRecord>, AcquisitionError> {
    backend::metadata(c, scope, reference).await
}
pub(in crate::persistence) async fn resolve(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: Opds12DocumentRef,
) -> Result<Option<ResolvedOpds12Document>, AcquisitionError> {
    backend::resolve(c, runtime, scope, reference).await
}
