//! Strict parsing and bounded loading of operator-owned bootstrap settings.
//!
//! These settings are not database/API-owned principals, grants or profiles.
//! Parsing does not load files, certify directory trust or enforce execution.

mod load;

pub use load::ConfigLoadError;

use std::fmt;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

/// Maximum accepted bootstrap JSON size in bytes, including whitespace.
///
/// The reader/file loaders enforce this while reading, with one extra byte
/// to distinguish oversized input. Direct parsers reject oversized slices.
pub const MAX_BOOTSTRAP_BYTES: usize = 65_536;

/// Validated operator settings, with a redacted state root in Debug output.
///
/// Accessors intentionally expose settings to the caller. They are not a safe
/// diagnostic export; state paths may contain sensitive information.
pub struct BootstrapConfig {
    state_root: PathBuf,
    max_parallelism: NonZeroU16,
}

/// A classified validation failure, containing no input or raw parser error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// The document exceeds [`MAX_BOOTSTRAP_BYTES`].
    TooLarge,
    /// JSON syntax, object shape, required fields or field types are invalid.
    InvalidDocument,
    /// The well-typed schema version is not supported.
    UnsupportedVersion,
    /// The state root is not absolute or contains control characters.
    InvalidStateRoot,
    /// The operator parallelism ceiling is zero.
    InvalidParallelism,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "bootstrap configuration exceeds byte limit",
            Self::InvalidDocument => "invalid bootstrap configuration document",
            Self::UnsupportedVersion => "unsupported bootstrap configuration version",
            Self::InvalidStateRoot => "invalid bootstrap state root",
            Self::InvalidParallelism => "invalid bootstrap parallelism ceiling",
        })
    }
}

impl std::error::Error for ConfigError {}

impl fmt::Debug for BootstrapConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BootstrapConfig")
            .field("schema_version", &self.schema_version())
            .field("state_root", &"[redacted]")
            .field("max_parallelism", &self.max_parallelism)
            .finish()
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    state_root: String,
    max_parallelism: u16,
}

impl BootstrapConfig {
    /// Parses one JSON object with all three fields required and no defaults.
    ///
    /// Version 1 accepts `schema_version: 1`, a native-platform absolute
    /// `state_root` string without control characters, and `max_parallelism`
    /// in `1..=65535`. Unknown and duplicate fields fail. Version, root and
    /// ceiling validation follow complete syntax/shape validation, in that order.
    ///
    /// No environment expansion, trimming, canonicalization, directory creation,
    /// state acquisition or database/network access occurs. The operator/caller
    /// must still select a trusted, stable local directory for persistence.
    ///
    /// # Errors
    ///
    /// Returns a value-free [`ConfigError`]. Neither Display/Debug nor its source
    /// chain retains raw input, field names, values or underlying parser errors.
    pub fn from_json(bytes: &[u8]) -> Result<Self, ConfigError> {
        if bytes.len() > MAX_BOOTSTRAP_BYTES {
            return Err(ConfigError::TooLarge);
        }
        // Serde structs can also deserialize sequences; bootstrap requires a map.
        if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
            return Err(ConfigError::InvalidDocument);
        }
        let document: Document =
            serde_json::from_slice(bytes).map_err(|_| ConfigError::InvalidDocument)?;
        if document.schema_version != 1 {
            return Err(ConfigError::UnsupportedVersion);
        }
        let state_root = PathBuf::from(&document.state_root);
        if !state_root.is_absolute() || document.state_root.chars().any(char::is_control) {
            return Err(ConfigError::InvalidStateRoot);
        }
        let max_parallelism =
            NonZeroU16::new(document.max_parallelism).ok_or(ConfigError::InvalidParallelism)?;
        Ok(Self {
            state_root,
            max_parallelism,
        })
    }

    /// Supported bootstrap schema version, independent of database/API versions.
    pub fn schema_version(&self) -> u32 {
        1
    }

    /// Exact selected state path; no filesystem trust or existence is implied.
    pub fn state_root(&self) -> &Path {
        &self.state_root
    }

    /// Operator ceiling value, not an active scheduler or a grant of authority.
    pub fn max_parallelism(&self) -> NonZeroU16 {
        self.max_parallelism
    }
}
