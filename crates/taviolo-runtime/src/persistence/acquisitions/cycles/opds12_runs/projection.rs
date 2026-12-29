//! Canonical mapping comes only from the original positively stopped XML observation.
use super::*;
impl StoreClient {
    /// Projects every original entry with explicit host eligibility; accepts no replacement XML or URI.
    /// # Errors
    /// Requires original completed transport, current scoped grants and consistent complete intent.
    pub async fn project_recurring_opds12_run(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
        eligibility: Vec<DiscoveryEligibility>,
    ) -> Result<Opds12ProjectionSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if eligibility.len() > 256 {
            return Err(RequestError::Operation(
                AcquisitionError::InvalidOpds12Projection,
            ));
        }
        match self
            .opds12_run(Opds12RunOperation::Project {
                scope,
                id,
                eligibility,
            })
            .await?
        {
            Opds12RunOutcome::Projected(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds12RunId,
    eligibility: Vec<DiscoveryEligibility>,
) -> Result<Opds12ProjectionSaved, AcquisitionError> {
    let observed = observation::read(c, runtime, scope, id)
        .await?
        .ok_or(AcquisitionError::Opds12RunInterface)?;
    super::super::pending::opds12::record_owned(c, runtime, scope, observed, eligibility).await
}
