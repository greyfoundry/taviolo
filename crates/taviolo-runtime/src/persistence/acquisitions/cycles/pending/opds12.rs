//! Original XML projection through the existing canonical owner and caller transaction.
mod admission;
mod mapping;
mod pages;
mod reviews;
use super::*;
use crate::{
    adapters::sources::opds::{Opds12EntryKind, Opds12LengthState, OpdsLinkKind},
    persistence::acquisitions::{Opds12DocumentRecord, Opds12DocumentRef, SourceUri},
};
pub use reviews::{
    Opds12IdentityReviewInput, Opds12IdentityReviewRecord, Opds12IdentityReviewSaved,
    Opds12OriginalIdentityKind, Opds12ProjectedIdentityResolution,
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
    pub identity_resolution: Opds12ProjectedIdentityResolution,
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
/// Explicit original XML link and the existing finite HTTP intent limits.
#[derive(Debug)]
pub struct RecurringOpds12HttpItem {
    pub cycle: DiscoveryCycleId,
    pub representation: Opds12RepresentationRef,
    pub request_key: AcquisitionKey,
    pub max_bytes: u64,
    pub max_attempts: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds12ItemAdmission {
    pub admission: RecurringItemAdmission,
    pub representation: Opds12RepresentationRef,
}
pub(in crate::persistence) enum Opds12Operation {
    Review {
        scope: Scope,
        input: Opds12IdentityReviewInput,
    },
    Admit {
        scope: Scope,
        input: Box<RecurringOpds12HttpItem>,
        limits: RecurringAdmissionLimits,
    },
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
            Self::Review { scope, .. }
            | Self::Admit { scope, .. }
            | Self::Project { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Resolve { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum Opds12Outcome {
    Reviewed(Box<Opds12IdentityReviewSaved>),
    Admitted(RecurringOpds12ItemAdmission),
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
fn validate_admission(input: &RecurringOpds12HttpItem) -> Result<(), AcquisitionError> {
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
    /// Admits one explicitly selected original direct XML link through the canonical HTTP owner.
    /// Declared length/media metadata do not replace actual transfer verification or permission.
    /// # Errors
    /// Requires complete original custody/projection, current scope/grants and native lineage.
    /// New effects require current identity/eligibility, enabled intent and finite canonical bounds.
    /// Exact original retries recover before later heads or closure; changed intent conflicts.
    pub async fn admit_recurring_opds12_http_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringOpds12HttpItem,
        limits: RecurringAdmissionLimits,
    ) -> Result<RecurringOpds12ItemAdmission, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_admission(&input).map_err(RequestError::Operation)?;
        match self
            .recurring_opds12(Opds12Operation::Admit {
                scope,
                input: Box::new(input),
                limits,
            })
            .await?
        {
            Opds12Outcome::Admitted(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }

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
        Opds12Operation::Review { scope, input } => reviews::record(c, runtime, scope, input)
            .await
            .map(|v| Opds12Outcome::Reviewed(Box::new(v))),
        Opds12Operation::Admit {
            scope,
            input,
            limits,
        } => admission::admit(c, runtime, scope, *input, limits)
            .await
            .map(Opds12Outcome::Admitted),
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
    if original && !matches!(input.source, Some(CanonicalSource::Opds12(_))) {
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

pub(super) async fn insert_charge(
    c: &mut SqliteConnection,
    input: CanonicalChargeInput,
    cycle: DiscoveryCycleId,
    job: AcquisitionId,
) -> Result<(), AcquisitionError> {
    require_charge_interface(c, input, cycle).await?;
    admission::insert(c, input, cycle, job).await
}
pub(super) async fn check_charge(
    c: &mut SqliteConnection,
    charge: RecurringItemCharge,
) -> Result<bool, AcquisitionError> {
    admission::check(c, charge).await
}

#[cfg(test)]
mod admission_tests;

#[cfg(test)]
mod review_tests;

pub(in crate::persistence) async fn admit_from_pending(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    lease: super::super::opds12_runs::PendingOpds12Lease,
    input: RecurringOpds12HttpItem,
    limits: RecurringAdmissionLimits,
) -> Result<RecurringOpds12ItemAdmission, AcquisitionError> {
    admission::admit_from_pending(c, runtime, scope, lease, input, limits).await
}

async fn pending_mode(
    c: &mut SqliteConnection,
    cycle: DiscoveryCycleId,
) -> Result<bool, AcquisitionError> {
    let value: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM recurring_opds12_pending_modes WHERE cycle_id=?)",
    )
    .bind(cycle.get() as i64)
    .fetch_one(c)
    .await?;
    Ok(value)
}
async fn bind_pending_mode(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    let snapshot = policy(c, scope, cycle).await?;
    if pending_mode(c, cycle).await? {
        return Ok(());
    }
    let changed = sqlx::query("INSERT INTO recurring_opds12_pending_modes(cycle_id,run_id,source_id) SELECT cycle_id,id,source_id FROM recurring_opds12_runs WHERE cycle_id=? AND source_id=? AND mode=1").bind(cycle.get() as i64).bind(snapshot.binding.source.get() as i64).execute(&mut *c).await?;
    if changed.rows_affected() != 1 || !pending_mode(c, cycle).await? {
        return Err(AcquisitionError::Integrity);
    }
    Ok(())
}
