use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;
use taviolo_runtime::persistence::StateAuthority;
use wait_timeout::ChildExt;

const DEADLINE: Duration = Duration::from_secs(20);

struct Running(Option<Child>);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn run(arguments: &[&OsStr]) -> Output {
    let mut running = Running(Some(
        Command::new(env!("CARGO_BIN_EXE_taviolo"))
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    ));
    running
        .0
        .as_mut()
        .unwrap()
        .wait_timeout(DEADLINE)
        .unwrap()
        .expect("offline command exceeded its process deadline");
    running.0.take().unwrap().wait_with_output().unwrap()
}

fn invoke(command: &str, source: &Path) -> Output {
    run(&[
        OsStr::new(command),
        OsStr::new("--config"),
        source.as_os_str(),
    ])
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

struct Fixture {
    _directory: tempfile::TempDir,
    root: PathBuf,
    source: PathBuf,
    bytes: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("sensitive-cli-state");
        let source = directory.path().join("operator.json");
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "state_root": root,
            "max_parallelism": 4,
        }))
        .unwrap();
        std::fs::write(&source, &bytes).unwrap();
        Self {
            _directory: directory,
            root,
            source,
            bytes,
        }
    }
}

#[test]
fn help_describes_real_operator_commands_and_explicit_browser_host() {
    let output = run(&[OsStr::new("--help")]);
    assert!(output.status.success());
    assert!(text(&output.stdout).contains("check-config --config <path>"));
    assert!(text(&output.stdout).contains("prepare-state --config <path>"));
    let advertised_servers: Vec<_> = text(&output.stdout)
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("taviolo "))
        .filter_map(|arguments| arguments.split_whitespace().next())
        .flat_map(|commands| commands.split('|'))
        .filter(|command| command.starts_with("serve"))
        .collect();
    assert_eq!(advertised_servers, ["serve-browser"]);
    assert_eq!(
        text(&output.stdout)
            .lines()
            .filter(|line| line.trim() == "taviolo serve-browser --config <path>")
            .count(),
        1
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn invalid_grammar_fails_before_loading_or_state_effects() {
    let fixture = Fixture::new();
    std::fs::write(&fixture.source, b"invalid sensitive document").unwrap();
    for arguments in [
        Vec::new(),
        vec![OsStr::new("sensitive-unknown-command")],
        vec![OsStr::new("--help"), OsStr::new("extra")],
        vec![
            OsStr::new("sensitive-unknown-command"),
            OsStr::new("--config"),
            fixture.source.as_os_str(),
        ],
        vec![OsStr::new("check-config"), fixture.source.as_os_str()],
        vec![OsStr::new("prepare-state"), OsStr::new("--config")],
        vec![
            OsStr::new("prepare-state"),
            OsStr::new("--config"),
            fixture.source.as_os_str(),
            OsStr::new("extra"),
        ],
    ] {
        let output = run(&arguments);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(text(&output.stderr).starts_with("usage:"));
        assert!(!text(&output.stderr).contains("sensitive"));
        assert!(!fixture.root.exists());
    }
}

#[test]
fn check_config_does_not_create_selected_state() {
    let fixture = Fixture::new();
    let output = invoke("check-config", &fixture.source);
    assert!(output.status.success());
    assert_eq!(text(&output.stdout), "bootstrap configuration is valid\n");
    assert!(output.stderr.is_empty());
    assert!(!fixture.root.exists());
    assert_eq!(std::fs::read(&fixture.source).unwrap(), fixture.bytes);
}

#[test]
fn check_config_does_not_acquire_owned_state() {
    let fixture = Fixture::new();
    std::fs::create_dir(&fixture.root).unwrap();
    let _authority = StateAuthority::try_acquire(&fixture.root).unwrap();
    let output = invoke("check-config", &fixture.source);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert!(!fixture.root.join("state.sqlite3").exists());
}

#[test]
fn prepare_state_runs_real_preparation_and_can_be_repeated() {
    let fixture = Fixture::new();
    std::fs::create_dir(&fixture.root).unwrap();
    for _ in 0..2 {
        let output = invoke("prepare-state", &fixture.source);
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(
            text(&output.stdout),
            "database prepared: schema 44, SQLite 3.54.1\n"
        );
        assert!(output.stderr.is_empty());
        assert!(fixture.root.join("state.sqlite3").is_file());
        let _authority = StateAuthority::try_acquire(&fixture.root).unwrap();
    }
    assert_eq!(std::fs::read(&fixture.source).unwrap(), fixture.bytes);
}

#[test]
fn prepare_state_respects_existing_authority_without_disclosing_paths() {
    let fixture = Fixture::new();
    std::fs::create_dir(&fixture.root).unwrap();
    let _authority = StateAuthority::try_acquire(&fixture.root).unwrap();
    let output = invoke("prepare-state", &fixture.source);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(text(&output.stderr), "database ownership failed\n");
    assert!(!fixture.root.join("state.sqlite3").exists());
}

#[test]
fn prepare_state_requires_a_preexisting_root_without_fallback() {
    let fixture = Fixture::new();
    let output = invoke("prepare-state", &fixture.source);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(text(&output.stderr), "database ownership failed\n");
    assert!(!fixture.root.exists());
}

#[test]
fn invalid_configuration_is_refused_before_database_access() {
    let fixture = Fixture::new();
    std::fs::create_dir(&fixture.root).unwrap();
    let _authority = StateAuthority::try_acquire(&fixture.root).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&fixture.bytes).unwrap();
    value["sensitive-inline-token"] = serde_json::json!("sensitive-token-value");
    std::fs::write(&fixture.source, serde_json::to_vec(&value).unwrap()).unwrap();
    let output = invoke("prepare-state", &fixture.source);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        text(&output.stderr),
        "invalid bootstrap configuration document\n"
    );
    assert!(!fixture.root.join("state.sqlite3").exists());
}

#[test]
fn missing_source_failure_has_no_raw_path_or_io_message() {
    let fixture = Fixture::new();
    let missing = fixture.source.with_file_name("sensitive-missing-source");
    let output = invoke("prepare-state", &missing);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        text(&output.stderr),
        "bootstrap configuration read failed\n"
    );
    assert!(!fixture.root.exists());
}

#[test]
fn oversized_configuration_is_not_prepared() {
    let fixture = Fixture::new();
    std::fs::write(&fixture.source, vec![b' '; 65537]).unwrap();
    let output = invoke("prepare-state", &fixture.source);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        text(&output.stderr),
        "bootstrap configuration exceeds byte limit\n"
    );
    assert!(!fixture.root.exists());
}

#[test]
fn native_source_path_is_not_converted_lossily() {
    let fixture = Fixture::new();
    let source = fixture.source.with_file_name("operator-\u{03bb}.json");
    std::fs::rename(&fixture.source, &source).unwrap();
    assert!(invoke("check-config", &source).status.success());
    assert!(!fixture.root.exists());
}

#[cfg(unix)]
#[test]
fn non_utf8_source_filename_is_supported() {
    use std::os::unix::ffi::OsStringExt;
    let fixture = Fixture::new();
    let source = fixture
        .source
        .with_file_name(std::ffi::OsString::from_vec(b"operator-\xff.json".to_vec()));
    std::fs::rename(&fixture.source, &source).unwrap();
    assert!(invoke("check-config", &source).status.success());
}

#[cfg(unix)]
#[test]
fn explicit_operator_source_symlink_is_followed() {
    let fixture = Fixture::new();
    let alias = fixture.source.with_file_name("selected-alias.json");
    std::os::unix::fs::symlink(&fixture.source, &alias).unwrap();
    assert!(invoke("check-config", &alias).status.success());
}

#[cfg(target_os = "linux")]
#[test]
fn fifo_source_is_refused_without_waiting_for_a_writer() {
    let fixture = Fixture::new();
    let fifo = fixture.source.with_file_name("operator.fifo");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let output = invoke("check-config", &fifo);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        text(&output.stderr),
        "bootstrap configuration source is not a regular file\n"
    );
    assert!(!fixture.root.exists());
}
