//! Same-transaction source companions and explicit metadata/private resolution.
use super::super::pages as base;
use super::*;
use crate::persistence::acquisitions::SourceUri;

pub(super) async fn adapter(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<SourceAdapterTag>, AcquisitionError> {
    policy(c, scope, cycle).await?;
    let value:Option<Option<String>>=sqlx::query_scalar("SELECT CASE WHEN length(CAST(adapter_tag AS BLOB)) BETWEEN 1 AND 64 THEN adapter_tag END FROM recurring_source_modes WHERE cycle_id=?").bind(cycle.get() as i64).fetch_optional(c).await?;
    value
        .map(|s| {
            SourceAdapterTag::parse(&s.ok_or(AcquisitionError::Integrity)?)
                .map_err(|_| AcquisitionError::Integrity)
        })
        .transpose()
}
pub(super) async fn require_plain(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    super::super::opds12::require_absent(c, scope, cycle).await?;
    super::super::opds::require_absent(c, scope, cycle).await?;
    if adapter(c, scope, cycle).await?.is_some() {
        return Err(AcquisitionError::SourceMaterialInterface);
    }
    Ok(())
}
fn status(input: &SourcePublicationInput) -> SourcePublicationStatus {
    match (input.raw.is_some(), input.unix_seconds) {
        (false, None) => SourcePublicationStatus::Missing,
        (_, Some(t)) if t >= 0 => SourcePublicationStatus::KnownNative,
        (_, Some(_)) => SourcePublicationStatus::KnownOutsideNative,
        _ => SourcePublicationStatus::Unrecognized,
    }
}
fn stored(value: SourcePublicationStatus) -> i64 {
    match value {
        SourcePublicationStatus::Missing => 0,
        SourcePublicationStatus::Unrecognized => 1,
        SourcePublicationStatus::KnownNative => 2,
        SourcePublicationStatus::KnownOutsideNative => 3,
    }
}
fn load(value: i64) -> Result<SourcePublicationStatus, AcquisitionError> {
    match value {
        0 => Ok(SourcePublicationStatus::Missing),
        1 => Ok(SourcePublicationStatus::Unrecognized),
        2 => Ok(SourcePublicationStatus::KnownNative),
        3 => Ok(SourcePublicationStatus::KnownOutsideNative),
        _ => Err(AcquisitionError::Integrity),
    }
}
pub(in crate::persistence) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: DiscoveryPageRef,
) -> Result<Option<RecurringSourcePageRecord>, AcquisitionError> {
    let Some(adapter) = adapter(c, scope, reference.cycle).await? else {
        return Ok(None);
    };
    let Some(page) = base::inspect(c, scope, reference).await? else {
        return Ok(None);
    };
    let (count,has):(i64,i64)=sqlx::query_as("SELECT observation_count,has_continuation FROM recurring_source_pages WHERE cycle_id=? AND sequence=?").bind(reference.cycle.get() as i64).bind(reference.sequence.get() as i64).fetch_optional(&mut *c).await?.ok_or(AcquisitionError::Integrity)?;
    if count != page.observations.len() as i64 || !(0..=1).contains(&has) {
        return Err(AcquisitionError::Integrity);
    }
    let rows:Vec<(i64,i64,i64)>=sqlx::query_as("SELECT ordinal,representation_count,publication_status FROM recurring_source_items WHERE cycle_id=? AND sequence=? ORDER BY ordinal LIMIT 257").bind(reference.cycle.get() as i64).bind(reference.sequence.get() as i64).fetch_all(c).await?;
    if rows.len() != page.observations.len() {
        return Err(AcquisitionError::Integrity);
    }
    let mut items = Vec::with_capacity(rows.len());
    for (index, (ordinal, reps, pub_status)) in rows.into_iter().enumerate() {
        if ordinal != (index + 1) as i64 || !(0..=16).contains(&reps) {
            return Err(AcquisitionError::Integrity);
        }
        let publication = load(pub_status)?;
        if (publication == SourcePublicationStatus::KnownNative)
            != page.observations[index].published_at.is_some()
        {
            return Err(AcquisitionError::Integrity);
        }
        let observation = RecurringObservationRef {
            page: reference,
            ordinal: NonZeroU16::new(ordinal as u16).ok_or(AcquisitionError::Integrity)?,
        };
        let representations = (1..=reps)
            .map(|n| {
                Ok(SourceRepresentationRef {
                    observation,
                    ordinal: NonZeroU8::new(n as u8).ok_or(AcquisitionError::Integrity)?,
                })
            })
            .collect::<Result<Vec<_>, AcquisitionError>>()?;
        items.push(SourceItemMaterialRecord {
            observation,
            representations,
            publication,
        });
    }
    Ok(Some(RecurringSourcePageRecord {
        page,
        adapter,
        has_continuation: has == 1,
        items,
    }))
}
async fn header_body(
    c: &mut SqliteConnection,
    reference: DiscoveryPageRef,
) -> Result<Vec<u8>, AcquisitionError> {
    let value:Option<Option<Vec<u8>>>=sqlx::query_scalar("SELECT CASE WHEN typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808 THEN body END FROM recurring_source_pages WHERE cycle_id=? AND sequence=?").bind(reference.cycle.get() as i64).bind(reference.sequence.get() as i64).fetch_optional(c).await?;
    value.flatten().ok_or(AcquisitionError::Integrity)
}
async fn item_body(
    c: &mut SqliteConnection,
    reference: RecurringObservationRef,
) -> Result<Vec<u8>, AcquisitionError> {
    let value:Option<Option<Vec<u8>>>=sqlx::query_scalar("SELECT CASE WHEN typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808 THEN body END FROM recurring_source_items WHERE cycle_id=? AND sequence=? AND ordinal=?").bind(reference.page.cycle.get() as i64).bind(reference.page.sequence.get() as i64).bind(reference.ordinal.get() as i64).fetch_optional(c).await?;
    value.flatten().ok_or(AcquisitionError::Integrity)
}
pub(super) async fn document(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: DiscoveryPageRef,
) -> Result<Option<ResolvedSourceDocument>, AcquisitionError> {
    let Some(meta) = metadata(c, scope, reference).await? else {
        return Ok(None);
    };
    let state = runtime.ensure(c).await?;
    let body = header_body(c, reference).await?;
    let decoded = codec::document(runtime, &state, scope, reference, &meta.adapter, &body)?;
    if decoded.continuation.is_some() != meta.has_continuation {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(decoded))
}
async fn item(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    meta: &RecurringSourcePageRecord,
    index: usize,
) -> Result<SourceItemMaterialInput, AcquisitionError> {
    let reference = meta
        .items
        .get(index)
        .ok_or(AcquisitionError::Integrity)?
        .observation;
    let state = runtime.ensure(c).await?;
    let body = item_body(c, reference).await?;
    let value = codec::item(runtime, &state, scope, reference, &body)?;
    if value.representations.len() != meta.items[index].representations.len()
        || status(&value.publication) != meta.items[index].publication
        || value.publication.unix_seconds.filter(|v| *v >= 0)
            != meta.page.observations[index].published_at
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(value)
}
pub(super) async fn representation(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: SourceRepresentationRef,
) -> Result<Option<ResolvedSourceRepresentation>, AcquisitionError> {
    let Some(meta) = metadata(c, scope, reference.observation.page).await? else {
        return Ok(None);
    };
    let index = reference.observation.ordinal.get() as usize - 1;
    let Some(row) = meta.items.get(index) else {
        return Ok(None);
    };
    let selected = reference.ordinal.get() as usize - 1;
    if selected >= row.representations.len() {
        return Ok(None);
    }
    let mut value = item(c, runtime, scope, &meta, index).await?;
    let chosen = value.representations.remove(selected);
    Ok(Some(ResolvedSourceRepresentation {
        reference,
        source: chosen.source,
        media_type: chosen.media_type,
        declared_length: chosen.declared_length,
    }))
}
fn same_uri(a: &SourceUri, b: &SourceUri) -> bool {
    a.expose_secret() == b.expose_secret()
}
fn same_optional(a: Option<&SourceUri>, b: Option<&SourceUri>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_uri(a, b),
        (None, None) => true,
        _ => false,
    }
}
async fn same_material(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    meta: &RecurringSourcePageRecord,
    input: &RecurringSourcePageInput,
) -> Result<bool, AcquisitionError> {
    if meta.adapter != input.adapter || meta.items.len() != input.items.len() {
        return Ok(false);
    }
    let d = document(c, runtime, scope, meta.page.reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if !same_uri(&d.document, &input.document)
        || !same_optional(d.continuation.as_ref(), input.continuation.as_ref())
    {
        return Ok(false);
    }
    for (index, wanted) in input.items.iter().enumerate() {
        let actual = item(c, runtime, scope, meta, index).await?;
        if actual.publication.raw != wanted.publication.raw
            || actual.publication.unix_seconds != wanted.publication.unix_seconds
            || actual.representations.len() != wanted.representations.len()
        {
            return Ok(false);
        }
        for (a, b) in actual.representations.iter().zip(&wanted.representations) {
            if !same_uri(&a.source, &b.source)
                || a.media_type != b.media_type
                || a.declared_length != b.declared_length
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
pub(in crate::persistence) async fn record(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringSourcePageInput,
) -> Result<RecurringSourcePageSaved, AcquisitionError> {
    validate(&input)?;
    let reference = super::super::super::pages::reference(
        input.page.cycle,
        input.page.expected_previous as i64 + 1,
    )?;
    if base::preflight_record(c, scope, &input.page)
        .await?
        .is_some()
    {
        let record = metadata(c, scope, reference)
            .await?
            .ok_or(AcquisitionError::SourceMaterialInterface)?;
        if !same_material(c, runtime, scope, &record, &input).await? {
            return Err(AcquisitionError::DiscoveryPageConflict);
        }
        return Ok(RecurringSourcePageSaved {
            record,
            replayed: true,
        });
    }
    let current = adapter(c, scope, input.page.cycle).await?;
    if current.as_ref().is_some_and(|tag| tag != &input.adapter) {
        return Err(AcquisitionError::DiscoveryPageConflict);
    }
    if current.is_none() {
        let legacy:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=?) OR EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=?) OR EXISTS(SELECT 1 FROM discovery_cycle_items WHERE cycle_id=?)").bind(input.page.cycle.get() as i64).bind(input.page.cycle.get() as i64).bind(input.page.cycle.get() as i64).fetch_one(&mut *c).await?;
        if legacy {
            return Err(AcquisitionError::SourceMaterialInterface);
        }
    }
    let state = runtime.ensure(c).await?;
    let encoded = codec::prepare(
        &input,
        &codec::Binding::actual(state.material, scope, reference),
    )?;
    let header = runtime.key()?.seal(&encoded.header)?;
    let mut bodies = Vec::with_capacity(encoded.items.len());
    for bytes in &encoded.items {
        bodies.push(runtime.key()?.seal(bytes)?);
    }
    if current.is_none() {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        if now < 0 {
            return Err(AcquisitionError::Clock);
        }
        let r = sqlx::query(
            "INSERT INTO recurring_source_modes(cycle_id,adapter_tag,created_at) VALUES(?,?,?)",
        )
        .bind(input.page.cycle.get() as i64)
        .bind(input.adapter.expose_tag())
        .bind(now)
        .execute(&mut *c)
        .await?;
        if r.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
    }
    let r=sqlx::query("INSERT INTO recurring_source_pages(cycle_id,sequence,observation_count,has_continuation,body) VALUES(?,?,?,?,?)").bind(reference.cycle.get() as i64).bind(reference.sequence.get() as i64).bind(input.items.len() as i64).bind(i64::from(input.continuation.is_some())).bind(header).execute(&mut *c).await?;
    if r.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    for (index, (source, body)) in input.items.iter().zip(bodies).enumerate() {
        let r=sqlx::query("INSERT INTO recurring_source_items(cycle_id,sequence,ordinal,representation_count,publication_status,body) VALUES(?,?,?,?,?,?)").bind(reference.cycle.get() as i64).bind(reference.sequence.get() as i64).bind((index+1) as i64).bind(source.representations.len() as i64).bind(stored(status(&source.publication))).bind(body).execute(&mut *c).await?;
        if r.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
    }
    let page = base::record(c, scope, input.page.clone()).await?;
    if page.replayed || page.page.reference != reference {
        return Err(AcquisitionError::Integrity);
    }
    let record = metadata(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if !same_material(c, runtime, scope, &record, &input).await? {
        return Err(AcquisitionError::Integrity);
    }
    Ok(RecurringSourcePageSaved {
        record,
        replayed: false,
    })
}
