//! Scoped immutable OPDS2 inputs on the existing held acquisition connection.
use super::*;
use crate::persistence::acquisitions::{MAX_CIPHERTEXT, MAX_PLAINTEXT, deserialize_source};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

type LimitValues = (u32, u16, u8, u32, u16, u32);
fn values(l: OpdsLimits) -> LimitValues {
    (
        l.max_bytes(),
        l.max_publications(),
        l.max_depth(),
        l.max_text_bytes(),
        l.max_links(),
        l.max_nodes(),
    )
}
fn limits(v: LimitValues) -> Result<OpdsLimits, AcquisitionError> {
    OpdsLimits::new(v.0, v.1, v.2, v.3, v.4, v.5).map_err(|_| AcquisitionError::Integrity)
}
#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Binding {
    schema: u8,
    kind: u8,
    material: [u8; 16],
    principal: u128,
    library: u128,
    source: u64,
    revision: u64,
}
impl Binding {
    fn actual(material: [u8; 16], scope: Scope, r: Opds2SourceConfigurationRef) -> Self {
        Self {
            schema: 1,
            kind: 2,
            material,
            principal: scope.principal.0,
            library: scope.library.0,
            source: r.source.get(),
            revision: r.revision.get(),
        }
    }
    fn maximum() -> Self {
        Self {
            schema: 1,
            kind: 2,
            material: [255; 16],
            principal: u128::MAX,
            library: u128::MAX,
            source: u64::MAX,
            revision: u64::MAX,
        }
    }
}
#[derive(Serialize)]
struct Input<'a> {
    binding: &'a Binding,
    document: &'a str,
    limits: LimitValues,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decoded {
    binding: Binding,
    #[serde(deserialize_with = "deserialize_source")]
    document: SourceUri,
    limits: LimitValues,
}
fn encode(
    input: &Opds2SourceConfigurationInput,
    binding: &Binding,
) -> Result<Zeroizing<Vec<u8>>, AcquisitionError> {
    let bytes = Zeroizing::new(
        serde_json::to_vec(&Input {
            binding,
            document: input.document.expose_secret(),
            limits: values(input.limits),
        })
        .map_err(|_| AcquisitionError::InvalidSourceConfiguration)?,
    );
    if bytes.is_empty() || bytes.len() > MAX_PLAINTEXT {
        return Err(AcquisitionError::InvalidSourceConfiguration);
    }
    Ok(bytes)
}
pub(super) fn validate(input: &Opds2SourceConfigurationInput) -> Result<(), AcquisitionError> {
    encode(input, &Binding::maximum()).map(|_| ())
}
async fn head(
    c: &mut SqliteConnection,
    source: DiscoverySourceId,
) -> Result<Option<NonZeroU64>, AcquisitionError> {
    let value: Option<i64> = sqlx::query_scalar(
        "SELECT current_revision FROM discovery_opds2_configuration_heads WHERE source_id=?",
    )
    .bind(source.get() as i64)
    .fetch_optional(c)
    .await?;
    value
        .map(|v| {
            u64::try_from(v)
                .ok()
                .and_then(NonZeroU64::new)
                .ok_or(AcquisitionError::Integrity)
        })
        .transpose()
}
type StoredMetadata = (i64, i64, i64, i64, i64, i64, i64, i64);
pub(super) async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: Opds2SourceConfigurationRef,
) -> Result<Option<Opds2SourceConfigurationRecord>, AcquisitionError> {
    validate_reference(reference)?;
    if read_source(c, scope, reference.source).await?.is_none() {
        return Ok(None);
    }
    let row: Option<StoredMetadata> = sqlx::query_as("SELECT kind,max_bytes,max_publications,max_depth,max_text_bytes,max_links,max_nodes,recorded_at FROM discovery_opds2_configurations WHERE source_id=? AND revision=?")
        .bind(reference.source.get() as i64).bind(reference.revision.get() as i64).fetch_optional(&mut *c).await?;
    let Some((kind, bytes, entries, depth, text, links, nodes, recorded_at)) = row else {
        return Ok(None);
    };
    if kind != 2 || recorded_at < 0 {
        return Err(AcquisitionError::Integrity);
    }
    let limits = limits((
        u32::try_from(bytes).map_err(|_| AcquisitionError::Integrity)?,
        u16::try_from(entries).map_err(|_| AcquisitionError::Integrity)?,
        u8::try_from(depth).map_err(|_| AcquisitionError::Integrity)?,
        u32::try_from(text).map_err(|_| AcquisitionError::Integrity)?,
        u16::try_from(links).map_err(|_| AcquisitionError::Integrity)?,
        u32::try_from(nodes).map_err(|_| AcquisitionError::Integrity)?,
    ))?;
    let current = head(c, reference.source)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if current < reference.revision {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(Opds2SourceConfigurationRecord {
        reference,
        limits,
        recorded_at,
        current: current == reference.revision,
    }))
}
async fn resolve(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: Opds2SourceConfigurationRef,
) -> Result<Option<ResolvedOpds2SourceConfiguration>, AcquisitionError> {
    let Some(configuration) = metadata(c, scope, reference).await? else {
        return Ok(None);
    };
    let state = runtime.ensure(c).await?;
    let body: Option<Vec<u8>> = sqlx::query_scalar("SELECT CASE WHEN typeof(body)='blob' AND length(body) BETWEEN 41 AND ? THEN body END FROM discovery_opds2_configurations WHERE source_id=? AND revision=?")
        .bind(MAX_CIPHERTEXT as i64).bind(reference.source.get() as i64).bind(reference.revision.get() as i64).fetch_one(c).await?;
    let plain = runtime
        .key()?
        .open(&body.ok_or(AcquisitionError::Integrity)?)?;
    let decoded: Decoded =
        serde_json::from_slice(&plain).map_err(|_| AcquisitionError::Integrity)?;
    if decoded.binding != Binding::actual(state.material, scope, reference)
        || limits(decoded.limits)? != configuration.limits
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(ResolvedOpds2SourceConfiguration {
        configuration,
        document: decoded.document,
    }))
}
async fn revise(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    source: DiscoverySourceId,
    expected: u64,
    input: Opds2SourceConfigurationInput,
) -> Result<Opds2SourceConfigurationSaved, AcquisitionError> {
    validate_expected(expected)?;
    validate(&input)?;
    if read_source(c, scope, source).await?.is_none() {
        return Err(AcquisitionError::SourceConflict);
    }
    let reference = Opds2SourceConfigurationRef {
        source,
        revision: NonZeroU64::new(expected + 1)
            .ok_or(AcquisitionError::InvalidSourceConfiguration)?,
    };
    if let Some(original) = resolve(c, runtime, scope, reference).await? {
        if original.document.expose_secret() != input.document.expose_secret()
            || original.configuration.limits != input.limits
        {
            return Err(AcquisitionError::SourceConfigurationConflict);
        }
        return Ok(Opds2SourceConfigurationSaved {
            configuration: original.configuration,
            replayed: true,
        });
    }
    if head(c, source).await?.map_or(0, NonZeroU64::get) != expected {
        return Err(AcquisitionError::SourceConfigurationConflict);
    }
    let recorded_at = time::OffsetDateTime::now_utc().unix_timestamp();
    if recorded_at < 0 {
        return Err(AcquisitionError::Clock);
    }
    let state = runtime.ensure(c).await?;
    let bytes = encode(&input, &Binding::actual(state.material, scope, reference))?;
    let body = runtime.key()?.seal(&bytes)?;
    let l = input.limits;
    let inserted = sqlx::query("INSERT INTO discovery_opds2_configurations(source_id,revision,kind,max_bytes,max_publications,max_depth,max_text_bytes,max_links,max_nodes,body,recorded_at) VALUES(?,?,2,?,?,?,?,?,?,?,?)")
        .bind(source.get() as i64).bind(reference.revision.get() as i64).bind(i64::from(l.max_bytes())).bind(i64::from(l.max_publications())).bind(i64::from(l.max_depth())).bind(i64::from(l.max_text_bytes())).bind(i64::from(l.max_links())).bind(i64::from(l.max_nodes())).bind(body).bind(recorded_at).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 || head(c, source).await? != Some(reference.revision) {
        return Err(AcquisitionError::Integrity);
    }
    let original = resolve(c, runtime, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if !original.configuration.current
        || original.configuration.recorded_at != recorded_at
        || original.configuration.limits != input.limits
        || original.document.expose_secret() != input.document.expose_secret()
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Opds2SourceConfigurationSaved {
        configuration: original.configuration,
        replayed: false,
    })
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: Opds2Operation,
) -> Result<Opds2Outcome, AcquisitionError> {
    match op {
        Opds2Operation::Revise {
            scope,
            source,
            expected,
            input,
        } => revise(c, runtime, scope, source, expected, *input)
            .await
            .map(Opds2Outcome::Saved),
        Opds2Operation::Inspect { scope, reference } => metadata(c, scope, reference)
            .await
            .map(Opds2Outcome::Record),
        Opds2Operation::Resolve { scope, reference } => resolve(c, runtime, scope, reference)
            .await
            .map(Opds2Outcome::Resolved),
        Opds2Operation::Head { scope, source } => {
            if read_source(c, scope, source).await?.is_none() {
                return Ok(Opds2Outcome::Record(None));
            }
            let Some(revision) = head(c, source).await? else {
                return Ok(Opds2Outcome::Record(None));
            };
            Ok(Opds2Outcome::Record(Some(
                metadata(c, scope, Opds2SourceConfigurationRef { source, revision })
                    .await?
                    .ok_or(AcquisitionError::Integrity)?,
            )))
        }
    }
}
