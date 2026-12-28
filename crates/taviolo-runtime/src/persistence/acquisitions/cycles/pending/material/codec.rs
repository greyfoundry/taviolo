//! Versioned private payloads use the existing owned key and validated primitives.
use super::*;
use crate::persistence::acquisitions::{SourceUri, State};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    schema: u8,
    material: [u8; 16],
    principal: u128,
    library: u128,
    cycle: u64,
    sequence: u64,
    ordinal: u16,
}
impl Binding {
    pub(super) fn actual(material: [u8; 16], scope: Scope, reference: DiscoveryPageRef) -> Self {
        Self {
            schema: 1,
            material,
            principal: scope.principal.0,
            library: scope.library.0,
            cycle: reference.cycle.get(),
            sequence: reference.sequence.get(),
            ordinal: 0,
        }
    }
    pub(super) fn maximum() -> Self {
        Self {
            schema: 1,
            material: [255; 16],
            principal: u128::MAX,
            library: u128::MAX,
            cycle: u64::MAX,
            sequence: u64::MAX,
            ordinal: u16::MAX,
        }
    }
    fn item(&self, index: usize) -> Self {
        Self {
            ordinal: (index + 1) as u16,
            ..self.clone()
        }
    }
}
#[derive(Serialize)]
struct Header<'a> {
    binding: &'a Binding,
    adapter: &'a str,
    document: &'a str,
    continuation: Option<&'a str>,
}
#[derive(Serialize)]
struct Item<'a> {
    binding: Binding,
    publication_raw: Option<&'a str>,
    publication_unix_seconds: Option<i64>,
    representations: Vec<Representation<'a>>,
}
#[derive(Serialize)]
struct Representation<'a> {
    source: &'a str,
    media_type: Option<&'a str>,
    declared_length: Option<u64>,
}
pub(super) struct Encoded {
    pub(super) header: Zeroizing<Vec<u8>>,
    pub(super) items: Vec<Zeroizing<Vec<u8>>>,
}
fn encode(value: &impl Serialize) -> Result<Zeroizing<Vec<u8>>, AcquisitionError> {
    let bytes = Zeroizing::new(
        serde_json::to_vec(value).map_err(|_| AcquisitionError::InvalidSourceMaterial)?,
    );
    if bytes.is_empty() || bytes.len() > crate::persistence::acquisitions::MAX_PLAINTEXT {
        return Err(AcquisitionError::InvalidSourceMaterial);
    }
    Ok(bytes)
}
pub(super) fn prepare(
    input: &RecurringSourcePageInput,
    binding: &Binding,
) -> Result<Encoded, AcquisitionError> {
    let header = encode(&Header {
        binding,
        adapter: input.adapter.expose_tag(),
        document: input.document.expose_secret(),
        continuation: input.continuation.as_ref().map(|u| u.expose_secret()),
    })?;
    let mut total = header.len();
    let mut items = Vec::with_capacity(input.items.len());
    for (index, item) in input.items.iter().enumerate() {
        let bytes = encode(&Item {
            binding: binding.item(index),
            publication_raw: item.publication.raw.as_deref(),
            publication_unix_seconds: item.publication.unix_seconds,
            representations: item
                .representations
                .iter()
                .map(|r| Representation {
                    source: r.source.expose_secret(),
                    media_type: r.media_type.as_deref(),
                    declared_length: r.declared_length,
                })
                .collect(),
        })?;
        total = total
            .checked_add(bytes.len())
            .ok_or(AcquisitionError::InvalidSourceMaterial)?;
        if total > MAX_SOURCE_PAGE_BYTES {
            return Err(AcquisitionError::InvalidSourceMaterial);
        }
        items.push(bytes);
    }
    Ok(Encoded { header, items })
}
fn present<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d)
}
fn uri<'de, D: serde::Deserializer<'de>>(d: D) -> Result<SourceUri, D::Error> {
    SourceUri::from_owned(String::deserialize(d)?)
        .map_err(|_| serde::de::Error::custom("invalid stored source material"))
}
fn optional_uri<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<SourceUri>, D::Error> {
    Option::<String>::deserialize(d)?
        .map(SourceUri::from_owned)
        .transpose()
        .map_err(|_| serde::de::Error::custom("invalid stored source material"))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodedHeader {
    binding: Binding,
    adapter: String,
    #[serde(deserialize_with = "uri")]
    document: SourceUri,
    #[serde(deserialize_with = "optional_uri")]
    continuation: Option<SourceUri>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodedItem {
    binding: Binding,
    #[serde(deserialize_with = "present")]
    publication_raw: Option<String>,
    #[serde(deserialize_with = "present")]
    publication_unix_seconds: Option<i64>,
    representations: Vec<DecodedRepresentation>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodedRepresentation {
    #[serde(deserialize_with = "uri")]
    source: SourceUri,
    #[serde(deserialize_with = "present")]
    media_type: Option<String>,
    #[serde(deserialize_with = "present")]
    declared_length: Option<u64>,
}
pub(super) fn document(
    runtime: &mut SourceRuntime<'_>,
    state: &State,
    scope: Scope,
    reference: DiscoveryPageRef,
    adapter: &SourceAdapterTag,
    body: &[u8],
) -> Result<ResolvedSourceDocument, AcquisitionError> {
    let plaintext = runtime.key()?.open(body)?;
    let decoded: DecodedHeader =
        serde_json::from_slice(&plaintext).map_err(|_| AcquisitionError::Integrity)?;
    if decoded.binding != Binding::actual(state.material, scope, reference)
        || decoded.adapter != adapter.0
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(ResolvedSourceDocument {
        adapter: adapter.clone(),
        document: decoded.document,
        continuation: decoded.continuation,
    })
}
pub(super) fn item(
    runtime: &mut SourceRuntime<'_>,
    state: &State,
    scope: Scope,
    reference: RecurringObservationRef,
    body: &[u8],
) -> Result<SourceItemMaterialInput, AcquisitionError> {
    let plaintext = runtime.key()?.open(body)?;
    let decoded: DecodedItem =
        serde_json::from_slice(&plaintext).map_err(|_| AcquisitionError::Integrity)?;
    let mut expected = Binding::actual(state.material, scope, reference.page);
    expected.ordinal = reference.ordinal.get();
    if decoded.binding != expected
        || decoded.representations.len() > 16
        || decoded
            .publication_raw
            .as_ref()
            .is_some_and(|s| s.len() > 4096)
        || (decoded.publication_raw.is_none() && decoded.publication_unix_seconds.is_some())
    {
        return Err(AcquisitionError::Integrity);
    }
    let mut representations = Vec::with_capacity(decoded.representations.len());
    for r in decoded.representations {
        if r.media_type
            .as_ref()
            .is_some_and(|s| s.len() > 512 || s.chars().any(char::is_control))
        {
            return Err(AcquisitionError::Integrity);
        }
        representations.push(SourceRepresentationInput {
            source: r.source,
            media_type: r.media_type,
            declared_length: r.declared_length,
        });
    }
    Ok(SourceItemMaterialInput {
        publication: SourcePublicationInput {
            raw: decoded.publication_raw,
            unix_seconds: decoded.publication_unix_seconds,
        },
        representations,
    })
}
