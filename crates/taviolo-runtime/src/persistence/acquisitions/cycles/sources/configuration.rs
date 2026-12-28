//! Versioned declared feed inputs, separate from source identity and run permission.
mod backend;
#[cfg(test)]
mod transaction_tests;
use super::*;
use crate::{
    adapters::sources::feeds::FeedLimits,
    persistence::acquisitions::{SourceRuntime, SourceUri},
};

/// Desired initial input for future explicit runs; no network/job effect is started.
pub struct FeedSourceConfigurationInput {
    pub document: SourceUri,
    pub limits: FeedLimits,
}
impl fmt::Debug for FeedSourceConfigurationInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FeedSourceConfigurationInput([REDACTED])")
    }
}
/// Native immutable position, not a source address, credential or effect capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedSourceConfigurationRef {
    pub source: DiscoverySourceId,
    pub revision: NonZeroU64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedSourceConfigurationRecord {
    pub reference: FeedSourceConfigurationRef,
    pub limits: FeedLimits,
    pub recorded_at: i64,
    pub current: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedSourceConfigurationSaved {
    pub configuration: FeedSourceConfigurationRecord,
    pub replayed: bool,
}
/// Original private input for trusted composition; it grants no future effect.
pub struct ResolvedFeedSourceConfiguration {
    pub configuration: FeedSourceConfigurationRecord,
    pub document: SourceUri,
}
impl fmt::Debug for ResolvedFeedSourceConfiguration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResolvedFeedSourceConfiguration([REDACTED])")
    }
}
pub(in crate::persistence) enum FeedOperation {
    Revise {
        scope: Scope,
        source: DiscoverySourceId,
        expected: u64,
        input: Box<FeedSourceConfigurationInput>,
    },
    Inspect {
        scope: Scope,
        reference: FeedSourceConfigurationRef,
    },
    Head {
        scope: Scope,
        source: DiscoverySourceId,
    },
    Resolve {
        scope: Scope,
        reference: FeedSourceConfigurationRef,
    },
}
impl FeedOperation {
    pub(in crate::persistence) fn scope(&self) -> Scope {
        match self {
            Self::Revise { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Head { scope, .. }
            | Self::Resolve { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum FeedOutcome {
    Saved(FeedSourceConfigurationSaved),
    Record(Option<FeedSourceConfigurationRecord>),
    Resolved(Option<ResolvedFeedSourceConfiguration>),
}
impl StoreClient {
    async fn feed_configuration(
        &self,
        op: FeedOperation,
    ) -> Result<FeedOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(
                CycleOperation::FeedConfiguration(op),
            ))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::FeedConfiguration(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Appends an immutable declared feed input; an exact predecessor/body retry recovers its original revision.
    /// # Errors
    /// Requires current source scope/grants, bounded input and compatible original key.
    pub async fn revise_feed_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
        expected_revision: u64,
        input: FeedSourceConfigurationInput,
    ) -> Result<FeedSourceConfigurationSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_expected(expected_revision).map_err(RequestError::Operation)?;
        backend::validate(&input).map_err(RequestError::Operation)?;
        match self
            .feed_configuration(FeedOperation::Revise {
                scope,
                source,
                expected: expected_revision,
                input: Box::new(input),
            })
            .await?
        {
            FeedOutcome::Saved(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies original configuration metadata without reading a private body or key.
    /// # Errors
    /// Requires current scoped source grants and a positive native revision.
    pub async fn inspect_feed_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: FeedSourceConfigurationRef,
    ) -> Result<Option<FeedSourceConfigurationRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .feed_configuration(FeedOperation::Inspect { scope, reference })
            .await?
        {
            FeedOutcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies current declared metadata; it is no effect permission or active-job retarget.
    /// # Errors
    /// Requires current source scope/grants and consistent native history.
    pub async fn inspect_feed_source_configuration_head(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
    ) -> Result<Option<FeedSourceConfigurationRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_configuration(FeedOperation::Head { scope, source })
            .await?
        {
            FeedOutcome::Record(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Resolves an exact original private input without starting a request.
    /// # Errors
    /// Requires current source scope/grants, original key and compatible complete stored input.
    pub async fn resolve_feed_source_configuration(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: FeedSourceConfigurationRef,
    ) -> Result<Option<ResolvedFeedSourceConfiguration>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .feed_configuration(FeedOperation::Resolve { scope, reference })
            .await?
        {
            FeedOutcome::Resolved(v) => Ok(v),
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
fn validate_reference(reference: FeedSourceConfigurationRef) -> Result<(), AcquisitionError> {
    if reference.revision.get() > i64::MAX as u64 {
        return Err(AcquisitionError::InvalidSourceConfiguration);
    }
    Ok(())
}
pub(in crate::persistence) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: FeedOperation,
) -> Result<FeedOutcome, AcquisitionError> {
    backend::apply(c, runtime, op).await
}
