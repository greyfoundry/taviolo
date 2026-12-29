//! Bounded parts through the unchanged maintained native source-key wrapper.
use super::*;
use crate::persistence::acquisitions::{MAX_PLAINTEXT, deserialize_source};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    schema: u8,
    kind: u8,
    origin: u8,
    material: [u8; 16],
    principal: u128,
    library: u128,
    source: u64,
    revision: u64,
    configuration: u64,
    bytes: u32,
    parts: u16,
    ordinal: u16,
}
impl Binding {
    pub(super) fn actual(material: [u8; 16], scope: Scope, record: Opds12DocumentRecord) -> Self {
        Self {
            schema: 1,
            kind: 13,
            origin: 0,
            material,
            principal: scope.principal.0,
            library: scope.library.0,
            source: record.reference.source.get(),
            revision: record.reference.revision.get(),
            configuration: record.configuration.revision.get(),
            bytes: record.byte_count,
            parts: parts(record.byte_count as usize) as u16,
            ordinal: 0,
        }
    }
    pub(super) fn part(&self, ordinal: u16) -> Self {
        Self {
            ordinal,
            ..self.clone()
        }
    }
}
pub(super) fn parts(bytes: usize) -> usize {
    bytes.div_ceil(PART_BYTES)
}
fn encode(v: &impl Serialize) -> Result<Zeroizing<Vec<u8>>, AcquisitionError> {
    let bytes =
        Zeroizing::new(serde_json::to_vec(v).map_err(|_| AcquisitionError::InvalidOpds12Document)?);
    if bytes.is_empty() || bytes.len() > MAX_PLAINTEXT {
        return Err(AcquisitionError::InvalidOpds12Document);
    }
    Ok(bytes)
}
#[derive(Serialize)]
struct Header<'a> {
    binding: &'a Binding,
    document: &'a str,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodedHeader {
    binding: Binding,
    #[serde(deserialize_with = "deserialize_source")]
    document: SourceUri,
}
#[derive(Serialize)]
struct Part<'a> {
    binding: Binding,
    data: &'a [u8],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodedPart {
    binding: Binding,
    #[serde(deserialize_with = "zeroized_bytes")]
    data: Zeroizing<Vec<u8>>,
}
fn zeroized_bytes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Zeroizing<Vec<u8>>, D::Error> {
    Vec::<u8>::deserialize(d).map(Zeroizing::new)
}

pub(super) fn header(
    binding: &Binding,
    document: &SourceUri,
) -> Result<Zeroizing<Vec<u8>>, AcquisitionError> {
    encode(&Header {
        binding,
        document: document.expose_secret(),
    })
}
pub(super) fn part(
    binding: &Binding,
    ordinal: u16,
    data: &[u8],
) -> Result<Zeroizing<Vec<u8>>, AcquisitionError> {
    if data.is_empty() || data.len() > PART_BYTES || ordinal == 0 || ordinal > binding.parts {
        return Err(AcquisitionError::InvalidOpds12Document);
    }
    encode(&Part {
        binding: binding.part(ordinal),
        data,
    })
}
pub(super) fn open_header(
    runtime: &mut SourceRuntime<'_>,
    binding: &Binding,
    body: &[u8],
) -> Result<SourceUri, AcquisitionError> {
    let plain = runtime.key()?.open(body)?;
    let v: DecodedHeader =
        serde_json::from_slice(&plain).map_err(|_| AcquisitionError::Integrity)?;
    if v.binding != *binding {
        return Err(AcquisitionError::Integrity);
    }
    Ok(v.document)
}
pub(super) fn open_part(
    runtime: &mut SourceRuntime<'_>,
    binding: &Binding,
    ordinal: u16,
    body: &[u8],
    expected_bytes: usize,
) -> Result<Zeroizing<Vec<u8>>, AcquisitionError> {
    let plain = runtime.key()?.open(body)?;
    let v: DecodedPart = serde_json::from_slice(&plain).map_err(|_| AcquisitionError::Integrity)?;
    if v.binding != binding.part(ordinal)
        || v.data.len() != expected_bytes
        || expected_bytes == 0
        || expected_bytes > PART_BYTES
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(v.data)
}

#[cfg(test)]
#[test]
fn maximum_part_and_header_context_fit_the_unchanged_native_private_value_limit() {
    let binding = Binding {
        schema: 1,
        kind: 13,
        origin: 0,
        material: [255; 16],
        principal: u128::MAX,
        library: u128::MAX,
        source: i64::MAX as u64,
        revision: i64::MAX as u64,
        configuration: i64::MAX as u64,
        bytes: 4194304,
        parts: 1024,
        ordinal: 0,
    };
    for ordinal in [1, 1024] {
        let data = vec![255; PART_BYTES];
        let encoded = part(&binding, ordinal, &data).unwrap();
        assert!(encoded.len() < MAX_PLAINTEXT);
        let decoded: DecodedPart = serde_json::from_slice(&encoded).unwrap();
        assert!(decoded.binding == binding.part(ordinal));
        assert_eq!(&*decoded.data, &data);
    }
    let mut uri = "https://owned.example.test/".to_owned();
    uri.extend(std::iter::repeat_n('a', 8192 - uri.len()));
    let uri = SourceUri::from_owned(uri).unwrap();
    let encoded = header(&binding, &uri).unwrap();
    assert!(encoded.len() < MAX_PLAINTEXT);
    let decoded: DecodedHeader = serde_json::from_slice(&encoded).unwrap();
    assert!(decoded.binding == binding);
    assert_eq!(decoded.document.expose_secret(), uri.expose_secret());
    assert_eq!(parts(4194304), 1024);
}
