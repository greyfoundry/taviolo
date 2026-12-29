//! Original XML projection through the existing canonical owner and caller transaction.
mod mapping;
mod pages;
use super::*;
use crate::{
    adapters::sources::opds::{Opds12EntryKind, Opds12LengthState, OpdsLinkKind},
    persistence::acquisitions::{Opds12DocumentRecord, Opds12DocumentRef, SourceUri},
};
use std::{fmt, num::NonZeroU8};

/// One complete immutable XML document and explicit host observations in original entry order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12ProjectionInput {
    pub cycle: DiscoveryCycleId,
    pub document: Opds12DocumentRef,
    pub eligibility: Vec<DiscoveryEligibility>,
}
/// An original link position, never a URL, permission or supported-engine promise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12RepresentationRef {
    pub observation: RecurringObservationRef,
    pub ordinal: NonZeroU8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12PublicationStatus {
    Missing,
    Unrecognized,
    KnownNative,
    KnownOutsideNative,
    DateOnly,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12ProjectedItem {
    pub observation: RecurringObservationRef,
    pub kind: Opds12EntryKind,
    pub publication: Opds12PublicationStatus,
    pub representations: Vec<Opds12RepresentationRef>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12ProjectionRecord {
    pub page: RecurringPageRecord,
    pub document: Opds12DocumentRecord,
    pub items: Vec<Opds12ProjectedItem>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12ProjectionSaved {
    pub record: Opds12ProjectionRecord,
    pub replayed: bool,
}
/// Explicit private original link observation. Declared size is not verified transfer length.
pub struct ResolvedOpds12Representation {
    pub reference: Opds12RepresentationRef,
    pub source: Option<SourceUri>,
    pub media_type: Option<String>,
    pub length: Opds12LengthState,
    pub kind: OpdsLinkKind,
}
impl fmt::Debug for ResolvedOpds12Representation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResolvedOpds12Representation([REDACTED])")
    }
}
pub(in crate::persistence) enum Opds12Operation {
    Project {
        scope: Scope,
        input: Opds12ProjectionInput,
    },
    Inspect {
        scope: Scope,
        cycle: DiscoveryCycleId,
    },
    Resolve {
        scope: Scope,
        reference: Opds12RepresentationRef,
    },
}
impl Opds12Operation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Project { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Resolve { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum Opds12Outcome {
    Saved(Box<Opds12ProjectionSaved>),
    Record(Option<Box<Opds12ProjectionRecord>>),
    Resolved(Option<ResolvedOpds12Representation>),
}
pub(super) fn validate(input: &Opds12ProjectionInput) -> Result<(), AcquisitionError> {
    if input.document.revision.get() > i64::MAX as u64 || input.eligibility.len() > 256 {
        return Err(AcquisitionError::InvalidOpds12Projection);
    }
    Ok(())
}
fn validate_reference(reference: Opds12RepresentationRef) -> Result<(), AcquisitionError> {
    if reference.observation.page.sequence.get() > i64::MAX as u64
        || reference.observation.ordinal.get() > 256
        || reference.ordinal.get() > 64
    {
        return Err(AcquisitionError::InvalidOpds12Projection);
    }
    Ok(())
}
impl StoreClient {
    async fn recurring_opds12(
        &self,
        op: Opds12Operation,
    ) -> Result<Opds12Outcome, RequestError<AcquisitionError>> {
        match self.recurring_pending(PendingOperation::Opds12(op)).await? {
            PendingOutcome::Opds12(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Projects every original entry of a supplied document without claiming HTTP completion.
    /// # Errors
    /// Requires scoped current grants, an unowned open cycle and complete original identities.
    /// Exact retries recover before later heads/closure; changed input conflicts atomically.
    pub async fn project_supplied_opds12_document(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: Opds12ProjectionInput,
    ) -> Result<Opds12ProjectionSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate(&input).map_err(RequestError::Operation)?;
        match self
            .recurring_opds12(Opds12Operation::Project { scope, input })
            .await?
        {
            Opds12Outcome::Saved(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads complete original projection metadata without opening private XML custody.
    /// # Errors
    /// Requires scoped current grants and consistent native companions.
    pub async fn inspect_opds12_projection(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        cycle: DiscoveryCycleId,
    ) -> Result<Option<Opds12ProjectionRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .recurring_opds12(Opds12Operation::Inspect { scope, cycle })
            .await?
        {
            Opds12Outcome::Record(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Resolves one explicitly selected original XML link; starts no request or acquisition.
    /// # Errors
    /// Requires current scoped grants, original custody/key and exact complete entry lineage.
    pub async fn resolve_opds12_representation(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: Opds12RepresentationRef,
    ) -> Result<Option<ResolvedOpds12Representation>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .recurring_opds12(Opds12Operation::Resolve { scope, reference })
            .await?
        {
            Opds12Outcome::Resolved(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds12Operation,
) -> Result<Opds12Outcome, AcquisitionError> {
    match op {
        Opds12Operation::Project { scope, input } => {
            super::super::feed_runs::require_unowned_cycle(c, scope, input.cycle).await?;
            pages::record(c, runtime, scope, input, None)
                .await
                .map(|v| Opds12Outcome::Saved(Box::new(v)))
        }
        Opds12Operation::Inspect { scope, cycle } => pages::metadata(c, scope, cycle)
            .await
            .map(|v| Opds12Outcome::Record(v.map(Box::new))),
        Opds12Operation::Resolve { scope, reference } => {
            pages::representation(c, runtime, scope, reference)
                .await
                .map(Opds12Outcome::Resolved)
        }
    }
}
pub(in crate::persistence) async fn record_owned(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    observed: super::super::Opds12RunObserved,
    eligibility: Vec<DiscoveryEligibility>,
) -> Result<Opds12ProjectionSaved, AcquisitionError> {
    pages::record(
        c,
        runtime,
        scope,
        Opds12ProjectionInput {
            cycle: observed.run.trigger.cycle.id,
            document: observed.document.reference,
            eligibility,
        },
        Some(observed.run.id),
    )
    .await
}
pub(in crate::persistence) async fn require_absent(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    policy(c, scope, cycle).await?;
    if !installed(c).await? {
        return Ok(());
    }
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=?)")
            .bind(cycle.get() as i64)
            .fetch_one(c)
            .await?;
    if exists {
        Err(AcquisitionError::Opds12ProjectionInterface)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod transaction_tests;

pub(super) async fn require_charge_interface(
    c: &mut SqliteConnection,
    input: CanonicalChargeInput,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    if !installed(c).await? {
        return Ok(());
    }
    let original:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=?) OR EXISTS(SELECT 1 FROM recurring_observations o JOIN recurring_opds12_items i ON i.cycle_id=o.cycle_id AND i.sequence=o.sequence AND i.ordinal=o.ordinal WHERE o.id=?)").bind(cycle.get()as i64).bind(input.observation).fetch_one(c).await?;
    if original {
        Err(AcquisitionError::Opds12ProjectionInterface)
    } else {
        Ok(())
    }
}

// Historical fixture builders execute accepted prefixes on held connections.
// Public store preparation still requires the complete current manifest. Check
// the ledger version, so a missing current-format table never means absence.
async fn installed(c: &mut SqliteConnection) -> Result<bool, AcquisitionError> {
    let version: i64 = sqlx::query_scalar("SELECT coalesce(max(version),0) FROM _sqlx_migrations")
        .fetch_one(c)
        .await?;
    Ok(version >= 39)
}
