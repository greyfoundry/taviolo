//! Typed original OPDS2 projection and selection through the existing canonical owner.
mod admission;
#[cfg(test)]
mod collection_tests;
mod collections;
#[cfg(test)]
pub(in crate::persistence) use collection_tests::{opds_collection_fixture, opds_review_fixture};
#[cfg(test)]
mod fixtures;
mod pages;
#[cfg(test)]
mod review_tests;
mod reviews;
#[cfg(test)]
pub(in crate::persistence) use fixtures::{
    opds_admission_fixture, opds_projection_30_fixture_on_connection,
};
pub use reviews::{
    Opds2IdentityReviewInput, Opds2IdentityReviewRecord, Opds2IdentityReviewSaved,
    Opds2OriginalIdentityKind, Opds2ProjectedIdentityResolution,
};
#[cfg(test)]
mod transaction_tests;
use super::*;
use crate::{
    adapters::sources::opds::{OpdsLinkKind, OpdsPublicationState},
    persistence::acquisitions::{Opds2CatalogRecord, Opds2CatalogRef, SourceUri},
};
use std::{fmt, num::NonZeroU8};

/// A location in one exact immutable catalog, never a provider identity.
/// Group positions are one-based and require an explicit choice; none is implicit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds2Collection {
    Root,
    Group(NonZeroU16),
}
impl Opds2Collection {
    pub(in crate::persistence) fn stored(self) -> Result<i64, AcquisitionError> {
        match self {
            Self::Root => Ok(0),
            Self::Group(v) if v.get() <= 64 => Ok(i64::from(v.get())),
            _ => Err(AcquisitionError::InvalidOpds2Projection),
        }
    }
    pub(super) fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            0 => Ok(Self::Root),
            1..=64 => Ok(Self::Group(
                NonZeroU16::new(value as u16).ok_or(AcquisitionError::Integrity)?,
            )),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}
/// One complete root collection from an immutable supplied catalog. No HTTP claim.
/// Grouped or unresolved identity scopes require explicit resolution first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds2ProjectionInput {
    pub cycle: DiscoveryCycleId,
    pub catalog: Opds2CatalogRef,
    /// Explicit host observations in exact publication order, never derived permission.
    pub eligibility: Vec<DiscoveryEligibility>,
}
/// Original observed link position, never permission or a supported-engine promise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2RepresentationRef {
    pub observation: RecurringObservationRef,
    pub ordinal: NonZeroU8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds2PublicationStatus {
    Missing,
    Unrecognized,
    KnownNative,
    KnownOutsideNative,
    DateOnly,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds2ProjectedItem {
    /// Original provider identity or an explicit immutable host decision.
    pub identity_resolution: Opds2ProjectedIdentityResolution,
    pub observation: RecurringObservationRef,
    pub publication: Opds2PublicationStatus,
    /// Every original observed link, including choices that require interaction/resolution.
    pub representations: Vec<Opds2RepresentationRef>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds2ProjectionRecord {
    /// Original selected collection; legacy complete root projections retain Root.
    pub collection: Opds2Collection,
    pub page: RecurringPageRecord,
    pub catalog: Opds2CatalogRecord,
    pub items: Vec<Opds2ProjectedItem>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds2ProjectionSaved {
    pub record: Opds2ProjectionRecord,
    pub replayed: bool,
}
/// Explicit private observation. Original size is not HTTP transfer length or quota.
pub struct ResolvedOpds2SourceRepresentation {
    pub reference: Opds2RepresentationRef,
    pub source: Option<SourceUri>,
    pub media_type: Option<String>,
    pub original_size: Option<u64>,
    pub kind: OpdsLinkKind,
}
impl fmt::Debug for ResolvedOpds2SourceRepresentation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResolvedOpds2SourceRepresentation([REDACTED])")
    }
}
/// User/operator-selected original link and exact existing HTTP intent limits.
#[derive(Debug)]
pub struct RecurringOpds2HttpItem {
    pub cycle: DiscoveryCycleId,
    pub representation: Opds2RepresentationRef,
    pub request_key: AcquisitionKey,
    pub max_bytes: u64,
    pub max_attempts: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds2ItemAdmission {
    pub admission: RecurringItemAdmission,
    pub representation: Opds2RepresentationRef,
}
pub(in crate::persistence) enum OpdsOperation {
    Review {
        scope: Scope,
        input: Opds2IdentityReviewInput,
    },
    Project {
        scope: Scope,
        input: Opds2ProjectionInput,
    },
    Inspect {
        scope: Scope,
        cycle: DiscoveryCycleId,
    },
    Resolve {
        scope: Scope,
        reference: Opds2RepresentationRef,
    },
    Admit {
        scope: Scope,
        input: Box<RecurringOpds2HttpItem>,
        limits: RecurringAdmissionLimits,
    },
}
impl OpdsOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Review { scope, .. }
            | Self::Project { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Resolve { scope, .. }
            | Self::Admit { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum OpdsOutcome {
    Reviewed(Box<Opds2IdentityReviewSaved>),
    Saved(Box<Opds2ProjectionSaved>),
    Record(Option<Box<Opds2ProjectionRecord>>),
    Resolved(Option<ResolvedOpds2SourceRepresentation>),
    Admitted(RecurringOpds2ItemAdmission),
}
fn validate_catalog(reference: Opds2CatalogRef) -> Result<(), AcquisitionError> {
    if reference.revision.get() > i64::MAX as u64 {
        return Err(AcquisitionError::InvalidOpds2Projection);
    }
    Ok(())
}
fn validate_reference(reference: Opds2RepresentationRef) -> Result<(), AcquisitionError> {
    if reference.observation.page.sequence.get() > i64::MAX as u64
        || reference.observation.ordinal.get() > 256
        || reference.ordinal.get() > 64
    {
        return Err(AcquisitionError::InvalidOpds2Projection);
    }
    Ok(())
}
fn validate_admission(input: &RecurringOpds2HttpItem) -> Result<(), AcquisitionError> {
    validate_reference(input.representation)?;
    if input.max_bytes == 0
        || input.max_bytes > i64::MAX as u64
        || input.max_attempts == 0
        || input.max_attempts > 65535
    {
        return Err(AcquisitionError::InvalidLimits);
    }
    Ok(())
}
impl StoreClient {
    async fn recurring_opds2(
        &self,
        op: OpdsOperation,
    ) -> Result<OpdsOutcome, RequestError<AcquisitionError>> {
        match self.recurring_pending(PendingOperation::Opds2(op)).await? {
            PendingOutcome::Opds2(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Projects the complete unambiguous root collection, retaining original catalog/config lineage.
    /// No HTTP completion, provider exhaustion, acquisition grant or job is inferred.
    /// # Errors
    /// Requires current scoped grants/enabled interest and an empty open unowned cycle.
    /// Original exact retries recover before later heads/closure; groups/missing identities
    /// require resolution without a partial canonical checkpoint.
    pub async fn project_supplied_opds2_catalog(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: Opds2ProjectionInput,
    ) -> Result<Opds2ProjectionSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_catalog(input.catalog).map_err(RequestError::Operation)?;
        if input.eligibility.len() > 256 {
            return Err(RequestError::Operation(
                AcquisitionError::InvalidOpds2Projection,
            ));
        }
        match self
            .recurring_opds2(OpdsOperation::Project { scope, input })
            .await?
        {
            OpdsOutcome::Saved(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies original complete projection metadata without opening a private source key.
    /// # Errors
    /// Requires current scope/grants and consistent native catalog/page/observation companions.
    pub async fn inspect_opds2_projection(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        cycle: DiscoveryCycleId,
    ) -> Result<Option<Opds2ProjectionRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .recurring_opds2(OpdsOperation::Inspect { scope, cycle })
            .await?
        {
            OpdsOutcome::Record(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Explicitly reads an original observed link. Its kind and address grant no capture authority.
    /// # Errors
    /// Requires current scope/grants, original key and consistent native projection/source data.
    pub async fn resolve_opds2_source_representation(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds2RepresentationRef,
    ) -> Result<Option<ResolvedOpds2SourceRepresentation>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .recurring_opds2(OpdsOperation::Resolve { scope, reference })
            .await?
        {
            OpdsOutcome::Resolved(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Admits only the explicitly chosen original direct HTTP(S) link through canonical HTTP admission.
    /// Original source size never supplies HTTP length, reservation or verified byte count.
    /// # Errors
    /// Fresh effects require current grants, enabled interest, current candidate and all hard ceilings.
    /// Exact original retries retain their original link, full HTTP intent and permanent charge.
    pub async fn admit_recurring_opds2_http_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringOpds2HttpItem,
        limits: RecurringAdmissionLimits,
    ) -> Result<RecurringOpds2ItemAdmission, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_admission(&input).map_err(RequestError::Operation)?;
        match self
            .recurring_opds2(OpdsOperation::Admit {
                scope,
                input: Box::new(input),
                limits,
            })
            .await?
        {
            OpdsOutcome::Admitted(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn require_absent(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    policy(c, scope, cycle).await?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds2_modes WHERE cycle_id=?)")
            .bind(cycle.get() as i64)
            .fetch_one(c)
            .await?;
    if exists {
        return Err(AcquisitionError::SourceMaterialInterface);
    }
    Ok(())
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: OpdsOperation,
) -> Result<OpdsOutcome, AcquisitionError> {
    match op {
        OpdsOperation::Review { scope, input } => reviews::record(c, runtime, scope, input)
            .await
            .map(|v| OpdsOutcome::Reviewed(Box::new(v))),
        OpdsOperation::Project { scope, input } => pages::record(c, runtime, scope, input)
            .await
            .map(|v| OpdsOutcome::Saved(Box::new(v))),
        OpdsOperation::Inspect { scope, cycle } => pages::metadata(c, scope, cycle)
            .await
            .map(|v| OpdsOutcome::Record(v.map(Box::new))),
        OpdsOperation::Resolve { scope, reference } => {
            pages::representation(c, runtime, scope, reference)
                .await
                .map(OpdsOutcome::Resolved)
        }
        OpdsOperation::Admit {
            scope,
            input,
            limits,
        } => admission::admit(c, runtime, scope, *input, limits)
            .await
            .map(OpdsOutcome::Admitted),
    }
}
pub(super) async fn check_charge(
    c: &mut SqliteConnection,
    charge: RecurringItemCharge,
) -> Result<(), AcquisitionError> {
    admission::check(c, charge).await
}
pub(super) async fn insert_charge(
    c: &mut SqliteConnection,
    input: CanonicalChargeInput,
    cycle: DiscoveryCycleId,
    job: AcquisitionId,
) -> Result<(), AcquisitionError> {
    admission::insert(c, input, cycle, job).await
}

pub(in crate::persistence) async fn record_owned(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds2ProjectionInput,
) -> Result<Opds2ProjectionSaved, AcquisitionError> {
    pages::record_owned(c, runtime, scope, input).await
}

pub(in crate::persistence) async fn admit_from_pending(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: super::super::opds_runs::PendingOpds2Lease,
    input: RecurringOpds2HttpItem,
    limits: RecurringAdmissionLimits,
) -> Result<RecurringOpds2ItemAdmission, AcquisitionError> {
    admission::admit_from_pending(c, runtime, scope, lease, input, limits).await
}

pub(in crate::persistence) async fn record_owned_collection(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds2ProjectionInput,
    collection: Opds2Collection,
) -> Result<Opds2ProjectionSaved, AcquisitionError> {
    pages::record_owned_collection(c, runtime, scope, input, collection).await
}
