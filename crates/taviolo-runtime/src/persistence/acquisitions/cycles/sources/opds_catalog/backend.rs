//! Complete source-level custody through the existing held acquisition transaction.
use super::*;
use crate::{adapters::sources::opds::parse_catalog, persistence::acquisitions::MAX_CIPHERTEXT};

fn navigation(value: OpdsNavigationState) -> i64 {
    match value {
        OpdsNavigationState::Absent => 0,
        OpdsNavigationState::Resolved => 1,
        OpdsNavigationState::RequiresResolution => 2,
    }
}
fn load_navigation(value: i64) -> Result<OpdsNavigationState, AcquisitionError> {
    match value {
        0 => Ok(OpdsNavigationState::Absent),
        1 => Ok(OpdsNavigationState::Resolved),
        2 => Ok(OpdsNavigationState::RequiresResolution),
        _ => Err(AcquisitionError::Integrity),
    }
}
async fn head(
    c: &mut SqliteConnection,
    source: DiscoverySourceId,
) -> Result<Option<NonZeroU64>, AcquisitionError> {
    let row: Option<i64> = sqlx::query_scalar(
        "SELECT current_revision FROM discovery_opds2_catalog_heads WHERE source_id=?",
    )
    .bind(source.get() as i64)
    .fetch_optional(c)
    .await?;
    row.map(|v| {
        u64::try_from(v)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(AcquisitionError::Integrity)
    })
    .transpose()
}
type Stored = (i64, i64, i64, i64, i64, i64, i64, i64, i64);
pub(super) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: Opds2CatalogRef,
) -> Result<Option<Opds2CatalogRecord>, AcquisitionError> {
    validate_revision(reference.revision.get())?;
    if read_source(c, scope, reference.source).await?.is_none() {
        return Ok(None);
    }
    let row: Option<Stored> = sqlx::query_as("SELECT c.configuration_revision,c.origin,c.byte_count,c.part_count,c.root_publications,c.publications,c.groups,c.continuation,c.recorded_at FROM discovery_opds2_catalogs c JOIN discovery_opds2_catalog_completions a ON a.source_id=c.source_id AND a.revision=c.revision WHERE c.source_id=? AND c.revision=?")
        .bind(reference.source.get() as i64).bind(reference.revision.get() as i64).fetch_optional(&mut *c).await?;
    let Some((configuration, origin, bytes, parts, root, total, groups, next, recorded_at)) = row
    else {
        return Ok(None);
    };
    if origin != 0
        || !(1..=MAX_CATALOG_BYTES as i64).contains(&bytes)
        || parts != codec::parts(bytes as usize) as i64
        || !(0..=256).contains(&root)
        || !(root..=256).contains(&total)
        || !(0..=64).contains(&groups)
        || recorded_at < 0
    {
        return Err(AcquisitionError::Integrity);
    }
    let configuration = Opds2SourceConfigurationRef {
        source: reference.source,
        revision: u64::try_from(configuration)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(AcquisitionError::Integrity)?,
    };
    let pinned = super::super::opds_configuration::metadata(c, scope, configuration)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if bytes > i64::from(pinned.limits.max_bytes())
        || total > i64::from(pinned.limits.max_publications())
    {
        return Err(AcquisitionError::Integrity);
    }
    let actual: (i64,i64,i64,i64,i64) = sqlx::query_as("SELECT count(*),coalesce(sum(raw_length),0),coalesce(min(ordinal),0),coalesce(max(ordinal),0),coalesce(sum(CASE WHEN raw_length=min(4096,?-4096*(ordinal-1)) AND typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808 THEN 1 ELSE 0 END),0) FROM discovery_opds2_catalog_parts WHERE source_id=? AND revision=?")
        .bind(bytes).bind(reference.source.get() as i64).bind(reference.revision.get() as i64).fetch_one(&mut *c).await?;
    if actual != (parts, bytes, 1, parts, parts) {
        return Err(AcquisitionError::Integrity);
    }
    let current = head(c, reference.source)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if current < reference.revision {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(Opds2CatalogRecord {
        reference,
        configuration,
        origin: Opds2CatalogOrigin::Supplied,
        byte_count: bytes as u32,
        root_publications: root as u16,
        publications: total as u16,
        groups: groups as u8,
        continuation: load_navigation(next)?,
        recorded_at,
        current: current == reference.revision,
    }))
}
fn summary(catalog: &OpdsCatalog) -> (u16, u16, u8, OpdsNavigationState) {
    let root = catalog.publications().len();
    let total = root
        + catalog
            .groups()
            .iter()
            .map(|g| g.publications().len())
            .sum::<usize>();
    (
        root as u16,
        total as u16,
        catalog.groups().len() as u8,
        catalog.continuation_state(),
    )
}
fn record_summary(record: Opds2CatalogRecord) -> (u16, u16, u8, OpdsNavigationState) {
    (
        record.root_publications,
        record.publications,
        record.groups,
        record.continuation,
    )
}
pub(super) async fn resolve(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: Opds2CatalogRef,
) -> Result<Option<ResolvedOpds2Catalog>, AcquisitionError> {
    let Some(record) = metadata(c, scope, reference).await? else {
        return Ok(None);
    };
    let pinned = super::super::opds_configuration::metadata(c, scope, record.configuration)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let state = runtime.ensure(c).await?;
    let binding = codec::Binding::actual(state.material, scope, record);
    let body: Option<Vec<u8>> = sqlx::query_scalar("SELECT CASE WHEN typeof(body)='blob' AND length(body) BETWEEN 41 AND ? THEN body END FROM discovery_opds2_catalogs WHERE source_id=? AND revision=?")
        .bind(MAX_CIPHERTEXT as i64).bind(reference.source.get() as i64).bind(reference.revision.get() as i64).fetch_one(&mut *c).await?;
    let document =
        codec::open_header(runtime, &binding, &body.ok_or(AcquisitionError::Integrity)?)?;
    let rows: Vec<(i64,i64,Option<Vec<u8>>)> = sqlx::query_as("SELECT ordinal,raw_length,CASE WHEN typeof(body)='blob' AND length(body) BETWEEN 41 AND ? THEN body END FROM discovery_opds2_catalog_parts WHERE source_id=? AND revision=? ORDER BY ordinal LIMIT 1025")
        .bind(MAX_CIPHERTEXT as i64).bind(reference.source.get() as i64).bind(reference.revision.get() as i64).fetch_all(c).await?;
    if rows.len() != codec::parts(record.byte_count as usize) {
        return Err(AcquisitionError::Integrity);
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(record.byte_count as usize));
    for (index, (ordinal, raw_length, body)) in rows.into_iter().enumerate() {
        let expected = PART_BYTES.min(record.byte_count as usize - bytes.len());
        if ordinal != (index + 1) as i64 || raw_length != expected as i64 {
            return Err(AcquisitionError::Integrity);
        }
        let part = codec::open_part(
            runtime,
            &binding,
            ordinal as u16,
            &body.ok_or(AcquisitionError::Integrity)?,
            expected,
        )?;
        bytes.extend_from_slice(&part);
    }
    if bytes.len() != record.byte_count as usize {
        return Err(AcquisitionError::Integrity);
    }
    let catalog = parse_catalog(&bytes, document.expose_secret(), pinned.limits)
        .map_err(|_| AcquisitionError::Integrity)?;
    if summary(&catalog) != record_summary(record) {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(ResolvedOpds2Catalog {
        record,
        document,
        bytes,
        catalog,
    }))
}
async fn record(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    expected: u64,
    input: Opds2CatalogInput,
) -> Result<Opds2CatalogSaved, AcquisitionError> {
    validate_expected(expected)?;
    let source = input.configuration.source;
    if read_source(c, scope, source).await?.is_none() {
        return Err(AcquisitionError::SourceConflict);
    }
    let reference = Opds2CatalogRef {
        source,
        revision: NonZeroU64::new(expected + 1).ok_or(AcquisitionError::InvalidOpds2Catalog)?,
    };
    // Original full-input replay precedes mutable head/current-input checks.
    if let Some(original) = resolve(c, runtime, scope, reference).await? {
        if original.record.configuration != input.configuration
            || original.document.expose_secret() != input.document.expose_secret()
            || original.private_bytes() != input.bytes.as_slice()
        {
            return Err(AcquisitionError::Opds2CatalogConflict);
        }
        return Ok(Opds2CatalogSaved {
            catalog: original.record,
            replayed: true,
        });
    }
    if head(c, source).await?.map_or(0, NonZeroU64::get) != expected {
        return Err(AcquisitionError::Opds2CatalogConflict);
    }
    let pinned = super::super::opds_configuration::metadata(c, scope, input.configuration)
        .await?
        .ok_or(AcquisitionError::SourceConfigurationConflict)?;
    let parsed = parse_catalog(&input.bytes, input.document.expose_secret(), pinned.limits)
        .map_err(|_| AcquisitionError::InvalidOpds2Catalog)?;
    let (root, total, groups, next) = summary(&parsed);
    drop(parsed);
    let recorded_at = time::OffsetDateTime::now_utc().unix_timestamp();
    if recorded_at < 0 {
        return Err(AcquisitionError::Clock);
    }
    let record = Opds2CatalogRecord {
        reference,
        configuration: input.configuration,
        origin: Opds2CatalogOrigin::Supplied,
        byte_count: input.bytes.len() as u32,
        root_publications: root,
        publications: total,
        groups,
        continuation: next,
        recorded_at,
        current: true,
    };
    let state = runtime.ensure(c).await?;
    let binding = codec::Binding::actual(state.material, scope, record);
    let header = codec::header(&binding, &input.document)?;
    let body = runtime.key()?.seal(&header)?;
    let inserted = sqlx::query("INSERT INTO discovery_opds2_catalogs(source_id,revision,configuration_revision,origin,byte_count,part_count,root_publications,publications,groups,continuation,body,recorded_at) VALUES(?,?,?,0,?,?,?,?,?,?,?,?)")
        .bind(source.get() as i64).bind(reference.revision.get() as i64).bind(input.configuration.revision.get() as i64)
        .bind(i64::from(record.byte_count)).bind(codec::parts(input.bytes.len()) as i64).bind(i64::from(root)).bind(i64::from(total)).bind(i64::from(groups)).bind(navigation(next)).bind(body).bind(recorded_at).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    for (index, part) in input.bytes.chunks(PART_BYTES).enumerate() {
        let ordinal = (index + 1) as u16;
        let plain = codec::part(&binding, ordinal, part)?;
        let body = runtime.key()?.seal(&plain)?;
        let inserted = sqlx::query("INSERT INTO discovery_opds2_catalog_parts(source_id,revision,ordinal,raw_length,body) VALUES(?,?,?,?,?)")
            .bind(source.get() as i64).bind(reference.revision.get() as i64).bind(i64::from(ordinal)).bind(part.len() as i64).bind(body).execute(&mut *c).await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
    }
    let inserted = sqlx::query(
        "INSERT INTO discovery_opds2_catalog_completions(source_id,revision) VALUES(?,?)",
    )
    .bind(source.get() as i64)
    .bind(reference.revision.get() as i64)
    .execute(&mut *c)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let original = resolve(c, runtime, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if original.record != record
        || original.private_bytes() != input.bytes.as_slice()
        || original.document.expose_secret() != input.document.expose_secret()
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Opds2CatalogSaved {
        catalog: record,
        replayed: false,
    })
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: CatalogOperation,
) -> Result<CatalogOutcome, AcquisitionError> {
    match op {
        CatalogOperation::Record {
            scope,
            expected,
            input,
        } => record(c, runtime, scope, expected, input)
            .await
            .map(CatalogOutcome::Saved),
        CatalogOperation::Inspect { scope, reference } => metadata(c, scope, reference)
            .await
            .map(CatalogOutcome::Record),
        CatalogOperation::Resolve { scope, reference } => resolve(c, runtime, scope, reference)
            .await
            .map(|v| CatalogOutcome::Resolved(v.map(Box::new))),
        CatalogOperation::Head { scope, source } => {
            if read_source(c, scope, source).await?.is_none() {
                return Ok(CatalogOutcome::Record(None));
            }
            let Some(revision) = head(c, source).await? else {
                return Ok(CatalogOutcome::Record(None));
            };
            Ok(CatalogOutcome::Record(Some(
                metadata(c, scope, Opds2CatalogRef { source, revision })
                    .await?
                    .ok_or(AcquisitionError::Integrity)?,
            )))
        }
    }
}
