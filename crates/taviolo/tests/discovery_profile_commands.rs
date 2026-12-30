use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Output, Stdio},
    time::Duration,
};
use taviolo_runtime::persistence::local_authority::{
    ProvisionedScope, ProvisioningKey, provision_local_scope,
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
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("profile-cli-owned").unwrap())
                .unwrap();
        let config = directory.path().join("operator.json");
        let f = Self {
            _directory: directory,
            root,
            config,
            scope,
        };
        f.ceiling(8);
        f
    }
    fn ceiling(&self, ceiling: u16) {
        std::fs::write(&self.config, serde_json::to_vec(&serde_json::json!({"schema_version":1,"state_root":self.root,"max_parallelism":ceiling})).unwrap()).unwrap();
    }
    fn call(&self, command: &str, tail: &[&str], input: &str) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_taviolo"));
        c.arg(command)
            .arg("--config")
            .arg(&self.config)
            .arg("--library")
            .arg(self.scope.library.0.to_string())
            .args(tail);
        finish(c, input)
    }
    fn revise(&self, expected: &str, input: &str) -> Output {
        self.call(
            "revise-discovery-profile",
            &["--expected-revision", expected],
            input,
        )
    }
    fn explain(&self, revision: &str, input: &str) -> Output {
        self.call(
            "explain-discovery-profile",
            &["--revision", revision],
            input,
        )
    }
}
fn finish(mut command: Command, input: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Drain both bounded streams while the child runs, including Windows usage output.
    fn drain(stream: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stream.take(65537).read_to_end(&mut bytes).unwrap();
            assert!(bytes.len() <= 65536, "CLI fixture output is bounded");
            bytes
        })
    }
    let out = drain(child.stdout.take().unwrap());
    let err = drain(child.stderr.take().unwrap());
    let mut writer = child.stdin.take().unwrap();
    writer.write_all(input.as_bytes()).unwrap();
    drop(writer);
    if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
        let _ = out.join();
        let _ = err.join();
        panic!("discovery profile CLI fixture deadline");
    }
    let status = child.wait().unwrap();
    Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}
fn success(output: Output) -> String {
    assert_eq!(output.status.code(), Some(0), "profile command succeeds");
    assert!(output.stderr.is_empty());
    let line = String::from_utf8(output.stdout).unwrap();
    for private in ["private-parent", "private-profile"] {
        assert!(!line.contains(private));
    }
    line
}
const DESIRED: &str = r#"{"key":"private-profile","parallelism":null,"parent":{"key":"private-parent","revision":1},"discovery":{"cadence":{"interval_seconds":60,"catch_up":"latest"},"recurring_item_limit":4,"initial_backfill":{"kind":"most_recent_observed","selection_limit":8,"admission_limit":3},"order":"newest_observed"}}"#;
const CONTEXT: &str = r#"{"key":"private-profile","context":{"default_parallelism":1,"default_discovery":{"cadence":{"interval_seconds":300,"catch_up":"all"},"recurring_item_limit":8,"initial_backfill":{"kind":"disabled"},"order":"oldest_observed"},"group_discovery":{"recurring_item_limit":6},"subscription_discovery":{"order":"oldest_observed"},"operation_discovery":{"cadence":{"interval_seconds":120,"catch_up":"all"}},"bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}}}"#;
fn plain_context() -> serde_json::Value {
    let mut v: serde_json::Value = serde_json::from_str(CONTEXT).unwrap();
    for name in [
        "group_discovery",
        "subscription_discovery",
        "operation_discovery",
    ] {
        v["context"][name] = serde_json::json!({});
    }
    v
}
#[test]
fn desired_discovery_history_retries_exactly_after_later_edits_and_parent_changes() {
    let f = Fixture::new();
    success(f.call(
        "revise-behavior-profile",
        &[
            "--profile-key",
            "private-parent",
            "--expected-revision",
            "0",
            "--parallelism",
            "3",
        ],
        "",
    ));
    let first = success(f.revise("0", DESIRED));
    assert!(first.starts_with(
        "discovery profile revised: schema 3, revision 1, parallelism inherit, parent-revision 1,"
    ));
    assert!(first.contains("interval-seconds 60, catch-up latest, item-limit 4, backfill most-recent-observed, selection-limit 8, admission-limit 3, order newest-observed"));
    let before = success(f.explain("1", CONTEXT));
    assert!(before.contains("parallelism 3, parallelism-source profile-revision:1, ceiling 8,"));
    assert!(before.contains("interval-seconds 120, catch-up all, item-limit 6,"));
    assert!(before.contains("cadence-source operation, item-limit-source group, backfill-source profile-revision:1, order-source subscription, depth 2,"));
    let second = r#"{"key":"private-profile","parallelism":2,"discovery":{"initial_backfill":{"kind":"disabled"}}}"#;
    assert!(
        success(f.revise("1", second)).contains("revision 2, parallelism 2, parent-revision none,")
    );
    success(f.call(
        "revise-behavior-profile",
        &[
            "--profile-key",
            "private-parent",
            "--expected-revision",
            "1",
            "--parallelism",
            "4",
        ],
        "",
    ));
    assert_eq!(success(f.revise("0", DESIRED)), first);
    assert_eq!(success(f.explain("1", CONTEXT)), before);
    let changed = DESIRED.replace("\"recurring_item_limit\":4", "\"recurring_item_limit\":5");
    let refused = f.revise("0", &changed);
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    assert_eq!(success(f.explain("1", CONTEXT)), before);
    assert!(!f.root.join("acquisition.key").exists());
}
#[test]
fn explanation_enforces_current_explicit_bounds_and_bootstrap_ceiling_without_clamping() {
    let f = Fixture::new();
    let desired = DESIRED.replace(
        "\"parallelism\":null,\"parent\":{\"key\":\"private-parent\",\"revision\":1}",
        "\"parallelism\":9",
    );
    success(f.revise("0", &desired));
    let context = plain_context();
    let refused = f.explain("1", &context.to_string());
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    f.ceiling(10);
    let original = success(f.explain("1", &context.to_string()));
    assert!(original.contains("parallelism 9, parallelism-source profile-revision:1, ceiling 10,"));
    for (field, value) in [
        ("minimum_interval_seconds", 61),
        ("max_recurring_items", 3),
        ("max_backfill_admissions", 2),
        ("max_recent_selection", 7),
    ] {
        let mut current = context.clone();
        current["context"]["bounds"][field] = value.into();
        let refused = f.explain("1", &current.to_string());
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty());
    }
    assert_eq!(success(f.explain("1", &context.to_string())), original);
    let disabled = r#"{"key":"private-profile","parallelism":2,"discovery":{"initial_backfill":{"kind":"disabled"}}}"#;
    success(f.revise("1", disabled));
    let mut zero = context.clone();
    zero["context"]["bounds"]["max_backfill_admissions"] = 0.into();
    zero["context"]["bounds"]["max_recent_selection"] = 0.into();
    assert!(success(f.explain("2", &zero.to_string())).contains("backfill disabled,"));
}
#[test]
fn legacy_profile_kinds_project_explicit_defaults_and_incomplete_context_is_refused_before_missing_config()
 {
    let f = Fixture::new();
    success(f.call(
        "revise-local-profile",
        &[
            "--profile-key",
            "private-profile",
            "--expected-revision",
            "0",
            "--parallelism",
            "2",
        ],
        "",
    ));
    assert!(
        success(f.explain("1", &plain_context().to_string()))
            .starts_with("discovery profile explained: schema 1, revision 1, parallelism 2,")
    );
    success(f.call(
        "revise-behavior-profile",
        &[
            "--profile-key",
            "private-profile",
            "--expected-revision",
            "1",
            "--parallelism",
            "3",
        ],
        "",
    ));
    let second = success(f.explain("2", &plain_context().to_string()));
    assert!(
        second.starts_with("discovery profile explained: schema 2, revision 2, parallelism 3,")
    );
    assert!(second.contains("cadence-source default, item-limit-source default, backfill-source default, order-source default,"));
    for body in [
        r#"{"key":"private-profile"}"#,
        r#"{"key":"private-profile","context":{}}"#,
    ] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_taviolo"));
        c.arg("explain-discovery-profile")
            .arg("--config")
            .arg(f.root.join("owned-missing-profile.json"))
            .args(["--library", "1", "--revision", "1"]);
        let refused = finish(c, body);
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty());
        let error = String::from_utf8(refused.stderr).unwrap();
        assert!(error.contains("input"));
        assert!(!error.contains("private-profile") && !error.contains("owned-missing-profile"));
    }
}
