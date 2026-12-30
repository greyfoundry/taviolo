use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
    time::Duration,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native,
    persistence::local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
};
use wait_timeout::ChildExt;

struct Fixture {
    _directory: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    scope: ProvisionedScope,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("interest-cli-consumer").unwrap(),
        )
        .unwrap();
        let config = directory.path().join("operator.json");
        std::fs::write(
            &config,
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1, "state_root": root, "max_parallelism": 2,
            }))
            .unwrap(),
        )
        .unwrap();
        native::set_download_grant(&BootstrapConfig::from_file(&config).unwrap(), scope, true)
            .unwrap();
        let fixture = Self {
            _directory: directory,
            root,
            config,
            scope,
        };
        let mut profile = Command::new(env!("CARGO_BIN_EXE_taviolo"));
        profile
            .arg("revise-behavior-profile")
            .arg("--config")
            .arg(&fixture.config)
            .arg("--library")
            .arg(scope.library.0.to_string())
            .args([
                "--profile-key",
                "private-profile",
                "--expected-revision",
                "0",
                "--parallelism",
                "2",
            ]);
        success(finish(profile, None));
        success(fixture.call(
            "register-discovery-source",
            &[],
            Some(r#"{"namespace":"private-account","identifier":"owned-source"}"#),
        ));
        fixture
    }
    fn call(&self, command: &str, tail: &[&str], body: Option<&str>) -> Output {
        let mut call = Command::new(env!("CARGO_BIN_EXE_taviolo"));
        call.arg(command)
            .arg("--config")
            .arg(&self.config)
            .arg("--principal")
            .arg(self.scope.principal.0.to_string())
            .arg("--library")
            .arg(self.scope.library.0.to_string())
            .args(tail);
        finish(call, body)
    }
}
fn finish(mut command: Command, body: Option<&str>) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(body) = body {
        let mut input = child.stdin.take().unwrap();
        input.write_all(body.as_bytes()).unwrap();
        drop(input);
    }
    // With no body, keep the pipe open: metadata commands must not read it.
    if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
        panic!("recurring interest CLI fixture deadline");
    }
    child.wait_with_output().unwrap()
}
fn success(output: Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(0),
        "recurring interest command must succeed"
    );
    assert!(output.stderr.is_empty());
    let line = String::from_utf8(output.stdout).unwrap();
    for private in [
        "private-profile",
        "private-account",
        "owned-source",
        "private-interest",
    ] {
        assert!(!line.contains(private));
    }
    line
}
const NAME: &str = r#"{"key":"private-interest"}"#;
const ORIGINAL: &str = r#"{
    "key":"private-interest","source":1,
    "profile":{"key":"private-profile","revision":1},"enabled":true,
    "discovery":{"cadence":{"interval_seconds":60,"catch_up":"all"},
        "recurring_item_limit":4,
        "initial_backfill":{"kind":"most_recent_observed","selection_limit":8,"admission_limit":3},
        "order":"newest_observed"}
}"#;
const DISABLED: &str = r#"{"key":"private-interest","source":1,
    "profile":{"key":"private-profile","revision":1},"enabled":false,"discovery":{}}"#;

#[test]
fn original_interest_revision_replays_after_later_desired_edit_and_cold_metadata_keeps_exact_history()
 {
    let f = Fixture::new();
    assert_eq!(
        success(f.call("find-recurring-interest", &[], Some(NAME))),
        "recurring interest observed: found false\n"
    );
    let first = success(f.call(
        "revise-recurring-interest",
        &["--expected-revision", "0"],
        Some(ORIGINAL),
    ));
    assert!(first.starts_with("recurring interest saved: interest 1, revision 1, source 1, profile-revision 1, enabled true,"));
    assert!(first.contains("interval-seconds 60, catch-up all, item-limit 4, backfill most-recent-observed, selection-limit 8, admission-limit 3, order newest-observed,"));
    assert!(first.ends_with(", replayed false\n"));
    let second = success(f.call(
        "revise-recurring-interest",
        &["--expected-revision", "1"],
        Some(DISABLED),
    ));
    assert!(second.contains("revision 2, source 1, profile-revision 1, enabled false,"));
    assert!(second.contains("interval-seconds inherit, catch-up inherit, item-limit inherit, backfill inherit, selection-limit inherit, admission-limit inherit, order inherit,"));
    assert_eq!(
        success(f.call(
            "revise-recurring-interest",
            &["--expected-revision", "0"],
            Some(ORIGINAL)
        )),
        first.replace(", replayed false\n", ", replayed true\n")
    );
    let as_observation = |line: &str| {
        line.replace("recurring interest saved:", "recurring interest observed:")
            .replace(", replayed false\n", "\n")
    };
    assert_eq!(
        success(f.call(
            "inspect-recurring-interest",
            &["--interest", "1", "--revision", "1"],
            None
        )),
        as_observation(&first)
    );
    assert_eq!(
        success(f.call("find-recurring-interest", &[], Some(NAME))),
        as_observation(&second)
    );
    success(f.call(
        "register-discovery-source",
        &[],
        Some(r#"{"namespace":"private-account","identifier":"other-owned-source"}"#),
    ));
    let changed_source = ORIGINAL.replace("\"source\":1", "\"source\":2");
    let refused_source = f.call(
        "revise-recurring-interest",
        &["--expected-revision", "2"],
        Some(&changed_source),
    );
    assert_eq!(refused_source.status.code(), Some(1));
    assert!(refused_source.stdout.is_empty());
    assert_eq!(
        success(f.call("find-recurring-interest", &[], Some(NAME))),
        as_observation(&second)
    );
    let changed_original = ORIGINAL.replace("\"enabled\":true", "\"enabled\":false");
    let failed = f.call(
        "revise-recurring-interest",
        &["--expected-revision", "0"],
        Some(&changed_original),
    );
    assert_eq!(failed.status.code(), Some(1));
    assert!(failed.stdout.is_empty());
    assert!(!f.root.join("acquisition.key").exists());
}

#[test]
fn every_interest_read_and_original_retry_rechecks_current_grants() {
    let f = Fixture::new();
    success(f.call(
        "revise-recurring-interest",
        &["--expected-revision", "0"],
        Some(ORIGINAL),
    ));
    let config = BootstrapConfig::from_file(&f.config).unwrap();
    native::set_download_grant(&config, f.scope, false).unwrap();
    for (command, tail, body) in [
        ("find-recurring-interest", vec![], Some(NAME)),
        (
            "inspect-recurring-interest",
            vec!["--interest", "1", "--revision", "1"],
            None,
        ),
        (
            "revise-recurring-interest",
            vec!["--expected-revision", "0"],
            Some(ORIGINAL),
        ),
    ] {
        let out = f.call(command, &tail, body);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("private-interest"));
    }
    native::set_download_grant(&config, f.scope, true).unwrap();
    assert!(
        success(f.call(
            "revise-recurring-interest",
            &["--expected-revision", "0"],
            Some(ORIGINAL)
        ))
        .ends_with(", replayed true\n")
    );
}

#[test]
fn interest_lookup_is_scoped_and_cannot_read_another_library_original() {
    let mut f = Fixture::new();
    success(f.call(
        "revise-recurring-interest",
        &["--expected-revision", "0"],
        Some(ORIGINAL),
    ));
    f.scope = provision_local_scope(
        &f.root,
        &ProvisioningKey::parse("interest-cli-other").unwrap(),
    )
    .unwrap();
    native::set_download_grant(
        &BootstrapConfig::from_file(&f.config).unwrap(),
        f.scope,
        true,
    )
    .unwrap();
    assert_eq!(
        success(f.call("find-recurring-interest", &[], Some(NAME))),
        "recurring interest observed: found false\n"
    );
    let out = f.call(
        "inspect-recurring-interest",
        &["--interest", "1", "--revision", "1"],
        None,
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}

#[test]
fn valid_interest_metadata_syntax_reaches_configuration_loading_without_consuming_input() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("owned-missing-private-config.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_taviolo"));
    command
        .arg("inspect-recurring-interest")
        .arg("--config")
        .arg(&missing)
        .args([
            "--principal",
            "1",
            "--library",
            "1",
            "--interest",
            "1",
            "--revision",
            "1",
        ]);
    let out = finish(command, None);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&out.stderr).contains("owned-missing-private-config"));
}
