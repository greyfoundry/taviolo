//! Explicit native source-identity decisions retain complete original XML custody.
use super::*;
use crate::{
    adapters::sources::opds::OpdsIdentity,
    persistence::{
        acquisitions::{
            DiscoverySourceId, RecurringOpds12RunId, cycles::sources::opds12_document as documents,
        },
        catalogue::{self, SourceItemIdentityRecord},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12OriginalIdentityKind {
    Missing,
    Unsupported,
}
impl Opds12OriginalIdentityKind {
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
    pub(super) fn original(self, value: &OpdsIdentity) -> bool {
        matches!(
            (self, value),
            (Self::Missing, OpdsIdentity::Missing) | (Self::Unsupported, OpdsIdentity::Unsupported)
        )
    }
}
/// One original whole-document entry and an already registered native identity handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12IdentityReviewInput {
    pub run: RecurringOpds12RunId,
    pub entry: NonZeroU16,
    pub identity: SourceItemIdentityId,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12IdentityReviewRecord {
    pub run: RecurringOpds12RunId,
    pub entry: NonZeroU16,
    pub document: Opds12DocumentRecord,
    pub original_kind: Opds12OriginalIdentityKind,
    pub identity: SourceItemIdentityRecord,
    pub recorded_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12IdentityReviewSaved {
    pub record: Opds12IdentityReviewRecord,
    pub replayed: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opds12ProjectedIdentityResolution {
    Original,
    Reviewed(Box<Opds12IdentityReviewRecord>),
}
impl StoreClient {
    /// Records an explicit existing-source identity decision, preserving every original XML field.
    /// Creates no page, job, charge or grant.
    /// # Errors
    /// Requires current scope/grants and an original completed owned observation. Fresh decisions
    /// require enabled interest, original private custody and actual identity provenance for its
    /// source. Changed decisions conflict; exact retries recover retained metadata.
    pub async fn review_recurring_opds12_identity(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: Opds12IdentityReviewInput,
    ) -> Result<Opds12IdentityReviewSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if input.entry.get() > 256 {
            return Err(RequestError::Operation(
                AcquisitionError::InvalidOpds12Projection,
            ));
        }
        match self
            .recurring_opds12(Opds12Operation::Review { scope, input })
            .await?
        {
            Opds12Outcome::Reviewed(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    run: RecurringOpds12RunId,
    entry: NonZeroU16,
) -> Result<Option<Opds12IdentityReviewRecord>, AcquisitionError> {
    // Historical unit fixtures execute accepted prefixes; production opens check the full manifest.
    #[cfg(test)]
    {
        let installed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='recurring_opds12_identity_reviews')").fetch_one(&mut *c).await?;
        if !installed {
            return Ok(None);
        }
    }
    type Row = (i64, i64, i64, i64, i64);
    let row: Option<Row> = sqlx::query_as("SELECT v.source_id,v.revision,v.original_kind,v.identity_id,v.recorded_at FROM recurring_opds12_identity_reviews v JOIN recurring_opds12_runs r ON r.id=v.run_id JOIN discovery_cycles d ON d.id=r.cycle_id WHERE v.run_id=? AND v.entry=? AND d.principal_id=? AND d.library_id=?")
        .bind(run.get() as i64).bind(i64::from(entry.get())).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let Some((source, revision, kind, identity, recorded_at)) = row else {
        return Ok(None);
    };
    if source <= 0 || revision <= 0 || recorded_at < 0 {
        return Err(AcquisitionError::Integrity);
    }
    let reference = Opds12DocumentRef {
        source: DiscoverySourceId::from_u64(source as u64)
            .map_err(|_| AcquisitionError::Integrity)?,
        revision: NonZeroU64::new(revision as u64).ok_or(AcquisitionError::Integrity)?,
    };
    let document = documents::metadata(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let identity = catalogue::source_identity_on_connection(
        c,
        scope.principal,
        scope.library,
        reference.source,
        SourceItemIdentityId::from_u64(identity as u64).map_err(|_| AcquisitionError::Integrity)?,
    )
    .await
    .map_err(|_| AcquisitionError::Integrity)?
    .ok_or(AcquisitionError::Integrity)?;
    Ok(Some(Opds12IdentityReviewRecord {
        run,
        entry,
        document,
        original_kind: Opds12OriginalIdentityKind::load(kind)?,
        identity,
        recorded_at,
    }))
}
pub(super) async fn projected(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
    entry: NonZeroU16,
) -> Result<Opds12ProjectedIdentityResolution, AcquisitionError> {
    let run: Option<i64> =
        sqlx::query_scalar("SELECT id FROM recurring_opds12_runs WHERE cycle_id=?")
            .bind(cycle.get() as i64)
            .fetch_optional(&mut *c)
            .await?;
    let Some(run) = run else {
        return Ok(Opds12ProjectedIdentityResolution::Original);
    };
    let run =
        RecurringOpds12RunId::from_u64(run as u64).map_err(|_| AcquisitionError::Integrity)?;
    Ok(match read(c, scope, run, entry).await? {
        Some(value) => Opds12ProjectedIdentityResolution::Reviewed(Box::new(value)),
        None => Opds12ProjectedIdentityResolution::Original,
    })
}
pub(super) async fn record(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds12IdentityReviewInput,
) -> Result<Opds12IdentityReviewSaved, AcquisitionError> {
    if input.entry.get() > 256 {
        return Err(AcquisitionError::InvalidOpds12Projection);
    }
    if let Some(record) = read(c, scope, input.run, input.entry).await? {
        if record.identity.id != input.identity {
            return Err(AcquisitionError::Opds12ProjectionConflict);
        }
        return Ok(Opds12IdentityReviewSaved {
            record,
            replayed: true,
        });
    }
    let cycle: Option<i64> = sqlx::query_scalar("SELECT r.cycle_id FROM recurring_opds12_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.id=? AND r.phase=4 AND d.principal_id=? AND d.library_id=?")
        .bind(input.run.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let cycle =
        DiscoveryCycleId::from_u64(cycle.ok_or(AcquisitionError::Opds12RunInterface)? as u64)
            .map_err(|_| AcquisitionError::Integrity)?;
    let snapshot = policy(c, scope, cycle).await?;
    if !interest(c, scope, snapshot.interest.interest.id)
        .await?
        .enabled
    {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    let projected: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE cycle_id=?)")
            .bind(cycle.get() as i64)
            .fetch_one(&mut *c)
            .await?;
    if projected {
        return Err(AcquisitionError::Opds12ProjectionConflict);
    }
    let observed = super::super::super::opds12_runs::read_owned_opds12_observation(
        c, runtime, scope, input.run,
    )
    .await?
    .ok_or(AcquisitionError::Opds12RunInterface)?;
    if observed.run.id != input.run || observed.run.trigger.cycle.id != cycle {
        return Err(AcquisitionError::Integrity);
    }
    let raw = documents::resolve(c, runtime, scope, observed.document.reference)
        .await?
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    let entry = raw
        .observation()
        .entries()
        .get(usize::from(input.entry.get()) - 1)
        .ok_or(AcquisitionError::InvalidOpds12Projection)?;
    let original_kind = match entry.identity() {
        OpdsIdentity::Missing => Opds12OriginalIdentityKind::Missing,
        OpdsIdentity::Unsupported => Opds12OriginalIdentityKind::Unsupported,
        _ => return Err(AcquisitionError::InvalidOpds12Projection),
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
    .ok_or(AcquisitionError::Opds12ResolutionRequired)?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let inserted = sqlx::query("INSERT INTO recurring_opds12_identity_reviews(run_id,source_id,revision,entry,original_kind,identity_id,recorded_at) VALUES(?,?,?,?,?,?,?)")
        .bind(input.run.get() as i64).bind(raw.record.reference.source.get() as i64).bind(raw.record.reference.revision.get() as i64).bind(i64::from(input.entry.get())).bind(original_kind.stored()).bind(input.identity.get() as i64).bind(now).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let record = read(c, scope, input.run, input.entry)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    Ok(Opds12IdentityReviewSaved {
        record,
        replayed: false,
    })
}
