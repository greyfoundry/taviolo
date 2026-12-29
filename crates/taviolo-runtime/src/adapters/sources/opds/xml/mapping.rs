use super::super::{
    OpdsAddress, OpdsIdentity, OpdsLinkKind, OpdsPublicationState, OpdsPublicationTime,
};
use super::{
    Opds12Error as Error, Opds12Limits,
    model::*,
    reader::{self, MAX_ADDRESS, Namespace, Node},
};
use crate::persistence::{acquisitions::SourceUri, catalogue::SourceItemIdentifier};
use std::{collections::HashSet, sync::Arc};
use time::{
    Date, OffsetDateTime,
    format_description::{self, well_known::Rfc3339},
};
use url::Url;
use zeroize::Zeroizing;

/// Decode one supplied bounded UTF-8 OPDS 1.2 Atom feed or standalone entry.
/// Retains original XML, private navigation and source declarations; performs no IO.
/// # Errors
/// Refuses exceeded ceilings, unsupported encoding/markup, incomplete XML,
/// duplicate supported identities/fields and ambiguous continuation atomically.
pub fn parse_opds12(
    body: &[u8],
    document_address: &str,
    limits: Opds12Limits,
) -> Result<Opds12Observation, Error> {
    reader::check_address_text(document_address)?;
    let base = Url::parse(document_address).map_err(|_| Error::InvalidAddress)?;
    if !matches!(base.scheme(), "http" | "https") || !base.has_host() {
        return Err(Error::InvalidAddress);
    }
    let document = OpdsAddress(
        SourceUri::from_owned(base.as_str().to_owned()).map_err(|_| Error::InvalidAddress)?,
    );
    let root = reader::document(body, &base, limits)?;
    let standalone = root.is(Namespace::Atom, "entry");
    if !standalone && !root.is(Namespace::Atom, "feed") {
        return Err(Error::UnsupportedFormat);
    }
    let source = Arc::new(Zeroizing::new(body.to_vec()));
    let links = if standalone {
        Vec::new()
    } else {
        links(&root, &source, limits)?
    };
    let mut entries = Vec::new();
    let mut identities = HashSet::new();
    if standalone {
        entries.push(entry(&root, &source, limits, &mut identities)?);
    } else {
        for node in root
            .children
            .iter()
            .filter(|n| n.is(Namespace::Atom, "entry"))
        {
            entries.push(entry(node, &source, limits, &mut identities)?);
        }
    }
    let mut next = None;
    for (i, link) in links.iter().enumerate() {
        if link.relation() == "next" && next.replace(i).is_some() {
            return Err(Error::AmbiguousNavigation);
        }
    }
    let acquisition = entries
        .iter()
        .any(|e| e.kind == Opds12EntryKind::Acquisition);
    let navigation = entries
        .iter()
        .any(|e| e.kind == Opds12EntryKind::Navigation);
    let unclassified = entries
        .iter()
        .any(|e| e.kind == Opds12EntryKind::Unclassified);
    let kind = if standalone {
        Opds12DocumentKind::StandaloneEntry
    } else if acquisition && !navigation && !unclassified {
        Opds12DocumentKind::AcquisitionFeed
    } else if navigation && !acquisition && !unclassified {
        Opds12DocumentKind::NavigationFeed
    } else if acquisition || navigation {
        Opds12DocumentKind::MixedFeed
    } else {
        Opds12DocumentKind::UnclassifiedFeed
    };
    Ok(Opds12Observation {
        document,
        kind,
        links,
        entries,
        next,
        source,
    })
}
fn record(node: &Node, source: &Arc<Zeroizing<Vec<u8>>>) -> Opds12XmlRecord {
    Opds12XmlRecord {
        source: Arc::clone(source),
        range: node.range.clone(),
    }
}
fn scalar(node: &Node, local: &str) -> Result<Option<String>, Error> {
    let mut found = node
        .children
        .iter()
        .filter(|n| n.is(Namespace::Atom, local));
    let first = found.next();
    if found.next().is_some() {
        return Err(Error::DuplicateField);
    }
    first
        .map(|n| {
            if !n.children.is_empty() {
                return Err(Error::InvalidDocument);
            }
            Ok(n.text.clone())
        })
        .transpose()
}
fn publication(raw: Option<String>) -> Result<OpdsPublicationTime, Error> {
    let state = match raw.as_deref() {
        None => OpdsPublicationState::Missing,
        Some(v) => match OffsetDateTime::parse(v, &Rfc3339) {
            Ok(t) => OpdsPublicationState::Known(t.unix_timestamp()),
            Err(_) => {
                let format = format_description::parse_borrowed::<2>("[year]-[month]-[day]")
                    .map_err(|_| Error::InvalidDocument)?;
                match Date::parse(v, &format) {
                    Ok(t) => OpdsPublicationState::DateOnly(t),
                    Err(_) => OpdsPublicationState::Unrecognized,
                }
            }
        },
    };
    Ok(OpdsPublicationTime { raw, state })
}
fn entry(
    node: &Node,
    source: &Arc<Zeroizing<Vec<u8>>>,
    limits: Opds12Limits,
    identities: &mut HashSet<String>,
) -> Result<Opds12Entry, Error> {
    let identity = match scalar(node, "id")? {
        None => OpdsIdentity::Missing,
        Some(v) => match SourceItemIdentifier::parse(&v) {
            Ok(id) => {
                if !identities.insert(v) {
                    return Err(Error::DuplicateIdentity);
                }
                OpdsIdentity::Explicit(id)
            }
            Err(_) => OpdsIdentity::Unsupported,
        },
    };
    let publication = publication(scalar(node, "published")?)?;
    let links = links(node, source, limits)?;
    let kind = if links.iter().any(|l| acquisition(l.relation())) {
        Opds12EntryKind::Acquisition
    } else if links.iter().any(|l| {
        matches!(l.relation(), "subsection" | "alternate")
            && l.media_type().is_some_and(|t| {
                t.split(';')
                    .next()
                    .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/atom+xml"))
            })
    }) {
        Opds12EntryKind::Navigation
    } else {
        Opds12EntryKind::Unclassified
    };
    Ok(Opds12Entry {
        identity,
        publication,
        kind,
        links,
        record: record(node, source),
    })
}
fn acquisition(rel: &str) -> bool {
    rel == "http://opds-spec.org/acquisition"
        || rel.starts_with("http://opds-spec.org/acquisition/")
}
fn links(
    node: &Node,
    source: &Arc<Zeroizing<Vec<u8>>>,
    limits: Opds12Limits,
) -> Result<Vec<Opds12Link>, Error> {
    let mut result = Vec::new();
    for link in node
        .children
        .iter()
        .filter(|n| n.is(Namespace::Atom, "link"))
    {
        if result.len() >= limits.links {
            return Err(Error::LimitExceeded);
        }
        let href = link.attribute(Namespace::Unbound, "href");
        let relation = link
            .attribute(Namespace::Unbound, "rel")
            .unwrap_or("alternate");
        let media_type = link.attribute(Namespace::Unbound, "type");
        let template = href.is_some_and(|v| v.contains(['{', '}']));
        let address = if template {
            None
        } else {
            resolve(&link.base, href)?
        };
        let indirect = link
            .children
            .iter()
            .any(|n| n.is(Namespace::Opds, "indirectAcquisition"));
        let protected = media_type.is_some_and(|t| {
            let essence = t.split(';').next().unwrap_or("").trim();
            [
                "application/vnd.adobe.adept+xml",
                "application/vnd.readium.lcp.license.v1.0+json",
            ]
            .iter()
            .any(|known| essence.eq_ignore_ascii_case(known))
        });
        let price = link.children.iter().any(|n| n.is(Namespace::Opds, "price"));
        let kind = if protected {
            OpdsLinkKind::Protected
        } else if template {
            OpdsLinkKind::Template
        } else if indirect {
            OpdsLinkKind::Indirect
        } else if price
            || relation == "http://opds-spec.org/acquisition"
            || matches!(
                relation,
                "http://opds-spec.org/acquisition/buy"
                    | "http://opds-spec.org/acquisition/borrow"
                    | "http://opds-spec.org/acquisition/subscribe"
            )
        {
            OpdsLinkKind::InteractionRequired
        } else if address.is_none() {
            OpdsLinkKind::UnsupportedAddress
        } else if relation == "http://opds-spec.org/acquisition/sample" {
            OpdsLinkKind::Preview
        } else if relation == "http://opds-spec.org/acquisition/open-access" {
            OpdsLinkKind::DirectDownload
        } else {
            OpdsLinkKind::Other
        };
        let length = match link.attribute(Namespace::Unbound, "length") {
            None => Opds12LengthState::Missing,
            Some(v) if !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()) => v
                .parse()
                .map(Opds12LengthState::Declared)
                .unwrap_or(Opds12LengthState::Unrecognized),
            Some(_) => Opds12LengthState::Unrecognized,
        };
        result.push(Opds12Link {
            href: href.map(|s| Zeroizing::new(s.to_owned())),
            relation: relation.to_owned(),
            address,
            media_type: media_type.map(str::to_owned),
            length,
            kind,
            record: record(link, source),
        });
    }
    Ok(result)
}
fn resolve(base: &Url, href: Option<&str>) -> Result<Option<OpdsAddress>, Error> {
    let Some(href) = href else {
        return Ok(None);
    };
    if href.is_empty() {
        return Ok(None);
    }
    reader::check_address_text(href)?;
    let Ok(url) = base.join(href) else {
        return Ok(None);
    };
    if url.as_str().len() > MAX_ADDRESS {
        return Err(Error::InvalidAddress);
    }
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Ok(None);
    }
    SourceUri::from_owned(url.into())
        .map(OpdsAddress)
        .map(Some)
        .map_err(|_| Error::InvalidAddress)
}
