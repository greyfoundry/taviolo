use super::*;
use crate::persistence::{acquisitions::SourceUri, catalogue::SourceItemIdentifier};
use serde_json::Value;
use zeroize::Zeroizing;

/// Only a supplied explicit identifier can become a native identity; there is no fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpdsIdentity {
    Explicit(SourceItemIdentifier),
    Missing,
    Unsupported,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpdsPublicationState {
    Missing,
    Unrecognized,
    DateOnly(time::Date),
    Known(i64),
}
pub struct OpdsPublicationTime {
    pub(super) raw: Option<String>,
    pub(super) state: OpdsPublicationState,
}
impl OpdsPublicationTime {
    #[must_use]
    pub fn raw(&self) -> Option<&str> {
        self.raw.as_deref()
    }
    #[must_use]
    pub fn state(&self) -> OpdsPublicationState {
        self.state
    }
}
/// Observed source relation, never a grant, supported-engine promise or completed capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpdsLinkKind {
    DirectDownload,
    Preview,
    InteractionRequired,
    Indirect,
    Protected,
    Template,
    UnsupportedAddress,
    Other,
}
/// Private resolved HTTP(S) observation; conversion starts no request.
pub struct OpdsAddress(pub(super) SourceUri);
impl OpdsAddress {
    #[must_use]
    pub fn expose_address(&self) -> &str {
        self.0.expose_secret()
    }
}
pub struct OpdsLink {
    pub(super) href: Zeroizing<String>,
    pub(super) address: Option<OpdsAddress>,
    pub(super) relations: Vec<String>,
    pub(super) media_type: Option<String>,
    pub(super) original_size: Option<u64>,
    pub(super) kind: OpdsLinkKind,
    pub(super) record: Value,
}
impl OpdsLink {
    #[must_use]
    pub fn private_href(&self) -> &str {
        &self.href
    }
    #[must_use]
    pub fn address(&self) -> Option<&OpdsAddress> {
        self.address.as_ref()
    }
    #[must_use]
    pub fn relations(&self) -> &[String] {
        &self.relations
    }
    #[must_use]
    pub fn media_type(&self) -> Option<&str> {
        self.media_type.as_deref()
    }
    /// Unverified original resource size, not HTTP transfer length, reservation or asset size.
    #[must_use]
    pub fn original_size(&self) -> Option<u64> {
        self.original_size
    }
    #[must_use]
    pub fn kind(&self) -> OpdsLinkKind {
        self.kind
    }
    /// Bounded decoded source record, including alternatives/extensions. Do not log or publish.
    #[must_use]
    pub fn private_record(&self) -> &Value {
        &self.record
    }
}
pub struct OpdsPublication {
    pub(super) identity: OpdsIdentity,
    pub(super) publication: OpdsPublicationTime,
    pub(super) links: Vec<OpdsLink>,
    pub(super) record: Value,
}
impl OpdsPublication {
    #[must_use]
    pub fn identity(&self) -> &OpdsIdentity {
        &self.identity
    }
    #[must_use]
    pub fn publication(&self) -> &OpdsPublicationTime {
        &self.publication
    }
    #[must_use]
    pub fn links(&self) -> &[OpdsLink] {
        &self.links
    }
    /// Complete bounded decoded observation; no byte-for-byte or effect-authority claim.
    #[must_use]
    pub fn private_record(&self) -> &Value {
        &self.record
    }
}
pub struct OpdsGroup {
    pub(super) publications: Vec<OpdsPublication>,
    pub(super) navigation: Vec<OpdsLink>,
    pub(super) record: Value,
}
impl OpdsGroup {
    #[must_use]
    pub fn publications(&self) -> &[OpdsPublication] {
        &self.publications
    }
    #[must_use]
    pub fn navigation(&self) -> &[OpdsLink] {
        &self.navigation
    }
    #[must_use]
    pub fn private_record(&self) -> &Value {
        &self.record
    }
}
/// Only a resolved continuation has an HTTP(S) address. Absence is not exhaustion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpdsNavigationState {
    Absent,
    Resolved,
    RequiresResolution,
}
pub struct OpdsCatalog {
    pub(super) document: OpdsAddress,
    pub(super) links: Vec<OpdsLink>,
    pub(super) publications: Vec<OpdsPublication>,
    pub(super) navigation: Vec<OpdsLink>,
    pub(super) groups: Vec<OpdsGroup>,
    pub(super) next_index: Option<usize>,
    pub(super) record: Value,
}
impl OpdsCatalog {
    #[must_use]
    pub fn document(&self) -> &OpdsAddress {
        &self.document
    }
    #[must_use]
    pub fn links(&self) -> &[OpdsLink] {
        &self.links
    }
    #[must_use]
    pub fn publications(&self) -> &[OpdsPublication] {
        &self.publications
    }
    #[must_use]
    pub fn navigation(&self) -> &[OpdsLink] {
        &self.navigation
    }
    #[must_use]
    pub fn groups(&self) -> &[OpdsGroup] {
        &self.groups
    }
    /// Opaque source navigation; absence proves neither exhaustion nor withdrawal.
    #[must_use]
    pub fn continuation(&self) -> Option<&OpdsAddress> {
        self.next_index
            .and_then(|index| self.links[index].address())
    }
    /// An unresolved next link is retained in `links`; no template expansion is attempted.
    #[must_use]
    pub fn continuation_state(&self) -> OpdsNavigationState {
        match self.next_index {
            None => OpdsNavigationState::Absent,
            Some(_) if self.continuation().is_some() => OpdsNavigationState::Resolved,
            Some(_) => OpdsNavigationState::RequiresResolution,
        }
    }
    #[must_use]
    pub fn private_record(&self) -> &Value {
        &self.record
    }
}
macro_rules! redacted {($($name:ty),+ $(,)?)=>{$(impl fmt::Debug for $name {fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(concat!(stringify!($name),"([REDACTED])"))}})+};}
redacted!(
    OpdsPublicationTime,
    OpdsAddress,
    OpdsLink,
    OpdsPublication,
    OpdsGroup,
    OpdsCatalog
);
