use super::*;
use crate::persistence::{acquisitions::SourceUri, catalogue::SourceItemIdentifier};
use serde_json::{Map, Value};
use std::collections::HashSet;
use time::{
    Date, OffsetDateTime,
    format_description::{self, well_known::Rfc3339},
};
use url::Url;
use zeroize::Zeroizing;
const MAX_ADDRESS: usize = 8192;
const MAX_GROUPS: usize = 64;
const OPEN: &str = "http://opds-spec.org/acquisition/open-access";
fn object(v: &Value) -> Result<&Map<String, Value>, OpdsError> {
    v.as_object().ok_or(OpdsError::InvalidDocument)
}
fn required<'a>(v: &'a Value, key: &str) -> Result<&'a Value, OpdsError> {
    v.get(key).ok_or(OpdsError::InvalidDocument)
}
fn text(v: &Value) -> Result<&str, OpdsError> {
    v.as_str()
        .filter(|s| !s.is_empty())
        .ok_or(OpdsError::InvalidDocument)
}
fn metadata(v: &Value) -> Result<&Value, OpdsError> {
    let m = required(v, "metadata")?;
    object(m)?;
    let title = required(m, "title")?;
    match title {
        Value::String(s) if !s.is_empty() => {}
        Value::Object(values)
            if !values.is_empty()
                && values
                    .values()
                    .all(|v| v.as_str().is_some_and(|s| !s.is_empty())) => {}
        _ => return Err(OpdsError::InvalidDocument),
    }
    Ok(m)
}
fn optional_text(v: &Value, key: &str) -> Result<Option<String>, OpdsError> {
    v.get(key).map(|v| text(v).map(str::to_owned)).transpose()
}
fn resolve(base: &Url, href: &str) -> Result<Option<OpdsAddress>, OpdsError> {
    if href.is_empty()
        || href.len() > MAX_ADDRESS
        || href.trim() != href
        || href.chars().any(char::is_control)
    {
        return Err(OpdsError::InvalidAddress);
    }
    let address = base.join(href).map_err(|_| OpdsError::InvalidAddress)?;
    if !matches!(address.scheme(), "http" | "https") || !address.has_host() {
        return Ok(None);
    }
    SourceUri::from_owned(address.into())
        .map(OpdsAddress)
        .map(Some)
        .map_err(|_| OpdsError::InvalidAddress)
}
fn relation_is(rel: &str, name: &str, alias: &str) -> bool {
    rel == name || rel == alias
}
fn link(v: &Value, base: &Url) -> Result<OpdsLink, OpdsError> {
    object(v)?;
    let href = text(required(v, "href")?)?;
    if href.len() > MAX_ADDRESS || href.trim() != href || href.chars().any(char::is_control) {
        return Err(OpdsError::InvalidAddress);
    }
    let templated = match v.get("templated") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        _ => return Err(OpdsError::InvalidDocument),
    };
    let relations = match v.get("rel") {
        None => Vec::new(),
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        Some(Value::Array(values)) if !values.is_empty() => values
            .iter()
            .map(|v| text(v).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(OpdsError::InvalidDocument),
    };
    let mut seen = HashSet::new();
    if relations.iter().any(|r| !seen.insert(r)) {
        return Err(OpdsError::InvalidDocument);
    }
    let properties = v.get("properties");
    if let Some(p) = properties {
        object(p)?;
    }
    let original_size = v
        .get("size")
        .map(|s| {
            s.as_u64()
                .filter(|n| *n > 0)
                .ok_or(OpdsError::InvalidDocument)
        })
        .transpose()?;
    let interaction = relations.iter().any(|r| {
        [
            "buy",
            "borrow",
            "subscribe",
            "acquisition",
            "http://opds-spec.org/acquisition",
            "http://opds-spec.org/acquisition/buy",
            "http://opds-spec.org/acquisition/borrow",
            "http://opds-spec.org/acquisition/subscribe",
        ]
        .contains(&r.as_str())
    }) || properties.is_some_and(|p| p.get("price").is_some());
    let address = if templated {
        None
    } else {
        resolve(base, href)?
    };
    let kind = if properties.is_some_and(|p| p.get("encrypted").is_some()) {
        OpdsLinkKind::Protected
    } else if templated {
        OpdsLinkKind::Template
    } else if address.is_none() {
        OpdsLinkKind::UnsupportedAddress
    } else if properties.is_some_and(|p| p.get("indirectAcquisition").is_some()) {
        OpdsLinkKind::Indirect
    } else if interaction {
        OpdsLinkKind::InteractionRequired
    } else if relations
        .iter()
        .any(|r| relation_is(r, "preview", "http://opds-spec.org/acquisition/sample"))
    {
        OpdsLinkKind::Preview
    } else if relations.iter().any(|r| relation_is(r, "download", OPEN)) {
        OpdsLinkKind::DirectDownload
    } else {
        OpdsLinkKind::Other
    };
    Ok(OpdsLink {
        href: Zeroizing::new(href.to_owned()),
        address,
        relations,
        media_type: optional_text(v, "type")?,
        original_size,
        kind,
        record: v.clone(),
    })
}
fn links(v: Option<&Value>, base: &Url, limits: OpdsLimits) -> Result<Vec<OpdsLink>, OpdsError> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let values = v.as_array().ok_or(OpdsError::InvalidDocument)?;
    if values.len() > limits.links {
        return Err(OpdsError::LimitExceeded);
    }
    values.iter().map(|v| link(v, base)).collect()
}
fn navigation(
    v: Option<&Value>,
    base: &Url,
    limits: OpdsLimits,
) -> Result<Vec<OpdsLink>, OpdsError> {
    let links = links(v, base, limits)?;
    for link in &links {
        text(required(link.private_record(), "title")?)?;
    }
    Ok(links)
}
fn published(metadata: &Value) -> Result<OpdsPublicationTime, OpdsError> {
    let raw = match metadata.get("published") {
        None | Some(Value::Null) => None,
        Some(v) => Some(text(v)?.to_owned()),
    };
    let state = match raw.as_deref() {
        None => OpdsPublicationState::Missing,
        Some(s) => match OffsetDateTime::parse(s, &Rfc3339) {
            Ok(v) => OpdsPublicationState::Known(v.unix_timestamp()),
            Err(_) => {
                let format = format_description::parse_borrowed::<2>("[year]-[month]-[day]")
                    .map_err(|_| OpdsError::InvalidDocument)?;
                match Date::parse(s, &format) {
                    Ok(date) => OpdsPublicationState::DateOnly(date),
                    Err(_) => OpdsPublicationState::Unrecognized,
                }
            }
        },
    };
    Ok(OpdsPublicationTime { raw, state })
}
fn publications(
    v: Option<&Value>,
    base: &Url,
    limits: OpdsLimits,
    total: &mut usize,
) -> Result<Vec<OpdsPublication>, OpdsError> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let values = v.as_array().ok_or(OpdsError::InvalidDocument)?;
    *total = total
        .checked_add(values.len())
        .ok_or(OpdsError::LimitExceeded)?;
    if *total > limits.publications {
        return Err(OpdsError::LimitExceeded);
    }
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for v in values {
        let m = metadata(v)?;
        let identity = match m.get("identifier") {
            None | Some(Value::Null) => OpdsIdentity::Missing,
            Some(Value::String(id)) => match SourceItemIdentifier::parse(id) {
                Ok(id) => {
                    if !seen.insert(id.expose_identifier().to_owned()) {
                        return Err(OpdsError::DuplicateIdentity);
                    }
                    OpdsIdentity::Explicit(id)
                }
                Err(_) => OpdsIdentity::Unsupported,
            },
            _ => OpdsIdentity::Unsupported,
        };
        result.push(OpdsPublication {
            identity,
            publication: published(m)?,
            links: links(Some(required(v, "links")?), base, limits)?,
            record: v.clone(),
        });
    }
    Ok(result)
}
/// Decode a finite supplied OPDS2 catalog using the maintained JSON/URL/time libraries.
/// Decoded records and collection boundaries are retained; this is not a full schema validator.
/// Addresses, relations, source-declared sizes and timestamps do not grant acquisition authority.
/// # Errors
/// Refuses incomplete/ambiguous documents, duplicate fields/collection identities, invalid input
/// or exceeded bounds without returning a partial catalog. Performs no IO or state mutation.
pub fn parse_catalog(
    body: &[u8],
    document_address: &str,
    limits: OpdsLimits,
) -> Result<OpdsCatalog, OpdsError> {
    let record = json::decode(body, limits)?;
    object(&record)?;
    metadata(&record)?;
    let document = SourceUri::from_owned(document_address.to_owned())
        .map_err(|_| OpdsError::InvalidAddress)?;
    let base = Url::parse(document.expose_secret()).map_err(|_| OpdsError::InvalidAddress)?;
    let top_links = links(Some(required(&record, "links")?), &base, limits)?;
    if !top_links
        .iter()
        .any(|l| l.relations.iter().any(|r| r == "self"))
    {
        return Err(OpdsError::InvalidDocument);
    }
    if !["publications", "navigation", "groups"]
        .iter()
        .any(|k| record.get(k).is_some())
    {
        return Err(OpdsError::InvalidDocument);
    }
    let mut next = top_links
        .iter()
        .enumerate()
        .filter(|(_, l)| l.relations.iter().any(|r| r == "next"))
        .map(|(index, _)| index);
    let next_index = next.next();
    if next.next().is_some() {
        return Err(OpdsError::AmbiguousNavigation);
    }
    let mut total = 0;
    let entries = publications(record.get("publications"), &base, limits, &mut total)?;
    let navigation = navigation(record.get("navigation"), &base, limits)?;
    let mut groups = Vec::new();
    if let Some(values) = record.get("groups") {
        let values = values.as_array().ok_or(OpdsError::InvalidDocument)?;
        if values.len() > MAX_GROUPS {
            return Err(OpdsError::LimitExceeded);
        }
        for v in values {
            metadata(v)?;
            let has_entries = v.get("publications").is_some();
            let has_navigation = v.get("navigation").is_some();
            if has_entries == has_navigation {
                return Err(OpdsError::InvalidDocument);
            }
            groups.push(OpdsGroup {
                publications: publications(v.get("publications"), &base, limits, &mut total)?,
                navigation: self::navigation(v.get("navigation"), &base, limits)?,
                record: v.clone(),
            });
        }
    }
    Ok(OpdsCatalog {
        document: OpdsAddress(document),
        links: top_links,
        publications: entries,
        navigation,
        groups,
        next_index,
        record,
    })
}
