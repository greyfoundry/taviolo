use serde_json::{Value, json};
use std::error::Error;
use std::path::PathBuf;
use taviolo_runtime::configuration::{BootstrapConfig, ConfigError, MAX_BOOTSTRAP_BYTES};
use taviolo_runtime::persistence::StateAuthority;

fn root() -> PathBuf {
    std::env::current_dir()
        .unwrap()
        .join("sensitive-config-fixture")
}

fn document() -> Value {
    json!({
        "schema_version": 1,
        "state_root": root(),
        "max_parallelism": 4,
    })
}

fn parse(value: &Value) -> Result<BootstrapConfig, ConfigError> {
    BootstrapConfig::from_json(&serde_json::to_vec(value).unwrap())
}

#[test]
fn valid_settings_preserve_exact_values() {
    let config = parse(&document()).unwrap();
    assert_eq!(config.schema_version(), 1);
    assert_eq!(config.state_root(), root());
    assert_eq!(config.max_parallelism().get(), 4);

    let mut value = document();
    let unmodified = root().join("nested").join("..").join("state with spaces ");
    value["state_root"] = json!(unmodified);
    assert_eq!(parse(&value).unwrap().state_root(), unmodified);
}

#[test]
fn parallelism_is_nonzero_and_not_silently_clamped() {
    for ceiling in [1, 2, 1024, u16::MAX] {
        let mut value = document();
        value["max_parallelism"] = json!(ceiling);
        assert_eq!(parse(&value).unwrap().max_parallelism().get(), ceiling);
    }
    let mut value = document();
    value["max_parallelism"] = json!(0);
    assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidParallelism);
}

#[test]
fn other_well_typed_versions_are_refused() {
    for version in [0, 2, u32::MAX] {
        let mut value = document();
        value["schema_version"] = json!(version);
        assert_eq!(parse(&value).unwrap_err(), ConfigError::UnsupportedVersion);
    }
}

#[test]
fn every_field_is_required_without_null_or_type_coercion() {
    for field in ["schema_version", "state_root", "max_parallelism"] {
        let mut value = document();
        value.as_object_mut().unwrap().remove(field);
        assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidDocument);
        for replacement in [Value::Null, json!(true), json!([]), json!({})] {
            let mut value = document();
            value[field] = replacement;
            assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidDocument);
        }
    }
    for field in ["schema_version", "max_parallelism"] {
        for replacement in [json!(-1), json!(1.5), json!("1"), json!(1_u64 << 32)] {
            let mut value = document();
            value[field] = replacement;
            assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidDocument);
        }
    }
    let mut value = document();
    value["max_parallelism"] = json!(65536);
    assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidDocument);
    value = document();
    value["state_root"] = json!(123);
    assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidDocument);

    let raw = serde_json::to_string(&document()).unwrap();
    for field in ["schema_version", "max_parallelism"] {
        let integer = if field == "schema_version" { 1 } else { 4 };
        let fractional = raw.replace(
            &format!("\"{field}\":{integer}"),
            &format!("\"{field}\":{integer}.0"),
        );
        assert_ne!(raw, fractional);
        assert_eq!(
            BootstrapConfig::from_json(fractional.as_bytes()).unwrap_err(),
            ConfigError::InvalidDocument
        );
    }
}

#[test]
fn unknown_fields_including_inline_secrets_are_refused() {
    for field in ["password", "listen", "preset", "sensitive-field-fixture"] {
        let mut value = document();
        value[field] = json!("sensitive-value-fixture");
        let error = parse(&value).unwrap_err();
        assert_eq!(error, ConfigError::InvalidDocument);
        assert!(!format!("{error:?} {error}").contains("sensitive"));
        assert!(error.source().is_none());
    }
}

#[test]
fn duplicate_keys_including_escape_equivalents_are_refused() {
    let value = document();
    let raw = serde_json::to_string(&value).unwrap();
    for key in [
        r#""schema_version""#,
        r#""state_root""#,
        r#""max_parallelism""#,
        r#""schema_\u0076ersion""#,
    ] {
        let field = serde_json::from_str::<String>(key).unwrap();
        let duplicate = format!("{{{key}:{},{}", value[&field], &raw[1..]);
        assert_eq!(
            BootstrapConfig::from_json(duplicate.as_bytes()).unwrap_err(),
            ConfigError::InvalidDocument
        );
    }
}

#[test]
fn only_one_json_object_is_accepted() {
    let raw = serde_json::to_string(&document()).unwrap();
    let sequence = serde_json::to_string(&json!([1, root(), 4])).unwrap();
    for invalid in [
        String::new(),
        "null".into(),
        "true".into(),
        "1".into(),
        sequence,
        format!("{raw} {raw}"),
        format!("{raw} trailing-sensitive-fixture"),
        format!("{},}}", &raw[..raw.len() - 1]),
        format!("/* comment */{raw}"),
    ] {
        assert_eq!(
            BootstrapConfig::from_json(invalid.as_bytes()).unwrap_err(),
            ConfigError::InvalidDocument
        );
    }
    let padded = format!(" \r\n\t{raw}\r\n ");
    assert!(BootstrapConfig::from_json(padded.as_bytes()).is_ok());
}

#[test]
fn invalid_utf8_and_deep_or_malformed_documents_fail_without_panicking() {
    let mut invalid_utf8 = b"{\"state_root\":\"".to_vec();
    invalid_utf8.extend([0xff, b'"', b'}']);
    let deep = format!("{}0{}", "[".repeat(256), "]".repeat(256));
    for invalid in [
        invalid_utf8,
        deep.into_bytes(),
        br#"{"state_root":"sensitive-fixture\q"}"#.to_vec(),
        br#"{"schema_version":1,"state_root":"unterminated"#.to_vec(),
    ] {
        assert_eq!(
            BootstrapConfig::from_json(&invalid).unwrap_err(),
            ConfigError::InvalidDocument
        );
    }
}

#[test]
fn relative_empty_and_control_bearing_roots_are_refused() {
    for path in ["", ".", "../state", "state", "~/state", "$STATE_ROOT"] {
        let mut value = document();
        value["state_root"] = json!(path);
        assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidStateRoot);
    }
    for control in ['\0', '\n', '\r', '\t', '\u{7f}', '\u{85}'] {
        let mut value = document();
        value["state_root"] = json!(root().join(format!("sensitive{control}fixture")));
        assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidStateRoot);
    }
    #[cfg(windows)]
    for path in [r"C:state", r"\state"] {
        let mut value = document();
        value["state_root"] = json!(path);
        assert_eq!(parse(&value).unwrap_err(), ConfigError::InvalidStateRoot);
    }
}

#[test]
fn byte_limit_is_checked_before_parsing() {
    assert_eq!(MAX_BOOTSTRAP_BYTES, 65536);
    let mut bytes = serde_json::to_vec(&document()).unwrap();
    bytes.resize(MAX_BOOTSTRAP_BYTES, b' ');
    assert!(BootstrapConfig::from_json(&bytes).is_ok());
    bytes.push(b' ');
    assert_eq!(
        BootstrapConfig::from_json(&bytes).unwrap_err(),
        ConfigError::TooLarge
    );
    assert_eq!(
        BootstrapConfig::from_json(&vec![0xff; MAX_BOOTSTRAP_BYTES + 1]).unwrap_err(),
        ConfigError::TooLarge
    );
}

#[test]
fn diagnostics_never_retain_input_values_or_raw_error_sources() {
    let config = parse(&document()).unwrap();
    let debug = format!("{config:#?}");
    assert!(debug.contains("[redacted]"));
    assert!(!debug.contains("sensitive-config-fixture"));
    assert!(!debug.contains(&root().to_string_lossy().to_string()));
    for (error, message) in [
        (
            ConfigError::TooLarge,
            "bootstrap configuration exceeds byte limit",
        ),
        (
            ConfigError::InvalidDocument,
            "invalid bootstrap configuration document",
        ),
        (
            ConfigError::UnsupportedVersion,
            "unsupported bootstrap configuration version",
        ),
        (
            ConfigError::InvalidStateRoot,
            "invalid bootstrap state root",
        ),
        (
            ConfigError::InvalidParallelism,
            "invalid bootstrap parallelism ceiling",
        ),
    ] {
        assert_eq!(error.to_string(), message);
        assert!(error.source().is_none());
    }
}

#[test]
fn parsing_does_not_open_create_or_acquire_state() {
    let parent = tempfile::tempdir().unwrap();
    let missing = parent.path().join("not-created");
    let mut value = document();
    value["state_root"] = json!(missing);
    assert_eq!(parse(&value).unwrap().state_root(), missing);
    assert!(!missing.exists());
    let authority = StateAuthority::try_acquire(parent.path()).unwrap();
    value["state_root"] = json!(parent.path());
    assert_eq!(parse(&value).unwrap().state_root(), parent.path());
    let entries: Vec<_> = std::fs::read_dir(parent.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["instance.lock"]);
    drop(authority);
}
