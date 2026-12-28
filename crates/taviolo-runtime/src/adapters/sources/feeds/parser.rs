use super::*;
use quick_xml::{
    XmlVersion,
    events::{BytesStart, Event},
    name::ResolveResult,
    reader::NsReader,
};
use std::collections::HashSet;
use url::Url;

const ATOM: &str = "http://www.w3.org/2005/Atom";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const MAX_ADDRESS: usize = 8192;
const MAX_ATTRIBUTES: usize = 64;
const MAX_NAMESPACES: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Rss,
    Atom,
    Channel,
    Entry,
    Identity,
    Publication,
    Other,
}
struct Frame {
    kind: Kind,
    base: Url,
    text: String,
    text_bytes: usize,
}
#[derive(Default)]
struct Entry {
    identity: Option<String>,
    published: Option<String>,
    representations: Vec<FeedRepresentation>,
}
#[derive(Default)]
struct Attributes {
    base: Option<String>,
    version: Option<String>,
    rel: Option<String>,
    href: Option<String>,
    url: Option<String>,
    media_type: Option<String>,
    length: Option<String>,
}

/// Decode one bounded UTF-8 XML1.0 RSS2/Atom1 document; performs no IO.
/// Source order, explicit identities, publication observations and enclosure choices
/// are retained. Navigation is private source data; its absence is not exhaustion.
/// # Errors
/// Refuses unsupported format/encoding/markup, ambiguous fields/identities, invalid
/// resolution data, incomplete XML and exceeded limits without returning a partial page.
pub fn parse_feed(
    body: &[u8],
    document_address: &str,
    limits: FeedLimits,
) -> Result<FeedPage, FeedError> {
    if body.len() > limits.bytes {
        return Err(FeedError::LimitExceeded);
    }
    let input = std::str::from_utf8(body).map_err(|_| FeedError::UnsupportedEncoding)?;
    if !input.chars().all(xml_character) {
        return Err(FeedError::InvalidDocument);
    }
    let document_base = absolute_address(document_address)?;
    let mut reader = NsReader::from_str(input.strip_prefix('\u{feff}').unwrap_or(input));
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().check_comments = true;
    reader.config_mut().check_end_names = true;
    reader
        .resolver_mut()
        .set_max_namespace_bindings(MAX_NAMESPACES);
    let mut frames: Vec<Frame> = Vec::new();
    let mut format = None;
    let mut channels = 0;
    let mut root_closed = false;
    let mut declaration = false;
    let mut entry: Option<Entry> = None;
    let mut entries = Vec::new();
    let mut identities = HashSet::new();
    let mut continuation = None;
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(|error| match error {
            quick_xml::Error::Namespace(quick_xml::name::NamespaceError::TooManyBindings(_)) => {
                FeedError::LimitExceeded
            }
            _ => FeedError::InvalidDocument,
        })?;
        match event {
            Event::Start(start) => {
                if root_closed {
                    return Err(FeedError::InvalidDocument);
                }
                if frames.len() >= limits.depth {
                    return Err(FeedError::LimitExceeded);
                }
                let ns = match namespace {
                    ResolveResult::Unbound => None,
                    ResolveResult::Bound(ns) if ns.as_ref() == ATOM => Some(ATOM),
                    ResolveResult::Bound(_) => Some("other namespace"),
                    ResolveResult::Unknown(_) => return Err(FeedError::InvalidDocument),
                };
                let local = start.local_name();
                let local = local.as_ref();
                let parent = frames.last().map(|f| f.kind);
                if matches!(parent, Some(Kind::Identity | Kind::Publication)) {
                    return Err(FeedError::InvalidDocument);
                }
                let kind = match (parent, ns, local) {
                    (None, None, "rss") => Kind::Rss,
                    (None, Some(ATOM), "feed") => Kind::Atom,
                    (None, _, _) => return Err(FeedError::UnsupportedFormat),
                    (Some(Kind::Rss), None, "channel") => Kind::Channel,
                    (Some(Kind::Channel), None, "item")
                    | (Some(Kind::Atom), Some(ATOM), "entry") => Kind::Entry,
                    (Some(Kind::Entry), Some(ATOM), "id") if format == Some(FeedFormat::Atom1) => {
                        Kind::Identity
                    }
                    (Some(Kind::Entry), None, "guid") if format == Some(FeedFormat::Rss2) => {
                        Kind::Identity
                    }
                    (Some(Kind::Entry), Some(ATOM), "published")
                        if format == Some(FeedFormat::Atom1) =>
                    {
                        Kind::Publication
                    }
                    (Some(Kind::Entry), None, "pubDate") if format == Some(FeedFormat::Rss2) => {
                        Kind::Publication
                    }
                    _ => Kind::Other,
                };
                let attrs = attributes(&reader, &start, limits)?;
                let inherited = frames.last().map(|f| &f.base).unwrap_or(&document_base);
                let base = match attrs.base.as_deref() {
                    Some("") | None => inherited.clone(),
                    Some(value) => relative_address(inherited, value)?,
                };
                match kind {
                    Kind::Rss => {
                        if attrs.version.as_deref() != Some("2.0") {
                            return Err(FeedError::UnsupportedFormat);
                        }
                        format = Some(FeedFormat::Rss2);
                    }
                    Kind::Atom => format = Some(FeedFormat::Atom1),
                    Kind::Channel => {
                        channels += 1;
                        if channels != 1 {
                            return Err(FeedError::InvalidDocument);
                        }
                    }
                    Kind::Entry => {
                        if entries.len() >= limits.entries {
                            return Err(FeedError::LimitExceeded);
                        }
                        entry = Some(Entry::default());
                    }
                    _ => {}
                }
                let atom_link = ns == Some(ATOM) && local == "link";
                let rss_enclosure = format == Some(FeedFormat::Rss2)
                    && parent == Some(Kind::Entry)
                    && ns.is_none()
                    && local == "enclosure";
                let atom_enclosure = format == Some(FeedFormat::Atom1)
                    && parent == Some(Kind::Entry)
                    && atom_link
                    && attrs.rel.as_deref() == Some("enclosure");
                let next = matches!(parent, Some(Kind::Atom | Kind::Channel))
                    && atom_link
                    && attrs.rel.as_deref() == Some("next");
                if rss_enclosure || atom_enclosure {
                    let owner = entry.as_mut().ok_or(FeedError::InvalidDocument)?;
                    if owner.representations.len() >= limits.representations {
                        return Err(FeedError::LimitExceeded);
                    }
                    let href = if rss_enclosure { attrs.url } else { attrs.href };
                    let address = relative_address(
                        &base,
                        href.as_deref().ok_or(FeedError::InvalidRepresentation)?,
                    )?;
                    let byte_length = attrs
                        .length
                        .map(|s| {
                            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                                return Err(FeedError::InvalidRepresentation);
                            }
                            s.parse().map_err(|_| FeedError::InvalidRepresentation)
                        })
                        .transpose()?;
                    owner.representations.push(FeedRepresentation {
                        address: private_address(address),
                        media_type: attrs.media_type,
                        byte_length,
                    });
                } else if next {
                    if continuation.is_some() {
                        return Err(FeedError::InvalidDocument);
                    }
                    continuation = Some(private_address(relative_address(
                        &base,
                        attrs.href.as_deref().ok_or(FeedError::InvalidAddress)?,
                    )?));
                }
                frames.push(Frame {
                    kind,
                    base,
                    text: String::new(),
                    text_bytes: 0,
                });
            }
            Event::End(_) => {
                let frame = frames.pop().ok_or(FeedError::InvalidDocument)?;
                match frame.kind {
                    Kind::Identity => set_once(
                        &mut entry.as_mut().ok_or(FeedError::InvalidDocument)?.identity,
                        frame.text,
                    )?,
                    Kind::Publication => set_once(
                        &mut entry.as_mut().ok_or(FeedError::InvalidDocument)?.published,
                        frame.text,
                    )?,
                    Kind::Entry => {
                        let entry = entry.take().ok_or(FeedError::InvalidDocument)?;
                        let identity = match entry.identity {
                            None => FeedIdentity::Missing,
                            Some(text) => match SourceItemIdentifier::parse(&text) {
                                Err(_) => FeedIdentity::Unsupported,
                                Ok(id) => {
                                    if !identities.insert(text) {
                                        return Err(FeedError::DuplicateIdentity);
                                    }
                                    FeedIdentity::Explicit(id)
                                }
                            },
                        };
                        entries.push(FeedEntry {
                            identity,
                            publication: publication(
                                entry.published,
                                format.ok_or(FeedError::InvalidDocument)?,
                            ),
                            representations: entry.representations,
                        });
                    }
                    Kind::Rss | Kind::Atom => root_closed = true,
                    _ => {}
                }
            }
            Event::Text(text) => append_text(
                &mut frames,
                &text.xml_content(XmlVersion::Implicit1_0),
                limits,
            )?,
            Event::CData(text) => {
                if frames.is_empty() {
                    return Err(FeedError::InvalidDocument);
                }
                append_text(
                    &mut frames,
                    &text.xml_content(XmlVersion::Implicit1_0),
                    limits,
                )?;
            }
            Event::GeneralRef(reference) => {
                if let Some(character) = reference
                    .resolve_char_ref()
                    .map_err(|_| FeedError::InvalidDocument)?
                {
                    if !xml_character(character) {
                        return Err(FeedError::InvalidDocument);
                    }
                    append_text(&mut frames, character.encode_utf8(&mut [0; 4]), limits)?;
                } else {
                    let text = quick_xml::escape::resolve_xml_entity(&reference)
                        .ok_or(FeedError::UnsupportedMarkup)?;
                    append_text(&mut frames, text, limits)?;
                }
            }
            Event::Decl(decl) => {
                if declaration || format.is_some() || !frames.is_empty() {
                    return Err(FeedError::InvalidDocument);
                }
                declaration = true;
                check_declaration(&decl, limits)?;
            }
            Event::DocType(_) => return Err(FeedError::UnsupportedMarkup),
            Event::Comment(_) | Event::PI(_) => {}
            Event::Eof => break,
            Event::Empty(_) => return Err(FeedError::InvalidDocument),
        }
    }
    let format = format.ok_or(FeedError::InvalidDocument)?;
    if !root_closed || !frames.is_empty() || (format == FeedFormat::Rss2 && channels != 1) {
        return Err(FeedError::InvalidDocument);
    }
    Ok(FeedPage {
        format,
        entries,
        continuation,
    })
}

fn attributes(
    reader: &NsReader<&[u8]>,
    start: &BytesStart<'_>,
    limits: FeedLimits,
) -> Result<Attributes, FeedError> {
    let mut result = Attributes::default();
    for (index, attribute) in start.attributes().enumerate() {
        if index >= MAX_ATTRIBUTES {
            return Err(FeedError::LimitExceeded);
        }
        let attribute = attribute.map_err(|_| FeedError::InvalidDocument)?;
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| FeedError::InvalidDocument)?;
        if value.len() > limits.text {
            return Err(FeedError::LimitExceeded);
        }
        if !value.chars().all(xml_character) {
            return Err(FeedError::InvalidDocument);
        }
        let (namespace, local) = reader.resolver().resolve_attribute(attribute.key);
        let target = match (namespace, local.as_ref()) {
            (ResolveResult::Bound(ns), "base") if ns.as_ref() == XML => Some(&mut result.base),
            (ResolveResult::Unbound, "version") => Some(&mut result.version),
            (ResolveResult::Unbound, "rel") => Some(&mut result.rel),
            (ResolveResult::Unbound, "href") => Some(&mut result.href),
            (ResolveResult::Unbound, "url") => Some(&mut result.url),
            (ResolveResult::Unbound, "type") => Some(&mut result.media_type),
            (ResolveResult::Unbound, "length") => Some(&mut result.length),
            (ResolveResult::Unknown(_), _) => return Err(FeedError::InvalidDocument),
            _ => None,
        };
        if let Some(target) = target {
            set_once(target, value.into_owned())?;
        }
    }
    Ok(result)
}
fn set_once(target: &mut Option<String>, value: String) -> Result<(), FeedError> {
    if target.is_some() {
        return Err(FeedError::InvalidDocument);
    }
    *target = Some(value);
    Ok(())
}
fn append_text(frames: &mut [Frame], value: &str, limits: FeedLimits) -> Result<(), FeedError> {
    if let Some(frame) = frames.last_mut() {
        frame.text_bytes = frame
            .text_bytes
            .checked_add(value.len())
            .ok_or(FeedError::LimitExceeded)?;
        if frame.text_bytes > limits.text {
            return Err(FeedError::LimitExceeded);
        }
        if matches!(frame.kind, Kind::Identity | Kind::Publication) {
            frame.text.push_str(value);
        }
    } else if !value.trim().is_empty() {
        return Err(FeedError::InvalidDocument);
    }
    Ok(())
}
fn xml_character(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{a}' | '\u{d}' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}
fn check_address_text(text: &str) -> Result<(), FeedError> {
    if text.is_empty()
        || text.len() > MAX_ADDRESS
        || text.trim() != text
        || text.chars().any(char::is_control)
    {
        return Err(FeedError::InvalidAddress);
    }
    Ok(())
}
fn checked_address(url: Url) -> Result<Url, FeedError> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || url.as_str().len() > MAX_ADDRESS
    {
        return Err(FeedError::InvalidAddress);
    }
    Ok(url)
}
fn absolute_address(text: &str) -> Result<Url, FeedError> {
    check_address_text(text)?;
    checked_address(Url::parse(text).map_err(|_| FeedError::InvalidAddress)?)
}
fn relative_address(base: &Url, text: &str) -> Result<Url, FeedError> {
    check_address_text(text)?;
    checked_address(base.join(text).map_err(|_| FeedError::InvalidAddress)?)
}
fn private_address(url: Url) -> FeedAddress {
    FeedAddress(Zeroizing::new(url.into()))
}
fn publication(raw: Option<String>, format: FeedFormat) -> FeedPublication {
    let timestamp = raw.as_deref().and_then(|text| match format {
        FeedFormat::Atom1 => {
            time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
                .ok()
                .map(|date| date.unix_timestamp())
        }
        FeedFormat::Rss2 => httpdate::parse_http_date(text).ok().and_then(|date| {
            match date.duration_since(std::time::UNIX_EPOCH) {
                Ok(duration) => i64::try_from(duration.as_secs()).ok(),
                Err(error) => i64::try_from(error.duration().as_secs())
                    .ok()
                    .map(|seconds| -seconds),
            }
        }),
    });
    let state = match (raw.is_some(), timestamp) {
        (_, Some(seconds)) => PublicationState::Known(seconds),
        (true, None) => PublicationState::Unrecognized,
        (false, None) => PublicationState::Missing,
    };
    FeedPublication { raw, state }
}

fn check_declaration(
    declaration: &quick_xml::events::BytesDecl<'_>,
    limits: FeedLimits,
) -> Result<(), FeedError> {
    if declaration
        .version()
        .map_err(|_| FeedError::InvalidDocument)?
        != "1.0"
    {
        return Err(FeedError::UnsupportedFormat);
    }
    let start = BytesStart::from_content(declaration.as_ref(), 3);
    let mut previous_rank = 0;
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|_| FeedError::InvalidDocument)?;
        let value = attribute.value.as_ref();
        if value.len() > limits.text {
            return Err(FeedError::LimitExceeded);
        }
        let rank = match attribute.key.as_ref() {
            "version" if value == "1.0" => 1,
            "encoding" if value.eq_ignore_ascii_case("utf-8") => 2,
            "encoding" => return Err(FeedError::UnsupportedEncoding),
            "standalone" if matches!(value, "yes" | "no") => 3,
            _ => return Err(FeedError::InvalidDocument),
        };
        if rank <= previous_rank {
            return Err(FeedError::InvalidDocument);
        }
        previous_rank = rank;
    }
    Ok(())
}
