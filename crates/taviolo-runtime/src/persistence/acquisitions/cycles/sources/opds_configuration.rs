//! Versioned declared OPDS2 inputs, separate from source identity and run permission.
mod backend;
#[cfg(test)]
mod transaction_tests;
use super::*;
use crate::{
    adapters::sources::opds::OpdsLimits,
    persistence::acquisitions::{SourceRuntime, SourceUri},
};

/// Desired initial input for future explicit runs; no network/job effect is started.
pub struct Opds2SourceConfigurationInput {
    pub document: SourceUri,
    pub limits: OpdsLimits,
}
impl fmt::Debug for Opds2SourceConfigurationInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Opds2SourceConfigurationInput([REDACTED])")
    }
}
/// Native immutable position, not a source address, credential or effect capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2SourceConfigurationRef {
    pub source: DiscoverySourceId,
    pub revision: NonZeroU64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2SourceConfigurationRecord {
    pub reference: Opds2SourceConfigurationRef,
    pub limits: OpdsLimits,
    pub recorded_at: i64,
    pub current: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2SourceConfigurationSaved {
    pub configuration: Opds2SourceConfigurationRecord,
    pub replayed: bool,
}
/// Original private input for trusted composition; it grants no future effect.
pub struct ResolvedOpds2SourceConfiguration {
    pub configuration: Opds2SourceConfigurationRecord,
    pub document: SourceUri,
}
impl fmt::Debug for ResolvedOpds2SourceConfiguration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResolvedOpds2SourceConfiguration([REDACTED])")
    }
}
pub(in crate::persistence) enum Opds2Operation {
    Revise {
        scope: Scope,
        source: DiscoverySourceId,
        expected: u64,
        input: Box<Opds2SourceConfigurationInput>,
    },
    Inspect {
        scope: Scope,
        reference: Opds2SourceConfigurationRef,
    },
    Head {
        scope: Scope,
        source: DiscoverySourceId,
    },
    Resolve {
        scope: Scope,
        reference: Opds2SourceConfigurationRef,
    },
}
impl Opds2Operation {
    pub(in crate::persistence) fn scope(&self) -> Scope {
        match self {
            Self::Revise { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Head { scope, .. }
            | Self::Resolve { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum Opds2Outcome {
    Saved(Opds2SourceConfigurationSaved),
    Record(Option<Opds2SourceConfigurationRecord>),
    Resolved(Option<ResolvedOpds2SourceConfiguration>),
}
impl StoreClient {
    async fn opds2_configuration(
        &self,
        op: Opds2Operation,
    ) -> Result<Opds2Outcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(
                CycleOperation::Opds2Configuration(op),
            ))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds2Configuration(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Appends an immutable declared OPDS2 input; an exact predecessor/body retry recovers its original revision.
    /// # Errors
    /// Requires current source scope/grants, bounded input and compatible original key.
    pub async fn revise_opds2_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
        expected_revision: u64,
        input: Opds2SourceConfigurationInput,
    ) -> Result<Opds2SourceConfigurationSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_expected(expected_revision).map_err(RequestError::Operation)?;
        backend::validate(&input).map_err(RequestError::Operation)?;
        match self
            .opds2_configuration(Opds2Operation::Revise {
                scope,
                source,
                expected: expected_revision,
                input: Box::new(input),
            })
            .await?
        {
            Opds2Outcome::Saved(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies original configuration metadata without reading a private body or key.
    /// # Errors
    /// Requires current scoped source grants and a positive native revision.
    pub async fn inspect_opds2_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds2SourceConfigurationRef,
    ) -> Result<Option<Opds2SourceConfigurationRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .opds2_configuration(Opds2Operation::Inspect { scope, reference })
            .await?
        {
            Opds2Outcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies current declared metadata; it is no effect permission or active-job retarget.
    /// # Errors
    /// Requires current source scope/grants and consistent native history.
    pub async fn inspect_opds2_source_configuration_head(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
    ) -> Result<Option<Opds2SourceConfigurationRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds2_configuration(Opds2Operation::Head { scope, source })
            .await?
        {
            Opds2Outcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Resolves an exact original private input without starting a request.
    /// # Errors
    /// Requires current source scope/grants, original key and compatible complete stored input.
    pub async fn resolve_opds2_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds2SourceConfigurationRef,
    ) -> Result<Option<ResolvedOpds2SourceConfiguration>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .opds2_configuration(Opds2Operation::Resolve { scope, reference })
            .await?
        {
            Opds2Outcome::Resolved(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
fn validate_expected(expected: u64) -> Result<(), AcquisitionError> {
    if expected >= i64::MAX as u64 {
        return Err(AcquisitionError::InvalidSourceConfiguration);
    }
    Ok(())
}
fn validate_reference(reference: Opds2SourceConfigurationRef) -> Result<(), AcquisitionError> {
    if reference.revision.get() > i64::MAX as u64 {
        return Err(AcquisitionError::InvalidSourceConfiguration);
    }
    Ok(())
}
pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds2Operation,
) -> Result<Opds2Outcome, AcquisitionError> {
    backend::apply(c, runtime, op).await
}
pub(super) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: Opds2SourceConfigurationRef,
) -> Result<Option<Opds2SourceConfigurationRecord>, AcquisitionError> {
    backend::metadata(c, scope, reference).await
}
