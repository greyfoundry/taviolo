//! Immutable host decisions reference existing native source identities, never replacement source data.
use super::*;
use crate::{
    adapters::sources::opds::OpdsIdentity,
    persistence::{
        acquisitions::{RecurringOpds2RunId, cycles::sources::opds_catalog as catalogs},
        catalogue::{self, SourceItemIdentityRecord},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds2OriginalIdentityKind {
    Missing,
    Unsupported,
}
impl Opds2OriginalIdentityKind {
    fn stored(self) -> i64 {
        match self {
            Self::Missing => 1,
            Self::Unsupported => 2,
        }
    }
    fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            1 => Ok(Self::Missing),
            2 => Ok(Self::Unsupported),
            _ => Err(AcquisitionError::Integrity),
        }
    }
    pub(super) fn original(self, identity: &OpdsIdentity) -> bool {
        matches!(
            (self, identity),
            (Self::Missing, OpdsIdentity::Missing) | (Self::Unsupported, OpdsIdentity::Unsupported)
        )
    }
}
/// Exact original locations plus an already registered identity handle, not identifier text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds2IdentityReviewInput {
    pub run: RecurringOpds2RunId,
    pub collection: Opds2Collection,
    pub publication: NonZeroU16,
    pub identity: SourceItemIdentityId,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds2IdentityReviewRecord {
    pub run: RecurringOpds2RunId,
    pub collection: Opds2Collection,
    pub publication: NonZeroU16,
    pub catalog: Opds2CatalogRecord,
    pub original_kind: Opds2OriginalIdentityKind,
    pub identity: SourceItemIdentityRecord,
    pub recorded_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds2IdentityReviewSaved {
    pub record: Opds2IdentityReviewRecord,
    pub replayed: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opds2ProjectedIdentityResolution {
    Original,
    Reviewed(Box<Opds2IdentityReviewRecord>),
}
impl StoreClient {
    /// Records an explicit host decision for one original unresolved identity.
    /// It creates no canonical page, acquisition grant or job and preserves the original catalog.
    /// # Errors
    /// Requires a completed scoped owned observation and an existing identity with actual
    /// provenance for the original source. Fresh decisions require enabled interest and the
    /// original private catalog; changed decisions conflict. Exact retries recover metadata.
    pub async fn review_recurring_opds2_identity(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: Opds2IdentityReviewInput,
    ) -> Result<Opds2IdentityReviewSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        input.collection.stored().map_err(RequestError::Operation)?;
        if input.publication.get() > 256 {
            return Err(RequestError::Operation(
                AcquisitionError::InvalidOpds2Projection,
            ));
        }
        match self
            .recurring_opds2(OpdsOperation::Review { scope, input })
            .await?
        {
            OpdsOutcome::Reviewed(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}

async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    run: RecurringOpds2RunId,
    collection: Opds2Collection,
    publication: NonZeroU16,
) -> Result<Option<Opds2IdentityReviewRecord>, AcquisitionError> {
    // Historical layout fixtures do not have forward34. Production opens validate the full manifest.
    #[cfg(test)]
    {
        let present: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='recurring_opds2_identity_reviews')").fetch_one(&mut *c).await?;
        if !present {
            return Ok(None);
        }
    }
    let row:Option<(i64,i64,i64,i64,i64)>=sqlx::query_as("SELECT v.source_id,v.revision,v.original_kind,v.identity_id,v.recorded_at FROM recurring_opds2_identity_reviews v JOIN recurring_opds2_runs r ON r.id=v.run_id JOIN discovery_cycles d ON d.id=r.cycle_id WHERE v.run_id=? AND v.collection=? AND v.publication=? AND d.principal_id=? AND d.library_id=?")
        .bind(run.get() as i64).bind(collection.stored()?).bind(i64::from(publication.get())).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let Some((source, revision, kind, id, recorded_at)) = row else {
        return Ok(None);
    };
    if source <= 0 || revision <= 0 || recorded_at < 0 {
        return Err(AcquisitionError::Integrity);
    }
    let reference = Opds2CatalogRef {
        source: crate::persistence::acquisitions::DiscoverySourceId::from_u64(source as u64)
            .map_err(|_| AcquisitionError::Integrity)?,
        revision: NonZeroU64::new(revision as u64).ok_or(AcquisitionError::Integrity)?,
    };
    let catalog = catalogs::metadata(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let identity = catalogue::source_identity_on_connection(
        c,
        scope.principal,
        scope.library,
        reference.source,
        SourceItemIdentityId::from_u64(id as u64).map_err(|_| AcquisitionError::Integrity)?,
    )
    .await
    .map_err(|_| AcquisitionError::Integrity)?
    .ok_or(AcquisitionError::Integrity)?;
    Ok(Some(Opds2IdentityReviewRecord {
        run,
        collection,
        publication,
        catalog,
        original_kind: Opds2OriginalIdentityKind::load(kind)?,
        identity,
        recorded_at,
    }))
}
pub(super) async fn projected(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
    collection: Opds2Collection,
    publication: NonZeroU16,
) -> Result<Opds2ProjectedIdentityResolution, AcquisitionError> {
    let id: Option<i64> =
        sqlx::query_scalar("SELECT id FROM recurring_opds2_runs WHERE cycle_id=?")
            .bind(cycle.get() as i64)
            .fetch_optional(&mut *c)
            .await?;
    let Some(id) = id else {
        return Ok(Opds2ProjectedIdentityResolution::Original);
    };
    let run = RecurringOpds2RunId::from_u64(id as u64).map_err(|_| AcquisitionError::Integrity)?;
    Ok(match read(c, scope, run, collection, publication).await? {
        Some(v) => Opds2ProjectedIdentityResolution::Reviewed(Box::new(v)),
        None => Opds2ProjectedIdentityResolution::Original,
    })
}
pub(super) async fn record(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds2IdentityReviewInput,
) -> Result<Opds2IdentityReviewSaved, AcquisitionError> {
    input.collection.stored()?;
    if input.publication.get() > 256 {
        return Err(AcquisitionError::InvalidOpds2Projection);
    }
    if let Some(record) = read(c, scope, input.run, input.collection, input.publication).await? {
        if record.identity.id != input.identity {
            return Err(AcquisitionError::Opds2ProjectionConflict);
        }
        return Ok(Opds2IdentityReviewSaved {
            record,
            replayed: true,
        });
    }
    let cycle:Option<i64>=sqlx::query_scalar("SELECT r.cycle_id FROM recurring_opds2_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.id=? AND d.principal_id=? AND d.library_id=? AND r.mode=0 AND r.phase=4")
        .bind(input.run.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let cycle =
        DiscoveryCycleId::from_u64(cycle.ok_or(AcquisitionError::Opds2RunInterface)? as u64)
            .map_err(|_| AcquisitionError::Integrity)?;
    let snapshot = policy(c, scope, cycle).await?;
    if !interest(c, scope, snapshot.interest.interest.id)
        .await?
        .enabled
    {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    let projected: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds2_pages WHERE cycle_id=?)")
            .bind(cycle.get() as i64)
            .fetch_one(&mut *c)
            .await?;
    if projected {
        return Err(AcquisitionError::Opds2ProjectionConflict);
    }
    let observed =
        super::super::super::opds_runs::completed_observed_opds2_cycle(c, runtime, scope, cycle)
            .await?
            .ok_or(AcquisitionError::Opds2RunInterface)?;
    if observed.run.id != input.run {
        return Err(AcquisitionError::Integrity);
    }
    let raw = catalogs::resolve(c, runtime, scope, observed.catalog.reference)
        .await?
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    let publications = collections::publications(raw.catalog(), input.collection)?;
    let publication = publications
        .get(usize::from(input.publication.get()) - 1)
        .ok_or(AcquisitionError::InvalidOpds2Projection)?;
    let original_kind = match publication.identity() {
        OpdsIdentity::Missing => Opds2OriginalIdentityKind::Missing,
        OpdsIdentity::Unsupported => Opds2OriginalIdentityKind::Unsupported,
        _ => return Err(AcquisitionError::InvalidOpds2Projection),
    };
    catalogue::source_identity_on_connection(
        c,
        scope.principal,
        scope.library,
        raw.record.reference.source,
        input.identity,
    )
    .await
    .map_err(|_| AcquisitionError::Integrity)?
    .ok_or(AcquisitionError::Opds2ResolutionRequired)?;
    collections::ensure_map(c, &raw).await?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let inserted=sqlx::query("INSERT INTO recurring_opds2_identity_reviews(run_id,source_id,revision,collection,publication,original_kind,identity_id,recorded_at) VALUES(?,?,?,?,?,?,?,?)")
        .bind(input.run.get() as i64).bind(raw.record.reference.source.get() as i64).bind(raw.record.reference.revision.get() as i64).bind(input.collection.stored()?).bind(i64::from(input.publication.get())).bind(original_kind.stored()).bind(input.identity.get() as i64).bind(now).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let record = read(c, scope, input.run, input.collection, input.publication)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    Ok(Opds2IdentityReviewSaved {
        record,
        replayed: false,
    })
}
