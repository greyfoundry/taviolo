//! Bounded supplied OPDS2 observations; no IO, persistence or acquisition authority.
mod json;
mod mapping;
mod model;
pub use mapping::parse_catalog;
pub use model::*;
use std::fmt;

/// Independent parser ceilings; these are not discovery budgets or platform quotas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpdsLimits {
    bytes: usize,
    publications: usize,
    depth: usize,
    text: usize,
    links: usize,
    nodes: usize,
}
impl OpdsLimits {
    /// # Errors
    /// Positive ceilings: bytes<=4MiB, publications<=256, JSON value depth<=64,
    /// each decoded string<=64KiB, links per collection<=64, total values/keys<=65536.
    pub fn new(
        bytes: u32,
        publications: u16,
        depth: u8,
        text: u32,
        links: u16,
        nodes: u32,
    ) -> Result<Self, OpdsError> {
        if bytes == 0
            || bytes > 4 * 1024 * 1024
            || publications == 0
            || publications > 256
            || depth == 0
            || depth > 64
            || text == 0
            || text > 65536
            || links == 0
            || links > 64
            || nodes == 0
            || nodes > 65536
        {
            return Err(OpdsError::InvalidLimits);
        }
        Ok(Self {
            bytes: bytes as usize,
            publications: publications as usize,
            depth: depth as usize,
            text: text as usize,
            links: links as usize,
            nodes: nodes as usize,
        })
    }
}
/// Fixed public diagnostics discard parser/source details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpdsError {
    InvalidLimits,
    LimitExceeded,
    UnsupportedEncoding,
    InvalidDocument,
    InvalidAddress,
    DuplicateField,
    DuplicateIdentity,
    AmbiguousNavigation,
}
impl fmt::Display for OpdsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLimits => "invalid OPDS limits",
            Self::LimitExceeded => "OPDS limit exceeded",
            Self::UnsupportedEncoding => "unsupported OPDS encoding",
            Self::InvalidDocument => "invalid OPDS document",
            Self::InvalidAddress => "unsupported OPDS address",
            Self::DuplicateField => "duplicate OPDS field",
            Self::DuplicateIdentity => "duplicate OPDS identity",
            Self::AmbiguousNavigation => "ambiguous OPDS navigation",
        })
    }
}
impl std::error::Error for OpdsError {}
