//! Complete original root mapping, separate from actual transport and capture authority.
use super::super::pages as canonical;
use super::*;
use crate::{
    adapters::sources::opds::{OpdsIdentity, OpdsPublication},
    persistence::acquisitions::{ResolvedOpds2Catalog, cycles::sources::opds_catalog as catalogs},
};

pub(super) fn publication(value: OpdsPublicationState) -> Opds2PublicationStatus {
    match value {
        OpdsPublicationState::Missing => Opds2PublicationStatus::Missing,
        OpdsPublicationState::Unrecognized => Opds2PublicationStatus::Unrecognized,
        OpdsPublicationState::DateOnly(_) => Opds2PublicationStatus::DateOnly,
        OpdsPublicationState::Known(t) if t >= 0 => Opds2PublicationStatus::KnownNative,
        OpdsPublicationState::Known(_) => Opds2PublicationStatus::KnownOutsideNative,
    }
}
fn stored(value: Opds2PublicationStatus) -> i64 {
    match value {
        Opds2PublicationStatus::Missing => 0,
        Opds2PublicationStatus::Unrecognized => 1,
        Opds2PublicationStatus::KnownNative => 2,
        Opds2PublicationStatus::KnownOutsideNative => 3,
        Opds2PublicationStatus::DateOnly => 4,
    }
}
fn load(value: i64) -> Result<Opds2PublicationStatus, AcquisitionError> {
    match value {
        0 => Ok(Opds2PublicationStatus::Missing),
        1 => Ok(Opds2PublicationStatus::Unrecognized),
        2 => Ok(Opds2PublicationStatus::KnownNative),
        3 => Ok(Opds2PublicationStatus::KnownOutsideNative),
        4 => Ok(Opds2PublicationStatus::DateOnly),
        _ => Err(AcquisitionError::Integrity),
    }
}
pub(super) async fn mode(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<i64>, AcquisitionError> {
    let policy = policy(c, scope, cycle).await?;
    let row: Option<(i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT kind,source_id,projected_cycle_id FROM recurring_opds2_modes WHERE cycle_id=?",
    )
    .bind(cycle.get() as i64)
    .fetch_optional(c)
    .await?;
    row.map(|(kind, source, projected)| {
        if !(0..=1).contains(&kind)
            || source != policy.binding.source.get() as i64
            || (kind == 0 && projected != Some(cycle.get() as i64))
            || (kind == 1 && projected.is_some())
        {
            return Err(AcquisitionError::Integrity);
        }
        Ok(kind)
    })
    .transpose()
}
pub(super) async fn bind_mode(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
    kind: i64,
) -> Result<(), AcquisitionError> {
    super::super::super::feed_runs::require_unowned_cycle(c, scope, cycle).await?;
    bind_mode_inner(c, scope, cycle, kind).await
}
pub(super) async fn bind_mode_inner(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
    kind: i64,
) -> Result<(), AcquisitionError> {
    let snapshot = policy(c, scope, cycle).await?;
    if let Some(current) = mode(c, scope, cycle).await? {
        return if current == kind || kind == 1 {
            Ok(())
        } else {
            Err(AcquisitionError::Opds2ProjectionConflict)
        };
    }
    material::require_plain(c, scope, cycle).await?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let inserted=sqlx::query("INSERT INTO recurring_opds2_modes(cycle_id,source_id,kind,projected_cycle_id,recorded_at) VALUES(?,?,?,?,?)")
        .bind(cycle.get() as i64).bind(snapshot.binding.source.get() as i64).bind(kind).bind(if kind==0 {Some(cycle.get() as i64)} else {None}).bind(now).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 || mode(c, scope, cycle).await? != Some(kind) {
        return Err(AcquisitionError::Integrity);
    }
    Ok(())
}
pub(super) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<Opds2ProjectionRecord>, AcquisitionError> {
    let snapshot = policy(c, scope, cycle).await?;
    let Some(kind) = mode(c, scope, cycle).await? else {
        return Ok(None);
    };
    if kind == 1 {
        return Ok(None);
    }
    let (source,revision,count,recorded_at):(i64,i64,i64,i64)=sqlx::query_as("SELECT catalog_source_id,catalog_revision,observation_count,recorded_at FROM recurring_opds2_pages WHERE cycle_id=? AND sequence=1 AND interest_id=?")
        .bind(cycle.get() as i64).bind(snapshot.interest.interest.id.get() as i64).fetch_optional(&mut *c).await?.ok_or(AcquisitionError::Integrity)?;
    if source != snapshot.binding.source.get() as i64
        || revision <= 0
        || !(0..=256).contains(&count)
        || recorded_at < 0
    {
        return Err(AcquisitionError::Integrity);
    }
    let catalog = catalogs::metadata(
        c,
        scope,
        Opds2CatalogRef {
            source: snapshot.binding.source,
            revision: NonZeroU64::new(revision as u64).ok_or(AcquisitionError::Integrity)?,
        },
    )
    .await?
    .ok_or(AcquisitionError::Integrity)?;
    let selection = collections::selected(c, cycle, &catalog).await?;
    let collection = selection.map_or(Opds2Collection::Root, |(collection, _)| collection);
    if let Some((_, selected_count)) = selection {
        if selected_count != count as usize {
            return Err(AcquisitionError::Integrity);
        }
    } else if catalog.groups != 0
        || catalog.root_publications != catalog.publications
        || i64::from(catalog.publications) != count
    {
        return Err(AcquisitionError::Integrity);
    }
    let reference = DiscoveryPageRef {
        cycle,
        sequence: NonZeroU64::MIN,
    };
    let page = canonical::inspect(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if page.observations.len() != count as usize {
        return Err(AcquisitionError::Integrity);
    }
    let rows:Vec<(i64,i64,i64)>=sqlx::query_as("SELECT ordinal,representation_count,publication_status FROM recurring_opds2_items WHERE cycle_id=? AND sequence=1 ORDER BY ordinal LIMIT 257")
        .bind(cycle.get() as i64).fetch_all(&mut *c).await?;
    if rows.len() != page.observations.len() {
        return Err(AcquisitionError::Integrity);
    }
    let mut items = Vec::with_capacity(rows.len());
    for (index, (ordinal, links, status)) in rows.into_iter().enumerate() {
        if ordinal != (index + 1) as i64 || !(0..=64).contains(&links) {
            return Err(AcquisitionError::Integrity);
        }
        let publication = load(status)?;
        if (publication == Opds2PublicationStatus::KnownNative)
            != page.observations[index].published_at.is_some()
        {
            return Err(AcquisitionError::Integrity);
        }
        let observation = RecurringObservationRef {
            page: reference,
            ordinal: NonZeroU16::new(ordinal as u16).ok_or(AcquisitionError::Integrity)?,
        };
        let representations = (1..=links)
            .map(|link| {
                Ok(Opds2RepresentationRef {
                    observation,
                    ordinal: NonZeroU8::new(link as u8).ok_or(AcquisitionError::Integrity)?,
                })
            })
            .collect::<Result<Vec<_>, AcquisitionError>>()?;
        let identity_resolution = if selection.is_some() {
            reviews::projected(c, scope, cycle, collection, observation.ordinal).await?
        } else {
            Opds2ProjectedIdentityResolution::Original
        };
        if let Opds2ProjectedIdentityResolution::Reviewed(review) = &identity_resolution {
            let original = &page.observations[index];
            if review.catalog.reference != catalog.reference
                || review.identity.id != original.identity
                || review.identity.item != original.item
                || review.identity.identifier != original.identifier
            {
                return Err(AcquisitionError::Integrity);
            }
        }
        items.push(Opds2ProjectedItem {
            identity_resolution,
            observation,
            publication,
            representations,
        });
    }
    Ok(Some(Opds2ProjectionRecord {
        collection,
        page,
        catalog,
        items,
    }))
}
fn item<'a>(
    raw: &'a ResolvedOpds2Catalog,
    record: &Opds2ProjectionRecord,
    index: usize,
) -> Result<&'a OpdsPublication, AcquisitionError> {
    let publications = collections::publications(raw.catalog(), record.collection)
        .map_err(|_| AcquisitionError::Integrity)?;
    if publications.len() != record.items.len() || raw.record.reference != record.catalog.reference
    {
        return Err(AcquisitionError::Integrity);
    }
    let actual = publications.get(index).ok_or(AcquisitionError::Integrity)?;
    let wanted = record.items.get(index).ok_or(AcquisitionError::Integrity)?;
    let identity = match (&wanted.identity_resolution, actual.identity()) {
        (Opds2ProjectedIdentityResolution::Original, OpdsIdentity::Explicit(v)) => v,
        (Opds2ProjectedIdentityResolution::Reviewed(review), original)
            if review.original_kind.original(original) =>
        {
            &review.identity.identifier
        }
        _ => return Err(AcquisitionError::Integrity),
    };
    let published_at = match actual.publication().state() {
        OpdsPublicationState::Known(t) if t >= 0 => Some(t),
        _ => None,
    };
    if identity != &record.page.observations[index].identifier
        || actual.links().len() != wanted.representations.len()
        || publication(actual.publication().state()) != wanted.publication
        || published_at != record.page.observations[index].published_at
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(actual)
}
pub(super) async fn representation(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: Opds2RepresentationRef,
) -> Result<Option<ResolvedOpds2SourceRepresentation>, AcquisitionError> {
    validate_reference(reference)?;
    let Some(record) = metadata(c, scope, reference.observation.page.cycle).await? else {
        return Ok(None);
    };
    if record.page.reference != reference.observation.page {
        return Ok(None);
    }
    let index = usize::from(reference.observation.ordinal.get()) - 1;
    let Some(row) = record.items.get(index) else {
        return Ok(None);
    };
    if usize::from(reference.ordinal.get()) > row.representations.len() {
        return Ok(None);
    }
    let raw = catalogs::resolve(c, runtime, scope, record.catalog.reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let original = item(&raw, &record, index)?;
    let link = &original.links()[usize::from(reference.ordinal.get()) - 1];
    let source = link
        .address()
        .map(|v| SourceUri::from_owned(v.expose_address().to_owned()))
        .transpose()?;
    Ok(Some(ResolvedOpds2SourceRepresentation {
        reference,
        source,
        media_type: link.media_type().map(str::to_owned),
        original_size: link.original_size(),
        kind: link.kind(),
    }))
}
pub(super) async fn record(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds2ProjectionInput,
) -> Result<Opds2ProjectionSaved, AcquisitionError> {
    super::super::super::feed_runs::require_unowned_cycle(c, scope, input.cycle).await?;
    record_inner(c, runtime, scope, input, None).await
}
pub(super) async fn record_owned(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds2ProjectionInput,
) -> Result<Opds2ProjectionSaved, AcquisitionError> {
    let observed = super::super::super::opds_runs::completed_observed_opds2_cycle(
        c,
        runtime,
        scope,
        input.cycle,
    )
    .await?
    .ok_or(AcquisitionError::Opds2RunInterface)?;
    if observed.catalog.reference != input.catalog {
        return Err(AcquisitionError::Opds2RunConflict);
    }
    record_inner(c, runtime, scope, input, None).await
}
async fn record_inner(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds2ProjectionInput,
    collection: Option<Opds2Collection>,
) -> Result<Opds2ProjectionSaved, AcquisitionError> {
    validate_catalog(input.catalog)?;
    if input.eligibility.len() > 256 {
        return Err(AcquisitionError::InvalidOpds2Projection);
    }
    let snapshot = policy(c, scope, input.cycle).await?;
    if let Some(record) = metadata(c, scope, input.cycle).await? {
        if collections::selected(c, input.cycle, &record.catalog)
            .await?
            .map(|v| v.0)
            != collection
            || record.catalog.reference != input.catalog
            || record.page.observations.len() != input.eligibility.len()
            || record
                .page
                .observations
                .iter()
                .zip(&input.eligibility)
                .any(|(o, w)| o.eligibility != *w)
        {
            return Err(AcquisitionError::Opds2ProjectionConflict);
        }
        return Ok(Opds2ProjectionSaved {
            record,
            replayed: true,
        });
    }
    if snapshot.binding.source != input.catalog.source {
        return Err(AcquisitionError::CycleConflict);
    }
    material::require_plain(c, scope, input.cycle).await?;
    if !interest(c, scope, snapshot.interest.interest.id)
        .await?
        .enabled
    {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds2_pages WHERE interest_id=? AND catalog_source_id=? AND catalog_revision=?)")
        .bind(snapshot.interest.interest.id.get() as i64).bind(input.catalog.source.get() as i64).bind(input.catalog.revision.get() as i64).fetch_one(&mut *c).await?;
    if exists {
        return Err(AcquisitionError::Opds2ProjectionConflict);
    }
    let raw = catalogs::resolve(c, runtime, scope, input.catalog)
        .await?
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    if collection.is_none() && !raw.catalog().groups().is_empty() {
        return Err(AcquisitionError::Opds2ResolutionRequired);
    }
    let publications =
        collections::publications(raw.catalog(), collection.unwrap_or(Opds2Collection::Root))?;
    if publications.len() != input.eligibility.len() {
        return Err(AcquisitionError::InvalidOpds2Projection);
    }
    let mut items = Vec::with_capacity(input.eligibility.len());
    for (index, (publication, eligibility)) in
        publications.iter().zip(&input.eligibility).enumerate()
    {
        let identifier = match publication.identity() {
            OpdsIdentity::Explicit(v) => v.clone(),
            original => {
                let selected = collection.ok_or(AcquisitionError::Opds2ResolutionRequired)?;
                match reviews::projected(
                    c,
                    scope,
                    input.cycle,
                    selected,
                    NonZeroU16::new(index as u16 + 1).ok_or(AcquisitionError::Integrity)?,
                )
                .await?
                {
                    Opds2ProjectedIdentityResolution::Reviewed(review)
                        if review.original_kind.original(original)
                            && review.catalog.reference == input.catalog =>
                    {
                        review.identity.identifier
                    }
                    _ => return Err(AcquisitionError::Opds2ResolutionRequired),
                }
            }
        };
        let published_at = match publication.publication().state() {
            OpdsPublicationState::Known(t) if t >= 0 => Some(t),
            _ => None,
        };
        items.push(RecurringPageItemInput {
            identifier,
            eligibility: *eligibility,
            published_at,
        });
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let page = RecurringPageInput {
        cycle: input.cycle,
        key: DiscoveryPageKey::parse(&match collection {
            None => format!(
                "opds2-root-{}-{}",
                input.catalog.source.get(),
                input.catalog.revision.get()
            ),
            Some(selected) => format!(
                "opds2-collection-{}-{}-{}",
                input.catalog.source.get(),
                input.catalog.revision.get(),
                selected.stored()?
            ),
        })?,
        expected_previous: 0,
        observed_at: now,
        end: DiscoveryPageEnd::Exhausted,
        items,
    };
    // Exhausted is this finite native collection mapping, never provider exhaustion or withdrawal.
    canonical::preflight_record(c, scope, &page).await?;
    bind_mode_inner(c, scope, input.cycle, 0).await?;
    if let Some(collection) = collection {
        collections::record(c, scope, input.cycle, &raw, collection).await?;
    }
    let inserted=sqlx::query("INSERT INTO recurring_opds2_pages(cycle_id,sequence,interest_id,catalog_source_id,catalog_revision,observation_count,recorded_at) VALUES(?,1,?,?,?,?,?)")
        .bind(input.cycle.get() as i64).bind(snapshot.interest.interest.id.get() as i64).bind(input.catalog.source.get() as i64).bind(input.catalog.revision.get() as i64).bind(page.items.len() as i64).bind(now).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    for (index, pubitem) in publications.iter().enumerate() {
        let inserted=sqlx::query("INSERT INTO recurring_opds2_items(cycle_id,sequence,ordinal,representation_count,publication_status) VALUES(?,1,?,?,?)")
            .bind(input.cycle.get() as i64).bind((index+1) as i64).bind(pubitem.links().len() as i64).bind(stored(publication(pubitem.publication().state()))).execute(&mut *c).await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
    }
    let saved = canonical::record(c, scope, page).await?;
    if saved.replayed {
        return Err(AcquisitionError::Integrity);
    }
    let record = metadata(c, scope, input.cycle)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if record.catalog.reference != input.catalog || record.items.len() != input.eligibility.len() {
        return Err(AcquisitionError::Integrity);
    }
    for index in 0..record.items.len() {
        item(&raw, &record, index)?;
    }
    Ok(Opds2ProjectionSaved {
        record,
        replayed: false,
    })
}

pub(super) async fn record_owned_collection(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds2ProjectionInput,
    collection: Opds2Collection,
) -> Result<Opds2ProjectionSaved, AcquisitionError> {
    collection.stored()?;
    let observed = super::super::super::opds_runs::completed_observed_opds2_cycle(
        c,
        runtime,
        scope,
        input.cycle,
    )
    .await?
    .ok_or(AcquisitionError::Opds2RunInterface)?;
    if observed.catalog.reference != input.catalog {
        return Err(AcquisitionError::Opds2RunConflict);
    }
    record_inner(c, runtime, scope, input, Some(collection)).await
}
