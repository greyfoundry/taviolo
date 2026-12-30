//! Whole original XML entry mapping, distinct from transport and acquisition authority.
use super::super::pages as canonical;
use super::*;
use crate::{
    adapters::sources::opds::{Opds12Entry, OpdsIdentity, OpdsPublicationState},
    persistence::acquisitions::{
        RecurringOpds12RunId, ResolvedOpds12Document, cycles::sources::opds12_document as documents,
    },
};

type RawPage = (i64, i64, i64, i64, Option<i64>);
pub(super) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<Opds12ProjectionRecord>, AcquisitionError> {
    let snapshot = policy(c, scope, cycle).await?;
    let row:Option<RawPage>=sqlx::query_as("SELECT interest_id,document_source,document_revision,observation_count,run_id FROM recurring_opds12_pages WHERE cycle_id=? AND sequence=1")
        .bind(cycle.get() as i64).fetch_optional(&mut *c).await?;
    let Some((interest, source, revision, count, run_id)) = row else {
        return Ok(None);
    };
    if interest != snapshot.interest.interest.id.get() as i64
        || source != snapshot.binding.source.get() as i64
        || revision <= 0
        || !(0..=256).contains(&count)
    {
        return Err(AcquisitionError::Integrity);
    }
    let document = documents::metadata(
        c,
        scope,
        Opds12DocumentRef {
            source: snapshot.binding.source,
            revision: NonZeroU64::new(revision as u64).ok_or(AcquisitionError::Integrity)?,
        },
    )
    .await?
    .ok_or(AcquisitionError::Integrity)?;
    if i64::from(document.entries) != count {
        return Err(AcquisitionError::Integrity);
    }
    let owned:Option<(i64,i64,i64)>=sqlx::query_as("SELECT r.id,o.document_source,o.document_revision FROM recurring_opds12_runs r JOIN recurring_opds12_observations o ON o.run_id=r.id JOIN recurring_opds12_observation_links l ON l.run_id=o.run_id AND l.generation=o.generation WHERE r.cycle_id=? AND r.phase=4")
        .bind(cycle.get() as i64).fetch_optional(&mut *c).await?;
    let has_run: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds12_runs WHERE cycle_id=?)")
            .bind(cycle.get() as i64)
            .fetch_one(&mut *c)
            .await?;
    if match run_id {
        Some(id) => id <= 0 || owned != Some((id, source, revision)),
        None => has_run,
    } {
        return Err(AcquisitionError::Integrity);
    }
    let reference = DiscoveryPageRef {
        cycle,
        sequence: NonZeroU64::MIN,
    };
    let page = canonical::inspect(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let rows:Vec<(i64,i64,i64,i64)>=sqlx::query_as("SELECT ordinal,entry_kind,representation_count,publication_status FROM recurring_opds12_items WHERE cycle_id=? AND sequence=1 ORDER BY ordinal LIMIT 257").bind(cycle.get() as i64).fetch_all(&mut *c).await?;
    if page.observations.len() != count as usize || rows.len() != count as usize {
        return Err(AcquisitionError::Integrity);
    }
    let mut items = Vec::with_capacity(rows.len());
    for (index, (ordinal, kind, links, status)) in rows.into_iter().enumerate() {
        if ordinal != (index + 1) as i64 || !(0..=64).contains(&links) {
            return Err(AcquisitionError::Integrity);
        }
        let publication = mapping::load(status)?;
        if (publication == Opds12PublicationStatus::KnownNative)
            != page.observations[index].published_at.is_some()
        {
            return Err(AcquisitionError::Integrity);
        }
        let observation = RecurringObservationRef {
            page: reference,
            ordinal: NonZeroU16::new(ordinal as u16).ok_or(AcquisitionError::Integrity)?,
        };
        let representations = (1..=links)
            .map(|ordinal| {
                Ok(Opds12RepresentationRef {
                    observation,
                    ordinal: NonZeroU8::new(ordinal as u8).ok_or(AcquisitionError::Integrity)?,
                })
            })
            .collect::<Result<Vec<_>, AcquisitionError>>()?;
        let identity_resolution = reviews::projected(c, scope, cycle, observation.ordinal).await?;
        if let Opds12ProjectedIdentityResolution::Reviewed(review) = &identity_resolution {
            let actual = &page.observations[index];
            if review.document.reference != document.reference
                || review.identity.id != actual.identity
                || review.identity.item != actual.item
                || review.identity.identifier != actual.identifier
            {
                return Err(AcquisitionError::Integrity);
            }
        }
        items.push(Opds12ProjectedItem {
            identity_resolution,
            observation,
            kind: mapping::load_kind(kind)?,
            publication,
            representations,
        });
    }
    Ok(Some(Opds12ProjectionRecord {
        page,
        document,
        items,
    }))
}
fn original<'a>(
    raw: &'a ResolvedOpds12Document,
    record: &Opds12ProjectionRecord,
    index: usize,
) -> Result<&'a Opds12Entry, AcquisitionError> {
    if raw.record.reference != record.document.reference
        || raw.observation().entries().len() != record.items.len()
    {
        return Err(AcquisitionError::Integrity);
    }
    let actual = raw
        .observation()
        .entries()
        .get(index)
        .ok_or(AcquisitionError::Integrity)?;
    let item = record.items.get(index).ok_or(AcquisitionError::Integrity)?;
    let observed = record
        .page
        .observations
        .get(index)
        .ok_or(AcquisitionError::Integrity)?;
    let identifier = match (actual.identity(), &item.identity_resolution) {
        (OpdsIdentity::Explicit(value), Opds12ProjectedIdentityResolution::Original) => value,
        (value, Opds12ProjectedIdentityResolution::Reviewed(review))
            if review.original_kind.original(value)
                && review.document.reference == record.document.reference
                && review.identity.id == observed.identity
                && review.identity.item == observed.item =>
        {
            &review.identity.identifier
        }
        _ => return Err(AcquisitionError::Integrity),
    };
    let published_at = match actual.publication().state() {
        OpdsPublicationState::Known(t) if t >= 0 => Some(t),
        _ => None,
    };
    if identifier != &observed.identifier
        || actual.kind() != item.kind
        || actual.links().len() != item.representations.len()
        || mapping::publication(actual.publication().state()) != item.publication
        || published_at != observed.published_at
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(actual)
}
pub(super) async fn representation(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: Opds12RepresentationRef,
) -> Result<Option<ResolvedOpds12Representation>, AcquisitionError> {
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
    let raw = documents::resolve(c, runtime, scope, record.document.reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let link = &original(&raw, &record, index)?.links()[usize::from(reference.ordinal.get()) - 1];
    Ok(Some(ResolvedOpds12Representation {
        reference,
        source: link
            .address()
            .map(|v| SourceUri::from_owned(v.expose_address().to_owned()))
            .transpose()?,
        media_type: link.media_type().map(str::to_owned),
        length: link.length_state(),
        kind: link.kind(),
    }))
}
pub(in crate::persistence) async fn record(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: Opds12ProjectionInput,
    run: Option<RecurringOpds12RunId>,
) -> Result<Opds12ProjectionSaved, AcquisitionError> {
    validate(&input)?;
    let snapshot = policy(c, scope, input.cycle).await?;
    if let Some(record) = metadata(c, scope, input.cycle).await? {
        if record.document.reference != input.document
            || record.page.observations.len() != input.eligibility.len()
            || record
                .page
                .observations
                .iter()
                .zip(&input.eligibility)
                .any(|(o, e)| o.eligibility != *e)
        {
            return Err(AcquisitionError::Opds12ProjectionConflict);
        }
        return Ok(Opds12ProjectionSaved {
            record,
            replayed: true,
        });
    }
    if snapshot.binding.source != input.document.source {
        return Err(AcquisitionError::CycleConflict);
    }
    material::require_plain(c, scope, input.cycle).await?;
    if !interest(c, scope, snapshot.interest.interest.id)
        .await?
        .enabled
    {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    let used:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_opds12_pages WHERE interest_id=? AND document_source=? AND document_revision=?)")
        .bind(snapshot.interest.interest.id.get()as i64).bind(input.document.source.get()as i64).bind(input.document.revision.get()as i64).fetch_one(&mut *c).await?;
    if used {
        return Err(AcquisitionError::Opds12ProjectionConflict);
    }
    let raw = documents::resolve(c, runtime, scope, input.document)
        .await?
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    let entries = raw.observation().entries();
    if entries.len() != input.eligibility.len() {
        return Err(AcquisitionError::InvalidOpds12Projection);
    }
    let mut items = Vec::with_capacity(entries.len());
    for (index, (entry, eligibility)) in entries.iter().zip(&input.eligibility).enumerate() {
        let resolution = match run {
            Some(_) => {
                reviews::projected(
                    c,
                    scope,
                    input.cycle,
                    NonZeroU16::new(index as u16 + 1).ok_or(AcquisitionError::Integrity)?,
                )
                .await?
            }
            None => Opds12ProjectedIdentityResolution::Original,
        };
        let identifier = match (entry.identity(), resolution) {
            (OpdsIdentity::Explicit(value), Opds12ProjectedIdentityResolution::Original) => {
                value.clone()
            }
            (value, Opds12ProjectedIdentityResolution::Reviewed(review))
                if review.original_kind.original(value)
                    && review.document.reference == input.document =>
            {
                review.identity.identifier
            }
            _ => return Err(AcquisitionError::Opds12ResolutionRequired),
        };
        items.push(RecurringPageItemInput {
            identifier,
            eligibility: *eligibility,
            published_at: match entry.publication().state() {
                OpdsPublicationState::Known(t) if t >= 0 => Some(t),
                _ => None,
            },
        });
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let page = RecurringPageInput {
        cycle: input.cycle,
        key: DiscoveryPageKey::parse(&format!(
            "opds12-document-{}-{}",
            input.document.source.get(),
            input.document.revision.get()
        ))?,
        expected_previous: 0,
        observed_at: now,
        // A finite native mapping ends here; this says nothing about provider exhaustion.
        end: DiscoveryPageEnd::Exhausted,
        items,
    };
    canonical::preflight_record(c, scope, &page).await?;
    let inserted=sqlx::query("INSERT INTO recurring_opds12_pages(cycle_id,sequence,interest_id,document_source,document_revision,observation_count,run_id,recorded_at)VALUES(?,1,?,?,?,?,?,?)")
        .bind(input.cycle.get()as i64).bind(snapshot.interest.interest.id.get()as i64).bind(input.document.source.get()as i64).bind(input.document.revision.get()as i64).bind(entries.len()as i64).bind(run.map(|v|v.get()as i64)).bind(now).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    for (index, entry) in entries.iter().enumerate() {
        let inserted=sqlx::query("INSERT INTO recurring_opds12_items(cycle_id,sequence,ordinal,entry_kind,representation_count,publication_status)VALUES(?,1,?,?,?,?)")
            .bind(input.cycle.get()as i64).bind(index as i64+1).bind(mapping::kind(entry.kind())).bind(entry.links().len()as i64).bind(mapping::stored(mapping::publication(entry.publication().state()))).execute(&mut *c).await?;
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
    if record.document.reference != input.document
        || record.items.len() != input.eligibility.len()
        || record
            .page
            .observations
            .iter()
            .zip(&input.eligibility)
            .any(|(o, e)| o.eligibility != *e)
    {
        return Err(AcquisitionError::Integrity);
    }
    for index in 0..record.items.len() {
        original(&raw, &record, index)?;
    }
    Ok(Opds12ProjectionSaved {
        record,
        replayed: false,
    })
}
