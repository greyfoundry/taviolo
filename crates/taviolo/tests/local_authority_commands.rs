use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;
use taviolo_runtime::persistence::StateAuthority;
use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};
use wait_timeout::ChildExt;

struct Running(Option<Child>);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn run(arguments: &[&OsStr], cwd: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_taviolo"));
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut running = Running(Some(command.spawn().unwrap()));
    running
        .0
        .as_mut()
        .unwrap()
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .expect("local authority command exceeded its process deadline");
    running.0.take().unwrap().wait_with_output().unwrap()
}

fn invoke(source: &Path, key: &OsStr) -> Output {
    run(
        &[
            OsStr::new("provision-local-scope"),
            OsStr::new("--config"),
            source.as_os_str(),
            OsStr::new("--request-key"),
            key,
        ],
        None,
    )
}

struct Fixture {
    directory: tempfile::TempDir,
    root: std::path::PathBuf,
    source: std::path::PathBuf,
    bytes: Vec<u8>,
}

impl Fixture {
    fn new(create_root: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("sensitive-state");
        let source = directory.path().join("operator.json");
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "state_root": root, "max_parallelism": 4
        }))
        .unwrap();
        if create_root {
            std::fs::create_dir(&root).unwrap();
        }
        std::fs::write(&source, &bytes).unwrap();
        Self {
            directory,
            root,
            source,
            bytes,
        }
    }
}

fn failure(output: Output, code: i32, message: &str) {
    assert_eq!(output.status.code(), Some(code));
    assert!(output.stdout.is_empty());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), message);
}

#[test]
fn help_includes_the_real_local_provisioning_command() {
    let output = run(&[OsStr::new("--help")], None);
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("provision-local-scope --config <path> --request-key <key>")
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn malformed_provisioning_grammar_precedes_configuration_and_state_access() {
    let fixture = Fixture::new(false);
    std::fs::write(&fixture.source, b"invalid sensitive configuration").unwrap();
    for values in [
        vec!["provision-local-scope"],
        vec!["provision-local-scope", "--config", "sensitive-source"],
        vec![
            "provision-local-scope",
            "--config",
            "sensitive-source",
            "--request-key",
        ],
        vec![
            "provision-local-scope",
            "--config",
            "sensitive-source",
            "--wrong",
            "sensitive-key",
        ],
        vec![
            "provision-local-scope",
            "--request-key",
            "sensitive-key",
            "--config",
            "sensitive-source",
        ],
        vec![
            "provision-local-scope",
            "--config",
            "sensitive-source",
            "--request-key",
            "sensitive-key",
            "extra",
        ],
        vec![
            "sensitive-command",
            "--config",
            "sensitive-source",
            "--request-key",
            "sensitive-key",
        ],
    ] {
        let arguments: Vec<_> = values.iter().map(OsStr::new).collect();
        let output = run(&arguments, None);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(message.starts_with("usage:"));
        assert!(!message.contains("sensitive"));
        assert!(!fixture.root.exists());
    }
}

#[test]
fn actual_retries_reuse_identity_and_other_keys_allocate_another_scope() {
    let fixture = Fixture::new(true);
    for key in ["first", "first", "second"] {
        let output = invoke(&fixture.source, OsStr::new(key));
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let id = if key == "first" { 1 } else { 2 };
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("local scope provisioned: principal {id}, library {id}\n")
        );
        assert!(output.stderr.is_empty());
    }
    let repeated =
        provision_local_scope(&fixture.root, &ProvisioningKey::parse("first").unwrap()).unwrap();
    assert_eq!(repeated.principal.0, 1);
    assert_eq!(repeated.library.0, 1);
    let _guard = StateAuthority::try_acquire(&fixture.root).unwrap();
    assert_eq!(std::fs::read(&fixture.source).unwrap(), fixture.bytes);
}

#[test]
fn provisioning_does_not_create_a_missing_state_root_or_fallback() {
    let fixture = Fixture::new(false);
    failure(
        invoke(&fixture.source, OsStr::new("request")),
        1,
        "local authority ownership failed\n",
    );
    assert!(!fixture.root.exists());
}

#[test]
fn existing_owner_prevents_database_creation_and_path_disclosure() {
    let fixture = Fixture::new(true);
    let _guard = StateAuthority::try_acquire(&fixture.root).unwrap();
    failure(
        invoke(&fixture.source, OsStr::new("sensitive-key")),
        1,
        "local authority ownership failed\n",
    );
    assert!(!fixture.root.join("state.sqlite3").exists());
}

#[test]
fn invalid_configuration_is_refused_before_authority_acquisition() {
    let fixture = Fixture::new(true);
    let _guard = StateAuthority::try_acquire(&fixture.root).unwrap();
    std::fs::write(&fixture.source, b"invalid sensitive configuration").unwrap();
    failure(
        invoke(&fixture.source, OsStr::new("request")),
        1,
        "invalid bootstrap configuration document\n",
    );
    assert!(!fixture.root.join("state.sqlite3").exists());
}

#[test]
fn invalid_keys_are_safe_and_refused_even_before_configuration_loading() {
    let fixture = Fixture::new(false);
    std::fs::write(&fixture.source, b"invalid sensitive configuration").unwrap();
    for key in [
        "",
        "sensitive key",
        "sensitive/key",
        "unicode-\u{03bb}",
        &"x".repeat(65),
    ] {
        failure(
            invoke(&fixture.source, OsStr::new(key)),
            1,
            "invalid local authority request key\n",
        );
    }
    assert!(!fixture.root.exists());
}

#[test]
fn native_and_relative_configuration_sources_are_not_converted_lossily() {
    let fixture = Fixture::new(true);
    let source = fixture.source.with_file_name("operator-\u{03bb}.json");
    std::fs::rename(&fixture.source, &source).unwrap();
    let arguments = [
        OsStr::new("provision-local-scope"),
        OsStr::new("--config"),
        source.file_name().unwrap(),
        OsStr::new("--request-key"),
        OsStr::new("request"),
    ];
    let output = run(&arguments, Some(fixture.directory.path()));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "local scope provisioned: principal 1, library 1\n"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn failed_store_open_has_fixed_error_and_process_exit_releases_authority() {
    let fixture = Fixture::new(true);
    std::fs::write(fixture.root.join("state.sqlite3"), b"not a database").unwrap();
    failure(
        invoke(&fixture.source, OsStr::new("request")),
        1,
        "local authority shutdown unconfirmed; process restart required\n",
    );
    let _next = StateAuthority::try_acquire(&fixture.root).unwrap();
    assert_eq!(
        std::fs::read(fixture.root.join("state.sqlite3")).unwrap(),
        b"not a database"
    );
}

#[cfg(unix)]
#[test]
fn non_utf8_request_key_is_refused_without_lossy_conversion() {
    use std::os::unix::ffi::OsStringExt;
    let fixture = Fixture::new(false);
    let key = OsString::from_vec(b"sensitive-\xff".to_vec());
    failure(
        invoke(&fixture.source, &key),
        1,
        "invalid local authority request key\n",
    );
    assert!(!fixture.root.exists());
}

#[cfg(windows)]
#[test]
fn unpaired_utf16_request_key_is_refused_without_lossy_conversion() {
    use std::os::windows::ffi::OsStringExt;
    let fixture = Fixture::new(false);
    let key = OsString::from_wide(&[0xD800]);
    failure(
        invoke(&fixture.source, &key),
        1,
        "invalid local authority request key\n",
    );
    assert!(!fixture.root.exists());
}
