use std::error::Error;
use std::io::{self, Cursor, Read};
use std::path::Path;
use taviolo_runtime::configuration::{
    BootstrapConfig, ConfigError, ConfigLoadError, MAX_BOOTSTRAP_BYTES,
};

fn document(root: &Path) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "state_root": root,
        "max_parallelism": 4,
    }))
    .unwrap()
}

fn input() -> Vec<u8> {
    document(
        &std::env::current_dir()
            .unwrap()
            .join("sensitive-load-fixture"),
    )
}

struct ShortReads<R>(R);

impl<R: Read> Read for ShortReads<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let count = bytes.len().min(1);
        self.0.read(&mut bytes[..count])
    }
}

struct ReadFailure;

impl Read for ReadFailure {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "sensitive-reader-detail",
        ))
    }
}

#[test]
fn reader_preserves_validated_settings() {
    let config = BootstrapConfig::from_reader(Cursor::new(input())).unwrap();
    assert_eq!(config.schema_version(), 1);
    assert_eq!(config.max_parallelism().get(), 4);
    assert!(config.state_root().is_absolute());
    assert!(!format!("{config:?}").contains("sensitive-load-fixture"));
}

#[test]
fn short_reads_are_not_mistaken_for_eof() {
    let config = BootstrapConfig::from_reader(ShortReads(Cursor::new(input()))).unwrap();
    assert_eq!(config.max_parallelism().get(), 4);
}

#[test]
fn interrupted_read_is_retried() {
    struct InterruptedOnce {
        interrupted: bool,
        input: Cursor<Vec<u8>>,
    }
    impl Read for InterruptedOnce {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.input.read(bytes)
        }
    }
    let config = BootstrapConfig::from_reader(InterruptedOnce {
        interrupted: false,
        input: Cursor::new(input()),
    })
    .unwrap();
    assert_eq!(config.max_parallelism().get(), 4);
}

#[test]
fn read_failure_never_accepts_a_valid_prefix_or_retains_io_details() {
    for reader in [
        Cursor::new(Vec::new()).chain(ReadFailure),
        Cursor::new(input()).chain(ReadFailure),
    ] {
        let error = BootstrapConfig::from_reader(reader).unwrap_err();
        assert_eq!(error, ConfigLoadError::ReadFailed);
        assert_eq!(error.to_string(), "bootstrap configuration read failed");
        assert!(!format!("{error:?} {error}").contains("sensitive"));
        assert!(error.source().is_none());
    }
}

#[test]
fn reader_accepts_exact_byte_limit_and_refuses_one_more() {
    let mut bytes = input();
    bytes.resize(MAX_BOOTSTRAP_BYTES, b' ');
    assert!(BootstrapConfig::from_reader(Cursor::new(&bytes)).is_ok());
    bytes.push(b' ');
    assert_eq!(
        BootstrapConfig::from_reader(Cursor::new(bytes)).unwrap_err(),
        ConfigLoadError::Configuration(ConfigError::TooLarge)
    );
}

#[test]
fn loading_consumes_at_most_limit_plus_one_even_without_eof() {
    struct Endless {
        consumed: usize,
    }
    impl Read for Endless {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            bytes.fill(b' ');
            self.consumed += bytes.len();
            Ok(bytes.len())
        }
    }
    let mut reader = Endless { consumed: 0 };
    assert_eq!(
        BootstrapConfig::from_reader(&mut reader).unwrap_err(),
        ConfigLoadError::Configuration(ConfigError::TooLarge)
    );
    assert_eq!(reader.consumed, MAX_BOOTSTRAP_BYTES + 1);
    let mut cursor = Cursor::new(vec![b' '; MAX_BOOTSTRAP_BYTES + 100]);
    assert_eq!(
        BootstrapConfig::from_reader(&mut cursor).unwrap_err(),
        ConfigLoadError::Configuration(ConfigError::TooLarge)
    );
    assert_eq!(cursor.position(), (MAX_BOOTSTRAP_BYTES + 1) as u64);
}

#[test]
fn loader_delegates_strict_validation_without_defaults() {
    for bytes in [Vec::new(), b"{}".to_vec(), b"null".to_vec()] {
        assert_eq!(
            BootstrapConfig::from_reader(Cursor::new(bytes)).unwrap_err(),
            ConfigLoadError::Configuration(ConfigError::InvalidDocument)
        );
    }
    let mut value: serde_json::Value = serde_json::from_slice(&input()).unwrap();
    value["schema_version"] = serde_json::json!(2);
    let error =
        BootstrapConfig::from_reader(Cursor::new(serde_json::to_vec(&value).unwrap())).unwrap_err();
    assert_eq!(
        error,
        ConfigLoadError::Configuration(ConfigError::UnsupportedVersion)
    );
    assert_eq!(
        error.to_string(),
        "unsupported bootstrap configuration version"
    );
    assert_eq!(
        error.source().unwrap().to_string(),
        "unsupported bootstrap configuration version"
    );
    assert!(error.source().unwrap().source().is_none());
}

#[test]
fn regular_file_is_unchanged_and_state_is_not_created() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("operator.json");
    let root = temporary.path().join("missing-state");
    let bytes = document(&root);
    std::fs::write(&source, &bytes).unwrap();
    let config = BootstrapConfig::from_file(&source).unwrap();
    assert_eq!(config.state_root(), root);
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    assert!(!root.exists());
}

#[test]
fn file_loading_enforces_actual_byte_bound() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("bounded.json");
    let mut bytes = input();
    bytes.resize(MAX_BOOTSTRAP_BYTES, b' ');
    std::fs::write(&source, &bytes).unwrap();
    assert!(BootstrapConfig::from_file(&source).is_ok());
    bytes.push(b' ');
    std::fs::write(&source, bytes).unwrap();
    assert_eq!(
        BootstrapConfig::from_file(&source).unwrap_err(),
        ConfigLoadError::Configuration(ConfigError::TooLarge)
    );
}

#[test]
fn missing_and_directory_sources_fail_without_path_disclosure() {
    let temporary = tempfile::tempdir().unwrap();
    let missing = temporary.path().join("sensitive-source-fixture");
    let error = BootstrapConfig::from_file(&missing).unwrap_err();
    assert_eq!(error, ConfigLoadError::ReadFailed);
    assert!(!missing.exists());
    let error = BootstrapConfig::from_file(temporary.path()).unwrap_err();
    assert!(matches!(
        error,
        ConfigLoadError::ReadFailed | ConfigLoadError::NotRegularFile
    ));
    assert!(!format!("{error:?} {error}").contains("sensitive"));
    assert!(error.source().is_none());
    assert_eq!(
        ConfigLoadError::NotRegularFile.to_string(),
        "bootstrap configuration source is not a regular file"
    );
}

#[cfg(unix)]
#[test]
fn operator_selected_source_symlink_is_followed() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("operator.json");
    let alias = temporary.path().join("selected-alias.json");
    std::fs::write(&source, input()).unwrap();
    std::os::unix::fs::symlink(&source, &alias).unwrap();
    assert_eq!(
        BootstrapConfig::from_file(&alias)
            .unwrap()
            .max_parallelism()
            .get(),
        4
    );
}
