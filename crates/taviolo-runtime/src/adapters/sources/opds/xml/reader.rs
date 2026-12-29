use super::{Opds12Error as Error, Opds12Limits};
use quick_xml::{
    XmlVersion,
    events::{BytesStart, Event},
    name::ResolveResult,
    reader::NsReader,
};
use std::{collections::HashSet, ops::Range, sync::Arc};
use url::Url;

pub(super) const ATOM: &str = "http://www.w3.org/2005/Atom";
const OPDS: &str = "http://opds-spec.org/2010/catalog";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
pub(super) const MAX_ADDRESS: usize = 8192;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Namespace {
    Unbound,
    Atom,
    Opds,
    Xml,
    Other,
}
pub(super) struct Attribute {
    pub namespace: Namespace,
    pub local: String,
    pub value: String,
}
pub(super) struct Node {
    pub namespace: Namespace,
    pub local: String,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Node>,
    pub text: String,
    pub base: Arc<Url>,
    pub range: Range<usize>,
}
impl Node {
    pub fn is(&self, ns: Namespace, local: &str) -> bool {
        self.namespace == ns && self.local == local
    }
    pub fn attribute(&self, ns: Namespace, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.namespace == ns && a.local == local)
            .map(|a| a.value.as_str())
    }
}
fn namespace(value: ResolveResult<'_>) -> Result<Namespace, Error> {
    match value {
        ResolveResult::Unbound => Ok(Namespace::Unbound),
        ResolveResult::Unknown(_) => Err(Error::InvalidDocument),
        ResolveResult::Bound(ns) => Ok(match ns.as_ref() {
            ATOM => Namespace::Atom,
            OPDS => Namespace::Opds,
            XML => Namespace::Xml,
            _ => Namespace::Other,
        }),
    }
}
fn xml_character(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{a}' | '\u{d}' | '\u{20}'..='\u{d7ff}' |
        '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}
fn checked_text(value: &str, limits: Opds12Limits) -> Result<(), Error> {
    if value.len() > limits.text {
        return Err(Error::LimitExceeded);
    }
    if !value.chars().all(xml_character) {
        return Err(Error::InvalidDocument);
    }
    Ok(())
}
fn attributes(
    reader: &NsReader<&[u8]>,
    start: &BytesStart<'_>,
    limits: Opds12Limits,
    declarations: &mut usize,
) -> Result<Vec<Attribute>, Error> {
    let mut result = Vec::new();
    let mut expanded = HashSet::new();
    for (index, attr) in start.attributes().enumerate() {
        if index >= limits.attributes {
            return Err(Error::LimitExceeded);
        }
        let attr = attr.map_err(|_| Error::InvalidDocument)?;
        checked_text(attr.key.as_ref(), limits)?;
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| Error::InvalidDocument)?;
        checked_text(&value, limits)?;
        if attr.key.as_ref() == "xmlns" || attr.key.as_ref().starts_with("xmlns:") {
            *declarations += 1;
            if *declarations > limits.namespaces {
                return Err(Error::LimitExceeded);
            }
            continue;
        }
        let (ns, local) = reader.resolver().resolve_attribute(attr.key);
        let expanded_ns = match &ns {
            ResolveResult::Unbound => None,
            ResolveResult::Bound(n) => {
                checked_text(n.as_ref(), limits)?;
                Some(n.as_ref().to_owned())
            }
            ResolveResult::Unknown(_) => return Err(Error::InvalidDocument),
        };
        if !expanded.insert((expanded_ns, local.as_ref().to_owned())) {
            return Err(Error::DuplicateField);
        }
        let ns = namespace(ns)?;
        // Unknown attributes are retained exactly in original XML, not multiplied
        // into decoded extension objects or interpreted as Atom attributes.
        if matches!(ns, Namespace::Unbound | Namespace::Xml) {
            result.push(Attribute {
                namespace: ns,
                local: local.as_ref().to_owned(),
                value: value.into_owned(),
            });
        }
    }
    Ok(result)
}
fn append(frames: &mut [Node], text: &str, limits: Opds12Limits) -> Result<(), Error> {
    checked_text(text, limits)?;
    if let Some(last) = frames.last_mut() {
        if last
            .text
            .len()
            .checked_add(text.len())
            .is_none_or(|n| n > limits.text)
        {
            return Err(Error::LimitExceeded);
        }
        last.text.push_str(text);
    } else if !text
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
    {
        return Err(Error::InvalidDocument);
    }
    Ok(())
}
fn declaration(
    value: &quick_xml::events::BytesDecl<'_>,
    limits: Opds12Limits,
) -> Result<(), Error> {
    if value.version().map_err(|_| Error::InvalidDocument)? != "1.0" {
        return Err(Error::UnsupportedFormat);
    }
    let start = BytesStart::from_content(value.as_ref(), 3);
    let mut previous = 0;
    for (i, attr) in start.attributes().enumerate() {
        if i >= limits.attributes {
            return Err(Error::LimitExceeded);
        }
        let attr = attr.map_err(|_| Error::InvalidDocument)?;
        let value = attr.value.as_ref();
        checked_text(value, limits)?;
        let rank = match attr.key.as_ref() {
            "version" if value == "1.0" => 1,
            "encoding" if value.eq_ignore_ascii_case("utf-8") => 2,
            "encoding" => return Err(Error::UnsupportedEncoding),
            "standalone" if matches!(value, "yes" | "no") => 3,
            _ => return Err(Error::InvalidDocument),
        };
        if rank <= previous {
            return Err(Error::InvalidDocument);
        }
        previous = rank;
    }
    Ok(())
}
pub(super) fn document(body: &[u8], base: &Url, limits: Opds12Limits) -> Result<Node, Error> {
    if body.len() > limits.bytes {
        return Err(Error::LimitExceeded);
    }
    let input = std::str::from_utf8(body).map_err(|_| Error::UnsupportedEncoding)?;
    if !input.chars().all(xml_character) {
        return Err(Error::InvalidDocument);
    }
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let offset = body.len() - input.len();
    let mut reader = NsReader::from_str(input);
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().check_comments = true;
    reader.config_mut().check_end_names = true;
    reader
        .resolver_mut()
        .set_max_namespace_bindings(limits.namespaces);
    let mut frames: Vec<Node> = Vec::new();
    let mut root = None;
    let mut declarations = 0;
    let mut entries = 0;
    let mut events = 0;
    loop {
        let start_offset = reader.buffer_position() as usize + offset;
        let (ns, event) = reader.read_resolved_event().map_err(|e| match e {
            quick_xml::Error::Namespace(quick_xml::name::NamespaceError::TooManyBindings(_)) => {
                Error::LimitExceeded
            }
            _ => Error::InvalidDocument,
        })?;
        events += 1;
        if events > limits.events {
            return Err(Error::LimitExceeded);
        }
        match event {
            Event::Start(start) => {
                if root.is_some() {
                    return Err(Error::InvalidDocument);
                }
                if frames.len() >= limits.depth {
                    return Err(Error::LimitExceeded);
                }
                let ns = namespace(ns)?;
                let local = start.local_name();
                let local = local.as_ref();
                checked_text(local, limits)?;
                if ns == Namespace::Atom && local == "entry" {
                    entries += 1;
                    if entries > limits.entries {
                        return Err(Error::LimitExceeded);
                    }
                    if !frames.is_empty()
                        && !(frames.len() == 1 && frames[0].is(Namespace::Atom, "feed"))
                    {
                        return Err(Error::InvalidDocument);
                    }
                }
                let attributes = attributes(&reader, &start, limits, &mut declarations)?;
                let inherited = frames
                    .last()
                    .map(|f| Arc::clone(&f.base))
                    .unwrap_or_else(|| Arc::new(base.clone()));
                let xml_base = attributes
                    .iter()
                    .find(|a| a.namespace == Namespace::Xml && a.local == "base");
                let base = match xml_base.map(|a| a.value.as_str()) {
                    None | Some("") => inherited,
                    Some(value) => {
                        check_address_text(value)?;
                        let joined = inherited.join(value).map_err(|_| Error::InvalidAddress)?;
                        if joined.as_str().len() > MAX_ADDRESS {
                            return Err(Error::InvalidAddress);
                        }
                        Arc::new(joined)
                    }
                };
                frames.push(Node {
                    namespace: ns,
                    local: local.to_owned(),
                    attributes,
                    children: Vec::new(),
                    text: String::new(),
                    base,
                    range: start_offset..start_offset,
                });
            }
            Event::End(_) => {
                let mut node = frames.pop().ok_or(Error::InvalidDocument)?;
                node.range.end = reader.buffer_position() as usize + offset;
                if let Some(parent) = frames.last_mut() {
                    parent.children.push(node);
                } else {
                    root = Some(node);
                }
            }
            Event::Text(t) => append(&mut frames, &t.xml_content(XmlVersion::Implicit1_0), limits)?,
            Event::CData(t) => {
                if frames.is_empty() {
                    return Err(Error::InvalidDocument);
                }
                append(&mut frames, &t.xml_content(XmlVersion::Implicit1_0), limits)?;
            }
            Event::GeneralRef(r) => {
                if let Some(c) = r.resolve_char_ref().map_err(|_| Error::InvalidDocument)? {
                    if !xml_character(c) {
                        return Err(Error::InvalidDocument);
                    }
                    append(&mut frames, c.encode_utf8(&mut [0; 4]), limits)?;
                } else {
                    append(
                        &mut frames,
                        quick_xml::escape::resolve_xml_entity(&r)
                            .ok_or(Error::UnsupportedMarkup)?,
                        limits,
                    )?;
                }
            }
            Event::Decl(d) => {
                if start_offset != offset {
                    return Err(Error::InvalidDocument);
                }
                declaration(&d, limits)?;
            }
            Event::DocType(_) => return Err(Error::UnsupportedMarkup),
            Event::Comment(t) => checked_text(t.as_ref(), limits)?,
            Event::PI(t) => checked_text(t.as_ref(), limits)?,
            Event::Eof => break,
            Event::Empty(_) => return Err(Error::InvalidDocument),
        }
    }
    if !frames.is_empty() {
        return Err(Error::InvalidDocument);
    }
    root.ok_or(Error::InvalidDocument)
}
pub(super) fn check_address_text(value: &str) -> Result<(), Error> {
    if value.is_empty()
        || value.len() > MAX_ADDRESS
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(Error::InvalidAddress);
    }
    Ok(())
}
