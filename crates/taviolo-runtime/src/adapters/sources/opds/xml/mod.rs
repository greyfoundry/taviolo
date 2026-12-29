//! Supplied OPDS 1.2 Atom observations with independent XML ceilings.
mod mapping;
mod model;
mod reader;
pub use mapping::parse_opds12;
pub use model::*;

/// Caller-selected bounds. Construction validates every field without defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12Bounds {
    pub bytes: u32,
    pub entries: u16,
    pub depth: u8,
    pub text: u32,
    pub links: u16,
    pub events: u32,
    pub attributes: u16,
    pub namespaces: u16,
}

/// Independent XML ceilings, unrelated to admission budgets or HTTP completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12Limits {
    bytes: usize,
    entries: usize,
    depth: usize,
    text: usize,
    links: usize,
    events: usize,
    attributes: usize,
    namespaces: usize,
}
impl Opds12Limits {
    /// Copies all eight caller-selected validated ceilings without defaults or clamping.
    pub fn bounds(self) -> Opds12Bounds {
        Opds12Bounds {
            bytes: self.bytes as u32,
            entries: self.entries as u16,
            depth: self.depth as u8,
            text: self.text as u32,
            links: self.links as u16,
            events: self.events as u32,
            attributes: self.attributes as u16,
            namespaces: self.namespaces as u16,
        }
    }
    /// Positive bounds: 4 MiB input, 256 entries, depth 64, 64 KiB per decoded
    /// text/attribute/name, 64 direct links per feed/entry, 65,536 reader events,
    /// 128 attributes per element and 1,024 namespace declarations per document.
    /// # Errors
    /// Returns a fixed diagnostic when any ceiling is zero or exceeds its maximum.
    pub fn new(bounds: Opds12Bounds) -> Result<Self, Opds12Error> {
        let Opds12Bounds {
            bytes,
            entries,
            depth,
            text,
            links,
            events,
            attributes,
            namespaces,
        } = bounds;
        if bytes == 0
            || bytes > 4 * 1024 * 1024
            || entries == 0
            || entries > 256
            || depth == 0
            || depth > 64
            || text == 0
            || text > 65536
            || links == 0
            || links > 64
            || events == 0
            || events > 65536
            || attributes == 0
            || attributes > 128
            || namespaces == 0
            || namespaces > 1024
        {
            return Err(Opds12Error::InvalidLimits);
        }
        Ok(Self {
            bytes: bytes as usize,
            entries: entries as usize,
            depth: depth as usize,
            text: text as usize,
            links: links as usize,
            events: events as usize,
            attributes: attributes as usize,
            namespaces: namespaces as usize,
        })
    }
}

/// Fixed diagnostics never embed document, address, identifier or parser details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12Error {
    InvalidLimits,
    LimitExceeded,
    UnsupportedEncoding,
    UnsupportedFormat,
    UnsupportedMarkup,
    InvalidDocument,
    InvalidAddress,
    DuplicateField,
    DuplicateIdentity,
    AmbiguousNavigation,
}
impl std::fmt::Display for Opds12Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidLimits => "invalid OPDS XML limits",
            Self::LimitExceeded => "OPDS XML limit exceeded",
            Self::UnsupportedEncoding => "unsupported OPDS XML encoding",
            Self::UnsupportedFormat => "unsupported OPDS XML format",
            Self::UnsupportedMarkup => "unsupported OPDS XML markup",
            Self::InvalidDocument => "invalid OPDS XML document",
            Self::InvalidAddress => "unsupported OPDS XML address",
            Self::DuplicateField => "duplicate OPDS XML field",
            Self::DuplicateIdentity => "duplicate OPDS XML identity",
            Self::AmbiguousNavigation => "ambiguous OPDS XML navigation",
        })
    }
}
impl std::error::Error for Opds12Error {}
