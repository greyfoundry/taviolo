use super::{BootstrapConfig, ConfigError, MAX_BOOTSTRAP_BYTES};
use std::fmt;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::Path;

/// A value-free loading failure; raw input, paths and I/O sources are not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigLoadError {
    /// Opening, inspecting or completely reading the input failed.
    ReadFailed,
    /// The opened configuration source is not a regular file.
    NotRegularFile,
    /// The bounded bytes failed the existing strict bootstrap validation.
    Configuration(ConfigError),
}

impl fmt::Display for ConfigLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadFailed => f.write_str("bootstrap configuration read failed"),
            Self::NotRegularFile => {
                f.write_str("bootstrap configuration source is not a regular file")
            }
            Self::Configuration(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ConfigLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Configuration(error) => Some(error),
            _ => None,
        }
    }
}

impl BootstrapConfig {
    /// Reads at most [`MAX_BOOTSTRAP_BYTES`] plus one byte, then validates JSON.
    ///
    /// A read failure rejects even an already-complete JSON prefix. The extra
    /// byte detects oversized input without consuming an unbounded source.
    /// This does not impose a deadline on the supplied reader's I/O.
    ///
    /// # Errors
    ///
    /// Returns classified, value-free errors, preserving only safe
    /// [`ConfigError`] validation details, not raw reader errors or bytes.
    pub fn from_reader(reader: impl Read) -> Result<Self, ConfigLoadError> {
        let mut bytes = Vec::new();
        reader
            .take(MAX_BOOTSTRAP_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ConfigLoadError::ReadFailed)?;
        Self::from_json(&bytes).map_err(ConfigLoadError::Configuration)
    }

    /// Loads an explicit operator-selected regular file without changing it.
    ///
    /// Source aliases/symlinks follow the selected target. The opened handle is
    /// checked before bounded reading; there is no metadata-check-then-reopen.
    /// Unix opens nonblocking so FIFO sources can be rejected without a writer.
    /// Relative source paths use the caller's current directory; the validated
    /// state root is still absolute and is not resolved against the source.
    ///
    /// The operator must control the source and keep it stable during reading.
    /// This does not certify permissions/locality, provide an atomic snapshot
    /// or bound underlying filesystem latency. No state ownership, database
    /// preparation, automatic discovery or environment merging occurs.
    ///
    /// # Errors
    ///
    /// Opening/metadata/read failures omit their raw I/O sources and paths.
    /// An opened nonregular source or invalid document fails without fallback.
    pub fn from_file(path: &Path) -> Result<Self, ConfigLoadError> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK);
        }
        let file = options
            .open(path)
            .map_err(|_| ConfigLoadError::ReadFailed)?;
        if !file
            .metadata()
            .map_err(|_| ConfigLoadError::ReadFailed)?
            .is_file()
        {
            return Err(ConfigLoadError::NotRegularFile);
        }
        Self::from_reader(file)
    }
}
