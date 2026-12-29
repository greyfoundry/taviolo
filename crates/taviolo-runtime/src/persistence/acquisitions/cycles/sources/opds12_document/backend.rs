//! Complete source-level custody through the existing held acquisition transaction.
use super::*;
use crate::{adapters::sources::opds::parse_opds12, persistence::acquisitions::MAX_CIPHERTEXT};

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
        "SELECT current_revision FROM discovery_opds12_document_heads WHERE source_id=?",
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
type Stored = (i64, i64, i64, i64, i64, i64, i64, i64);
pub(super) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: Opds12DocumentRef,
) -> Result<Option<Opds12DocumentRecord>, AcquisitionError> {
    validate_revision(reference.revision.get())?;
    if read_source(c, scope, reference.source).await?.is_none() {
        return Ok(None);
    }
    let row: Option<Stored> = sqlx::query_as("SELECT c.configuration_revision,c.origin,c.byte_count,c.part_count,c.document_kind,c.entries,c.continuation,c.recorded_at FROM discovery_opds12_documents c JOIN discovery_opds12_document_completions a ON a.source_id=c.source_id AND a.revision=c.revision WHERE c.source_id=? AND c.revision=?")
        .bind(reference.source.get() as i64).bind(reference.revision.get() as i64).fetch_optional(&mut *c).await?;
    let Some((configuration, origin, bytes, parts, kind, entries, next, recorded_at)) = row else {
        return Ok(None);
    };
    if origin != 0
        || !(1..=MAX_DOCUMENT_BYTES as i64).contains(&bytes)
        || parts != codec::parts(bytes as usize) as i64
        || !(0..=4).contains(&kind)
        || !(0..=256).contains(&entries)
        || (kind == 4 && entries != 1)
        || recorded_at < 0
    {
        return Err(AcquisitionError::Integrity);
    }
    let configuration = Opds12SourceConfigurationRef {
        source: reference.source,
        revision: u64::try_from(configuration)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(AcquisitionError::Integrity)?,
    };
    let pinned = super::super::opds12_configuration::metadata(c, scope, configuration)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if bytes > i64::from(pinned.limits.bounds().bytes)
        || entries > i64::from(pinned.limits.bounds().entries)
    {
        return Err(AcquisitionError::Integrity);
    }
    let actual: (i64,i64,i64,i64,i64) = sqlx::query_as("SELECT count(*),coalesce(sum(raw_length),0),coalesce(min(ordinal),0),coalesce(max(ordinal),0),coalesce(sum(CASE WHEN raw_length=min(4096,?-4096*(ordinal-1)) AND typeof(body)='blob' AND length(body) BETWEEN 41 AND 32808 THEN 1 ELSE 0 END),0) FROM discovery_opds12_document_parts WHERE source_id=? AND revision=?")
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
    Ok(Some(Opds12DocumentRecord {
        reference,
        configuration,
        origin: Opds12DocumentOrigin::Supplied,
        byte_count: bytes as u32,
        kind: load_kind(kind)?,
        entries: entries as u16,
        continuation: load_navigation(next)?,
        recorded_at,
        current: current == reference.revision,
    }))
}
fn document_kind(kind: Opds12DocumentKind) -> i64 {
    match kind {
        Opds12DocumentKind::AcquisitionFeed => 0,
        Opds12DocumentKind::NavigationFeed => 1,
        Opds12DocumentKind::MixedFeed => 2,
        Opds12DocumentKind::UnclassifiedFeed => 3,
        Opds12DocumentKind::StandaloneEntry => 4,
    }
}
fn load_kind(kind: i64) -> Result<Opds12DocumentKind, AcquisitionError> {
    match kind {
        0 => Ok(Opds12DocumentKind::AcquisitionFeed),
        1 => Ok(Opds12DocumentKind::NavigationFeed),
        2 => Ok(Opds12DocumentKind::MixedFeed),
        3 => Ok(Opds12DocumentKind::UnclassifiedFeed),
        4 => Ok(Opds12DocumentKind::StandaloneEntry),
        _ => Err(AcquisitionError::Integrity),
    }
}
fn summary(observation: &Opds12Observation) -> (Opds12DocumentKind, u16, OpdsNavigationState) {
    (
        observation.kind(),
        observation.entries().len() as u16,
        observation.continuation_state(),
    )
}
fn record_summary(record: Opds12DocumentRecord) -> (Opds12DocumentKind, u16, OpdsNavigationState) {
    (record.kind, record.entries, record.continuation)
}
pub(super) async fn resolve(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: Opds12DocumentRef,
) -> Result<Option<ResolvedOpds12Document>, AcquisitionError> {
    let Some(record) = metadata(c, scope, reference).await? else {
        return Ok(None);
    };
    let pinned = super::super::opds12_configuration::metadata(c, scope, record.configuration)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let state = runtime.ensure(c).await?;
    let binding = codec::Binding::actual(state.material, scope, record);
    let body: Option<Vec<u8>> = sqlx::query_scalar("SELECT CASE WHEN typeof(body)='blob' AND length(body) BETWEEN 41 AND ? THEN body END FROM discovery_opds12_documents WHERE source_id=? AND revision=?")
        .bind(MAX_CIPHERTEXT as i64).bind(reference.source.get() as i64).bind(reference.revision.get() as i64).fetch_one(&mut *c).await?;
    let document =
        codec::open_header(runtime, &binding, &body.ok_or(AcquisitionError::Integrity)?)?;
    let rows: Vec<(i64,i64,Option<Vec<u8>>)> = sqlx::query_as("SELECT ordinal,raw_length,CASE WHEN typeof(body)='blob' AND length(body) BETWEEN 41 AND ? THEN body END FROM discovery_opds12_document_parts WHERE source_id=? AND revision=? ORDER BY ordinal LIMIT 1025")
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
    let observation = parse_opds12(&bytes, document.expose_secret(), pinned.limits)
        .map_err(|_| AcquisitionError::Integrity)?;
    if summary(&observation) != record_summary(record) {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(ResolvedOpds12Document {
        record,
        document,
        bytes,
        observation,
    }))
}
async fn record(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    expected: u64,
    input: Opds12DocumentInput,
) -> Result<Opds12DocumentSaved, AcquisitionError> {
    validate_expected(expected)?;
    let source = input.configuration.source;
    if read_source(c, scope, source).await?.is_none() {
        return Err(AcquisitionError::SourceConflict);
    }
    let reference = Opds12DocumentRef {
        source,
        revision: NonZeroU64::new(expected + 1).ok_or(AcquisitionError::InvalidOpds12Document)?,
    };
    // Original full-input replay precedes mutable head/current-input checks.
    if let Some(original) = resolve(c, runtime, scope, reference).await? {
        if original.record.configuration != input.configuration
            || original.document.expose_secret() != input.document.expose_secret()
            || original.private_bytes() != input.bytes.as_slice()
        {
            return Err(AcquisitionError::Opds12DocumentConflict);
        }
        return Ok(Opds12DocumentSaved {
            document: original.record,
            replayed: true,
        });
    }
    if head(c, source).await?.map_or(0, NonZeroU64::get) != expected {
        return Err(AcquisitionError::Opds12DocumentConflict);
    }
    let pinned = super::super::opds12_configuration::metadata(c, scope, input.configuration)
        .await?
        .ok_or(AcquisitionError::SourceConfigurationConflict)?;
    let parsed = parse_opds12(&input.bytes, input.document.expose_secret(), pinned.limits)
        .map_err(|_| AcquisitionError::InvalidOpds12Document)?;
    let (kind, entries, next) = summary(&parsed);
    drop(parsed);
    let recorded_at = time::OffsetDateTime::now_utc().unix_timestamp();
    if recorded_at < 0 {
        return Err(AcquisitionError::Clock);
    }
    let record = Opds12DocumentRecord {
        reference,
        configuration: input.configuration,
        origin: Opds12DocumentOrigin::Supplied,
        byte_count: input.bytes.len() as u32,
        kind,
        entries,
        continuation: next,
        recorded_at,
        current: true,
    };
    let state = runtime.ensure(c).await?;
    let binding = codec::Binding::actual(state.material, scope, record);
    let header = codec::header(&binding, &input.document)?;
    let body = runtime.key()?.seal(&header)?;
    let inserted = sqlx::query("INSERT INTO discovery_opds12_documents(source_id,revision,configuration_revision,origin,byte_count,part_count,document_kind,entries,continuation,body,recorded_at) VALUES(?,?,?,0,?,?,?,?,?,?,?)")
        .bind(source.get() as i64).bind(reference.revision.get() as i64).bind(input.configuration.revision.get() as i64)
        .bind(i64::from(record.byte_count)).bind(codec::parts(input.bytes.len()) as i64).bind(document_kind(kind)).bind(i64::from(entries)).bind(navigation(next)).bind(body).bind(recorded_at).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    for (index, part) in input.bytes.chunks(PART_BYTES).enumerate() {
        let ordinal = (index + 1) as u16;
        let plain = codec::part(&binding, ordinal, part)?;
        let body = runtime.key()?.seal(&plain)?;
        let inserted = sqlx::query("INSERT INTO discovery_opds12_document_parts(source_id,revision,ordinal,raw_length,body) VALUES(?,?,?,?,?)")
            .bind(source.get() as i64).bind(reference.revision.get() as i64).bind(i64::from(ordinal)).bind(part.len() as i64).bind(body).execute(&mut *c).await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
    }
    let inserted = sqlx::query(
        "INSERT INTO discovery_opds12_document_completions(source_id,revision) VALUES(?,?)",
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
    Ok(Opds12DocumentSaved {
        document: record,
        replayed: false,
    })
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: DocumentOperation,
) -> Result<DocumentOutcome, AcquisitionError> {
    match op {
        DocumentOperation::Record {
            scope,
            expected,
            input,
        } => record(c, runtime, scope, expected, input)
            .await
            .map(DocumentOutcome::Saved),
        DocumentOperation::Inspect { scope, reference } => metadata(c, scope, reference)
            .await
            .map(DocumentOutcome::Record),
        DocumentOperation::Resolve { scope, reference } => resolve(c, runtime, scope, reference)
            .await
            .map(|v| DocumentOutcome::Resolved(v.map(Box::new))),
        DocumentOperation::Head { scope, source } => {
            if read_source(c, scope, source).await?.is_none() {
                return Ok(DocumentOutcome::Record(None));
            }
            let Some(revision) = head(c, source).await? else {
                return Ok(DocumentOutcome::Record(None));
            };
            Ok(DocumentOutcome::Record(Some(
                metadata(c, scope, Opds12DocumentRef { source, revision })
                    .await?
                    .ok_or(AcquisitionError::Integrity)?,
            )))
        }
    }
}
