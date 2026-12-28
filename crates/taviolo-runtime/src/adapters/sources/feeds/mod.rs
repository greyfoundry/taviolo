//! Bounded UTF-8 RSS2/Atom1 observations. Parsing does not fetch, admit or commit.
mod parser;
use crate::persistence::{acquisitions::SourceUri, catalogue::SourceItemIdentifier};
pub use parser::parse_feed;
use std::fmt;
use zeroize::Zeroizing;

/// Validated caller-supplied ceilings; no implicit production defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedLimits {
    bytes: usize,
    entries: usize,
    depth: usize,
    text: usize,
    representations: usize,
}
impl FeedLimits {
    /// Maximum supplied document bytes; a finite input ceiling, not a completion size.
    #[must_use]
    pub fn max_bytes(self) -> u32 {
        self.bytes as u32
    }
    /// Maximum entries in one complete supplied document.
    #[must_use]
    pub fn max_entries(self) -> u16 {
        self.entries as u16
    }
    /// Maximum nested element depth.
    #[must_use]
    pub fn max_depth(self) -> u8 {
        self.depth as u8
    }
    /// Maximum decoded text or attribute bytes.
    #[must_use]
    pub fn max_text_bytes(self) -> u32 {
        self.text as u32
    }
    /// Maximum declared representations per entry.
    #[must_use]
    pub fn max_representations(self) -> u8 {
        self.representations as u8
    }
    /// # Errors
    /// All values must be positive: bytes<=4MiB, entries<=256, depth<=64,
    /// text/attribute bytes<=64KiB, enclosure representations per entry<=16.
    pub fn new(
        bytes: u32,
        entries: u16,
        depth: u8,
        text: u32,
        representations: u8,
    ) -> Result<Self, FeedError> {
        if bytes == 0
            || bytes > 4 * 1024 * 1024
            || entries == 0
            || entries > 256
            || depth == 0
            || depth > 64
            || text == 0
            || text > 64 * 1024
            || representations == 0
            || representations > 16
        {
            return Err(FeedError::InvalidLimits);
        }
        Ok(Self {
            bytes: bytes as usize,
            entries: entries as usize,
            depth: depth as usize,
            text: text as usize,
            representations: representations as usize,
        })
    }
}
/// Fixed diagnostics never contain source input, addresses or parser details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedError {
    InvalidLimits,
    LimitExceeded,
    UnsupportedEncoding,
    UnsupportedFormat,
    UnsupportedMarkup,
    InvalidDocument,
    InvalidAddress,
    InvalidRepresentation,
    DuplicateIdentity,
}
impl fmt::Display for FeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLimits => "invalid feed limits",
            Self::LimitExceeded => "feed limit exceeded",
            Self::UnsupportedEncoding => "unsupported feed encoding",
            Self::UnsupportedFormat => "unsupported feed format",
            Self::UnsupportedMarkup => "unsupported feed markup",
            Self::InvalidDocument => "invalid feed document",
            Self::InvalidAddress => "unsupported feed address",
            Self::InvalidRepresentation => "invalid feed representation",
            Self::DuplicateIdentity => "duplicate feed identity",
        })
    }
}
impl std::error::Error for FeedError {}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedFormat {
    Rss2,
    Atom1,
}
/// Only an explicit provider ID can become a catalogue identity. No fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedIdentity {
    Explicit(SourceItemIdentifier),
    Missing,
    Unsupported,
}
/// Known timestamps may precede the Unix epoch; native consumers validate their domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublicationState {
    Missing,
    Unrecognized,
    Known(i64),
}
pub struct FeedPublication {
    raw: Option<String>,
    state: PublicationState,
}
impl FeedPublication {
    #[must_use]
    pub fn state(&self) -> PublicationState {
        self.state
    }
    /// Original decoded publication field, not updated/build/discovery time. Do not log.
    #[must_use]
    pub fn raw(&self) -> Option<&str> {
        self.raw.as_deref()
    }
}
impl fmt::Debug for FeedPublication {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeedPublication")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}
/// Private source navigation/resolution data, never an identity or effect permission.
/// Owned final storage is zeroized; caller/parser/URL-library copies are not guaranteed erased.
pub struct FeedAddress(Zeroizing<String>);
impl FeedAddress {
    /// Explicit private exposure for trusted composition. Do not log or publish.
    #[must_use]
    pub fn expose_address(&self) -> &str {
        &self.0
    }
    /// Convert a selected address to the existing native HTTP input; no fetch or grant.
    /// # Errors
    /// Refuses an address incompatible with native HTTP input validation.
    pub fn into_source_uri(mut self) -> Result<SourceUri, FeedError> {
        SourceUri::from_owned(std::mem::take(&mut *self.0)).map_err(|_| FeedError::InvalidAddress)
    }
}
impl fmt::Debug for FeedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FeedAddress([REDACTED])")
    }
}
pub struct FeedRepresentation {
    address: FeedAddress,
    media_type: Option<String>,
    byte_length: Option<u64>,
}
impl FeedRepresentation {
    #[must_use]
    pub fn address(&self) -> &FeedAddress {
        &self.address
    }
    /// Source-declared metadata; no verification or format support is implied. Do not log.
    #[must_use]
    pub fn media_type(&self) -> Option<&str> {
        self.media_type.as_deref()
    }
    #[must_use]
    pub fn byte_length(&self) -> Option<u64> {
        self.byte_length
    }
    #[must_use]
    pub fn into_address(self) -> FeedAddress {
        self.address
    }
}
impl fmt::Debug for FeedRepresentation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FeedRepresentation([REDACTED])")
    }
}
pub struct FeedEntry {
    identity: FeedIdentity,
    publication: FeedPublication,
    representations: Vec<FeedRepresentation>,
}
impl FeedEntry {
    #[must_use]
    pub fn identity(&self) -> &FeedIdentity {
        &self.identity
    }
    #[must_use]
    pub fn publication(&self) -> &FeedPublication {
        &self.publication
    }
    #[must_use]
    pub fn representations(&self) -> &[FeedRepresentation] {
        &self.representations
    }
    #[must_use]
    pub fn into_representations(self) -> Vec<FeedRepresentation> {
        self.representations
    }
}
impl fmt::Debug for FeedEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeedEntry")
            .field("representations", &self.representations.len())
            .finish_non_exhaustive()
    }
}
/// One complete parsed document in source order. No next link does not prove exhaustion.
pub struct FeedPage {
    format: FeedFormat,
    entries: Vec<FeedEntry>,
    continuation: Option<FeedAddress>,
}
impl FeedPage {
    #[must_use]
    pub fn format(&self) -> FeedFormat {
        self.format
    }
    #[must_use]
    pub fn entries(&self) -> &[FeedEntry] {
        &self.entries
    }
    #[must_use]
    pub fn continuation(&self) -> Option<&FeedAddress> {
        self.continuation.as_ref()
    }
    #[must_use]
    pub fn into_parts(self) -> (Vec<FeedEntry>, Option<FeedAddress>) {
        (self.entries, self.continuation)
    }
}
impl fmt::Debug for FeedPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeedPage")
            .field("format", &self.format)
            .field("entries", &self.entries.len())
            .field("has_continuation", &self.continuation.is_some())
            .finish_non_exhaustive()
    }
}
