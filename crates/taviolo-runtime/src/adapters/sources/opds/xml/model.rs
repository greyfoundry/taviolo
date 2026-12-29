use super::super::{
    OpdsAddress, OpdsIdentity, OpdsLinkKind, OpdsNavigationState, OpdsPublicationTime,
};
use std::{fmt, ops::Range, sync::Arc};
use zeroize::Zeroizing;

/// Observed structure, not certification of OPDS conformance or provider support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12DocumentKind {
    AcquisitionFeed,
    NavigationFeed,
    MixedFeed,
    UnclassifiedFeed,
    StandaloneEntry,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12EntryKind {
    Acquisition,
    Navigation,
    Unclassified,
}

/// Exact original XML bytes, shared rather than repeatedly copied for nested records.
pub struct Opds12XmlRecord {
    pub(super) source: Arc<Zeroizing<Vec<u8>>>,
    pub(super) range: Range<usize>,
}
impl Opds12XmlRecord {
    /// Private source bytes; callers must not log or publish them.
    #[must_use]
    pub fn expose_xml(&self) -> &[u8] {
        &self.source[self.range.clone()]
    }
}
impl fmt::Debug for Opds12XmlRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Opds12XmlRecord([REDACTED])")
    }
}

/// Source-declared length, never verified bytes, a reservation or transfer length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12LengthState {
    Missing,
    Declared(u64),
    Unrecognized,
}
pub struct Opds12Link {
    pub(super) href: Option<Zeroizing<String>>,
    pub(super) relation: String,
    pub(super) address: Option<OpdsAddress>,
    pub(super) media_type: Option<String>,
    pub(super) length: Opds12LengthState,
    pub(super) kind: OpdsLinkKind,
    pub(super) record: Opds12XmlRecord,
}
impl Opds12Link {
    #[must_use]
    pub fn private_href(&self) -> Option<&str> {
        self.href.as_deref().map(String::as_str)
    }
    /// Atom's single relation, with the standard `alternate` default if absent.
    #[must_use]
    pub fn relation(&self) -> &str {
        &self.relation
    }
    #[must_use]
    pub fn address(&self) -> Option<&OpdsAddress> {
        self.address.as_ref()
    }
    #[must_use]
    pub fn media_type(&self) -> Option<&str> {
        self.media_type.as_deref()
    }
    #[must_use]
    pub fn length_state(&self) -> Opds12LengthState {
        self.length
    }
    #[must_use]
    pub fn kind(&self) -> OpdsLinkKind {
        self.kind
    }
    #[must_use]
    pub fn private_record(&self) -> &Opds12XmlRecord {
        &self.record
    }
}
impl fmt::Debug for Opds12Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opds12Link")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}
pub struct Opds12Entry {
    pub(super) identity: OpdsIdentity,
    pub(super) publication: OpdsPublicationTime,
    pub(super) kind: Opds12EntryKind,
    pub(super) links: Vec<Opds12Link>,
    pub(super) record: Opds12XmlRecord,
}
impl Opds12Entry {
    #[must_use]
    pub fn identity(&self) -> &OpdsIdentity {
        &self.identity
    }
    #[must_use]
    pub fn publication(&self) -> &OpdsPublicationTime {
        &self.publication
    }
    #[must_use]
    pub fn kind(&self) -> Opds12EntryKind {
        self.kind
    }
    #[must_use]
    pub fn links(&self) -> &[Opds12Link] {
        &self.links
    }
    /// Original record retains titles, dates, identifiers, extensions and alternatives.
    #[must_use]
    pub fn private_record(&self) -> &Opds12XmlRecord {
        &self.record
    }
}
impl fmt::Debug for Opds12Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opds12Entry")
            .field("kind", &self.kind)
            .field("links", &self.links.len())
            .finish_non_exhaustive()
    }
}
pub struct Opds12Observation {
    pub(super) document: OpdsAddress,
    pub(super) kind: Opds12DocumentKind,
    pub(super) links: Vec<Opds12Link>,
    pub(super) entries: Vec<Opds12Entry>,
    pub(super) next: Option<usize>,
    pub(super) source: Arc<Zeroizing<Vec<u8>>>,
}
impl Opds12Observation {
    #[must_use]
    pub fn document(&self) -> &OpdsAddress {
        &self.document
    }
    #[must_use]
    pub fn kind(&self) -> Opds12DocumentKind {
        self.kind
    }
    #[must_use]
    pub fn links(&self) -> &[Opds12Link] {
        &self.links
    }
    #[must_use]
    pub fn entries(&self) -> &[Opds12Entry] {
        &self.entries
    }
    #[must_use]
    pub fn private_source(&self) -> &[u8] {
        &self.source
    }
    /// A next link is private navigation, not exhaustion or permission to follow it.
    #[must_use]
    pub fn continuation(&self) -> Option<&OpdsAddress> {
        self.next.and_then(|i| self.links[i].address())
    }
    #[must_use]
    pub fn continuation_state(&self) -> OpdsNavigationState {
        match self.next {
            None => OpdsNavigationState::Absent,
            Some(_) if self.continuation().is_some() => OpdsNavigationState::Resolved,
            Some(_) => OpdsNavigationState::RequiresResolution,
        }
    }
}
impl fmt::Debug for Opds12Observation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opds12Observation")
            .field("kind", &self.kind)
            .field("entries", &self.entries.len())
            .field("links", &self.links.len())
            .finish_non_exhaustive()
    }
}
