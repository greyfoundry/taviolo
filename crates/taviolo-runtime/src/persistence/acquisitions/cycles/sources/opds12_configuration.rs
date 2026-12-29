//! Versioned declared OPDS1.2 inputs, separate from source identity and run permission.
mod backend;
#[cfg(test)]
mod transaction_tests;
use super::*;
use crate::{
    adapters::sources::opds::Opds12Limits,
    persistence::acquisitions::{SourceRuntime, SourceUri},
};

/// Desired initial input for future explicit runs; no network/job effect is started.
pub struct Opds12SourceConfigurationInput {
    pub document: SourceUri,
    pub limits: Opds12Limits,
}
impl fmt::Debug for Opds12SourceConfigurationInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Opds12SourceConfigurationInput([REDACTED])")
    }
}
/// Native immutable position, not a source address, credential or effect capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12SourceConfigurationRef {
    pub source: DiscoverySourceId,
    pub revision: NonZeroU64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12SourceConfigurationRecord {
    pub reference: Opds12SourceConfigurationRef,
    pub limits: Opds12Limits,
    pub recorded_at: i64,
    pub current: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12SourceConfigurationSaved {
    pub configuration: Opds12SourceConfigurationRecord,
    pub replayed: bool,
}
/// Original private input for trusted composition; it grants no future effect.
pub struct ResolvedOpds12SourceConfiguration {
    pub configuration: Opds12SourceConfigurationRecord,
    pub document: SourceUri,
}
impl fmt::Debug for ResolvedOpds12SourceConfiguration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResolvedOpds12SourceConfiguration([REDACTED])")
    }
}
pub(in crate::persistence) enum Opds12Operation {
    Revise {
        scope: Scope,
        source: DiscoverySourceId,
        expected: u64,
        input: Box<Opds12SourceConfigurationInput>,
    },
    Inspect {
        scope: Scope,
        reference: Opds12SourceConfigurationRef,
    },
    Head {
        scope: Scope,
        source: DiscoverySourceId,
    },
    Resolve {
        scope: Scope,
        reference: Opds12SourceConfigurationRef,
    },
}
impl Opds12Operation {
    pub(in crate::persistence) fn scope(&self) -> Scope {
        match self {
            Self::Revise { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Head { scope, .. }
            | Self::Resolve { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum Opds12Outcome {
    Saved(Opds12SourceConfigurationSaved),
    Record(Option<Opds12SourceConfigurationRecord>),
    Resolved(Option<ResolvedOpds12SourceConfiguration>),
}
impl StoreClient {
    async fn opds12_configuration(
        &self,
        op: Opds12Operation,
    ) -> Result<Opds12Outcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(
                CycleOperation::Opds12Configuration(op),
            ))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds12Configuration(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Appends an immutable declared OPDS1.2 input; an exact predecessor/body retry recovers its original revision.
    /// # Errors
    /// Requires current source scope/grants, bounded input and compatible original key.
    pub async fn revise_opds12_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
        expected_revision: u64,
        input: Opds12SourceConfigurationInput,
    ) -> Result<Opds12SourceConfigurationSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_expected(expected_revision).map_err(RequestError::Operation)?;
        backend::validate(&input).map_err(RequestError::Operation)?;
        match self
            .opds12_configuration(Opds12Operation::Revise {
                scope,
                source,
                expected: expected_revision,
                input: Box::new(input),
            })
            .await?
        {
            Opds12Outcome::Saved(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies original configuration metadata without reading a private body or key.
    /// # Errors
    /// Requires current scoped source grants and a positive native revision.
    pub async fn inspect_opds12_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds12SourceConfigurationRef,
    ) -> Result<Option<Opds12SourceConfigurationRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .opds12_configuration(Opds12Operation::Inspect { scope, reference })
            .await?
        {
            Opds12Outcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies current declared metadata; it is no effect permission or active-job retarget.
    /// # Errors
    /// Requires current source scope/grants and consistent native history.
    pub async fn inspect_opds12_source_configuration_head(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
    ) -> Result<Option<Opds12SourceConfigurationRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_configuration(Opds12Operation::Head { scope, source })
            .await?
        {
            Opds12Outcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Resolves an exact original private input without starting a request.
    /// # Errors
    /// Requires current source scope/grants, original key and compatible complete stored input.
    pub async fn resolve_opds12_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds12SourceConfigurationRef,
    ) -> Result<Option<ResolvedOpds12SourceConfiguration>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .opds12_configuration(Opds12Operation::Resolve { scope, reference })
            .await?
        {
            Opds12Outcome::Resolved(v) => Ok(v),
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
fn validate_reference(reference: Opds12SourceConfigurationRef) -> Result<(), AcquisitionError> {
    if reference.revision.get() > i64::MAX as u64 {
        return Err(AcquisitionError::InvalidSourceConfiguration);
    }
    Ok(())
}
pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds12Operation,
) -> Result<Opds12Outcome, AcquisitionError> {
    backend::apply(c, runtime, op).await
}

pub(in crate::persistence) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: Opds12SourceConfigurationRef,
) -> Result<Option<Opds12SourceConfigurationRecord>, AcquisitionError> {
    backend::metadata(c, scope, reference).await
}
