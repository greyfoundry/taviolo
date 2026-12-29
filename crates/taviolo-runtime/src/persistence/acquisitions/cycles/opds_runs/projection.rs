//! Canonical projection is derived from the original positively stopped observation.
use super::*;
impl StoreClient {
    /// Projects this run's complete original catalog with explicit host eligibility.
    /// The caller supplies no catalog or response address. Full input custody and
    /// HTTP completion do not resolve collection identities or grant capture.
    /// # Errors
    /// Requires a scoped completed owned observation, current grants and consistent
    /// original projection intent. Unresolved collections retain custody without a page.
    pub async fn project_recurring_opds2_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
        eligibility: Vec<DiscoveryEligibility>,
    ) -> Result<Opds2ProjectionSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if eligibility.len() > 256 {
            return Err(RequestError::Operation(
                AcquisitionError::InvalidOpds2Projection,
            ));
        }
        match self
            .opds2_run(Opds2RunOperation::Project {
                scope,
                id,
                eligibility,
            })
            .await?
        {
            Opds2RunOutcome::Projected(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds2RunId,
    eligibility: Vec<DiscoveryEligibility>,
) -> Result<Opds2ProjectionSaved, AcquisitionError> {
    let observed = observation::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Opds2RunInterface)?;
    super::super::pending::opds::record_owned(
        c,
        runtime,
        scope,
        Opds2ProjectionInput {
            cycle: observed.run.trigger.cycle.id,
            catalog: observed.catalog.reference,
            eligibility,
        },
    )
    .await
}
pub(in crate::persistence) async fn completed_cycle(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<Opds2RunObserved>, AcquisitionError> {
    let id:Option<i64>=sqlx::query_scalar("SELECT r.id FROM recurring_opds2_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.cycle_id=? AND d.principal_id=? AND d.library_id=?").bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let Some(id) = id else { return Ok(None) };
    let observed = observation::read(c, runtime, scope, RecurringOpds2RunId(id))
        .await?
        .ok_or(AcquisitionError::Opds2RunInterface)?;
    if observed.run.trigger.cycle.id != cycle {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(observed))
}

// Ordinary full-intent recovery may read a completed native drain, but must never
// create a fresh charge or reopen its closed original window.
pub(in crate::persistence) async fn completed_capture_mode(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<Opds2RunMode>, AcquisitionError> {
    let id:Option<i64>=sqlx::query_scalar("SELECT r.id FROM recurring_opds2_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.cycle_id=? AND d.principal_id=? AND d.library_id=?").bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let Some(id) = id else { return Ok(None) };
    let id = RecurringOpds2RunId(id);
    let record = planning::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    match record.mode {
        Opds2RunMode::Observe => {
            observation::read(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::Opds2RunInterface)?;
        }
        Opds2RunMode::PendingDrain => {
            pending::read_result(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::Opds2RunInterface)?;
        }
    }
    Ok(Some(record.mode))
}

impl StoreClient {
    /// Projects one explicitly selected complete original collection from an owned observation.
    /// A group position locates data inside this catalog and supplies no canonical identity.
    /// # Errors
    /// Requires original completed transport, current scoped grants, exact complete eligibility
    /// and original explicit identifiers or complete saved host identity reviews.
    /// Changed collection or eligibility cannot replay.
    pub async fn project_recurring_opds2_collection(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds2RunId,
        collection: Opds2Collection,
        eligibility: Vec<DiscoveryEligibility>,
    ) -> Result<Opds2ProjectionSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        collection.stored().map_err(RequestError::Operation)?;
        if eligibility.len() > 256 {
            return Err(RequestError::Operation(
                AcquisitionError::InvalidOpds2Projection,
            ));
        }
        match self
            .opds2_run(Opds2RunOperation::ProjectCollection {
                scope,
                id,
                collection,
                eligibility,
            })
            .await?
        {
            Opds2RunOutcome::Projected(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn apply_collection(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds2RunId,
    collection: Opds2Collection,
    eligibility: Vec<DiscoveryEligibility>,
) -> Result<Opds2ProjectionSaved, AcquisitionError> {
    let observed = observation::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Opds2RunInterface)?;
    super::super::pending::opds::record_owned_collection(
        c,
        runtime,
        scope,
        Opds2ProjectionInput {
            cycle: observed.run.trigger.cycle.id,
            catalog: observed.catalog.reference,
            eligibility,
        },
        collection,
    )
    .await
}
