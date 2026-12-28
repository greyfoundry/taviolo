use std::{
    io::{Read, Write},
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
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("page-cli").unwrap()).unwrap();
        let config = directory.path().join("operator.json");
        std::fs::write(
            &config,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":2}),
            )
            .unwrap(),
        )
        .unwrap();
        native::set_download_grant(&BootstrapConfig::from_file(&config).unwrap(), scope, true)
            .unwrap();
        Self {
            _directory: directory,
            root,
            config,
            scope,
        }
    }
    fn call(&self, command: &str, tail: &[&str], body: Option<&str>) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
            .arg(command)
            .arg("--config")
            .arg(&self.config)
            .arg("--principal")
            .arg(self.scope.principal.0.to_string())
            .arg("--library")
            .arg(self.scope.library.0.to_string())
            .args(tail)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Legal 256-item metadata output exceeds a pipe's smallest platform buffer.
        // Drain bounded output while the parent enforces the existing child deadline.
        let stdout = child.stdout.take().unwrap();
        let stdout = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout.take(65537).read_to_end(&mut bytes).unwrap();
            assert!(bytes.len() <= 65536, "page fixture stdout bound");
            bytes
        });
        let stderr = child.stderr.take().unwrap();
        let stderr = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stderr.take(16385).read_to_end(&mut bytes).unwrap();
            assert!(bytes.len() <= 16384, "page fixture stderr bound");
            bytes
        });
        if let Some(body) = body {
            let mut input = child.stdin.take().unwrap();
            input.write_all(body.as_bytes()).unwrap();
            drop(input);
        }
        let status = child.wait_timeout(Duration::from_secs(20));
        if !matches!(status, Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
        }
        let stdout = stdout.join().unwrap();
        let stderr = stderr.join().unwrap();
        Output {
            status: status
                .expect("page fixture wait")
                .expect("page CLI fixture deadline"),
            stdout,
            stderr,
        }
    }
    fn register(&self, identifier: &str) {
        let body = serde_json::json!({"namespace":"account","identifier":identifier}).to_string();
        success(self.call("register-discovery-source", &[], Some(&body)));
    }
    fn revise(&self, expected: &str, source: &str, time: &str) {
        success(self.call(
            "revise-discovery-source-alias",
            &[
                "--expected-revision",
                expected,
                "--target-source",
                source,
                "--observed-at",
                time,
            ],
            Some(r#"{"namespace":"account","alias":"channel"}"#),
        ));
    }
    fn open(&self, key: &str) {
        success(self.call(
            "open-discovery-cycle",
            &["--cycle-key", key, "--item-limit", "4"],
            None,
        ));
    }
}
fn success(output: Output) -> String {
    assert_eq!(output.status.code(), Some(0), "page command must succeed");
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

fn first_page() -> String {
    serde_json::json!({"key":"page-one","items":[
        {"item":"one","eligibility":"eligible"},{"item":"two","eligibility":"ineligible"},
        {"item":"three","eligibility":"undetermined"},{"item":"four","eligibility":"eligible"},
        {"item":"five","eligibility":"eligible"},{"item":"six","eligibility":"eligible"}
    ]})
    .to_string()
}
fn record(fixture: &Fixture, previous: &str, time: &str, end: &str, body: &str) -> Output {
    fixture.call(
        "record-discovery-page",
        &[
            "--cycle",
            "1",
            "--expected-previous",
            previous,
            "--observed-at",
            time,
            "--end",
            end,
        ],
        Some(body),
    )
}
#[test]
fn page_commands_keep_six_observations_separate_from_four_original_charges_after_restart() {
    let fixture = Fixture::new();
    fixture.register("source-A");
    fixture.register("source-B");
    fixture.revise("0", "1", "100");
    fixture.open("observed");
    success(fixture.call(
        "bind-discovery-cycle-source",
        &[
            "--cycle",
            "1",
            "--source",
            "1",
            "--alias",
            "1",
            "--alias-revision",
            "1",
        ],
        None,
    ));
    assert_eq!(
        success(fixture.call("inspect-discovery-page-head", &["--cycle", "1"], None)),
        "discovery page observed: found false\n"
    );
    let body = first_page();
    let first = success(record(&fixture, "0", "100", "more", &body));
    assert_eq!(
        first.lines().next().unwrap(),
        "discovery page saved: cycle 1, sequence 1, source 1, observed-at 100, end more, seen 6, eligible 4, ineligible 1, undetermined 1, admitted 0, cycle-admitted 0, cycle-limit 4, cycle-closed false, current true, replayed false"
    );
    assert_eq!(first.lines().count(), 7);
    assert!(!fixture.root.join("acquisition.key").exists());
    for (index, item) in ["one", "two", "three", "four"].into_iter().enumerate() {
        let key = format!("request-{index}");
        success(fixture.call(
            "admit-cycle-http",
            &[
                "--cycle",
                "1",
                "--item-key",
                item,
                "--request-key",
                &key,
                "--max-bytes",
                "100",
                "--max-attempts",
                "2",
                "--max-pending",
                "4",
            ],
            Some("https://fixture.invalid/owned"),
        ));
    }
    success(fixture.call("cancel-http", &["--job", "1"], None));
    fixture.revise("1", "2", "200");
    fixture.revise("2", "none", "300");
    let next=serde_json::json!({"key":"page-two","items":[{"item":"one","eligibility":"ineligible"},{"item":"five","eligibility":"eligible"}]}).to_string();
    let second = success(record(&fixture, "1", "200", "exhausted", &next));
    assert!(second.starts_with("discovery page saved: cycle 1, sequence 2, source 1, observed-at 200, end exhausted, seen 2, eligible 1, ineligible 1, undetermined 0, admitted 1, cycle-admitted 4, cycle-limit 4, cycle-closed false, current true, replayed false\n"));
    success(fixture.call("close-discovery-cycle", &["--cycle", "1"], None));
    let old = success(fixture.call(
        "inspect-discovery-page",
        &["--cycle", "1", "--sequence", "1"],
        None,
    ));
    assert_eq!(
        old.lines().next().unwrap(),
        "discovery page observed: cycle 1, sequence 1, source 1, observed-at 100, end more, seen 6, eligible 4, ineligible 1, undetermined 1, admitted 4, cycle-admitted 4, cycle-limit 4, cycle-closed true, current false"
    );
    assert!(
        old.contains("page item: ordinal 1, eligibility eligible, job 1, admission-ordinal 1\n")
    );
    assert!(
        old.contains("page item: ordinal 2, eligibility ineligible, job 2, admission-ordinal 2\n")
    );
    assert!(
        old.contains(
            "page item: ordinal 3, eligibility undetermined, job 3, admission-ordinal 3\n"
        )
    );
    assert!(old.contains(
        "page item: ordinal 5, eligibility eligible, job none, admission-ordinal none\n"
    ));
    let replay = success(record(&fixture, "0", "100", "more", &body));
    assert_eq!(
        replay,
        old.replacen(" observed:", " saved:", 1).replacen(
            "current false\n",
            "current false, replayed true\n",
            1
        )
    );
    let head = success(fixture.call("inspect-discovery-page-head", &["--cycle", "1"], None));
    assert!(head.contains("sequence 2, source 1"));
    assert!(head.contains("cycle-closed true, current true\n"));
    assert_eq!(
        success(fixture.call(
            "inspect-discovery-page",
            &["--cycle", "1", "--sequence", "2"],
            None
        )),
        head
    );
    assert!(
        !old.contains("page-one") && !old.contains("account") && !old.contains("fixture.invalid")
    );
}

fn rejected(output: Output, message: &str) {
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("state store operation failed: {message}\n")
    );
}
fn bind(fixture: &Fixture) {
    success(fixture.call(
        "bind-discovery-cycle-source",
        &["--cycle", "1", "--source", "1"],
        None,
    ));
}
#[test]
fn page_conflicts_preserve_original_head_and_empty_exhausted_page_is_not_unknown() {
    let fixture = Fixture::new();
    fixture.register("source");
    fixture.open("pages");
    let body = first_page();
    rejected(
        record(&fixture, "0", "100", "more", &body),
        "discovery cycle requires a pinned source",
    );
    bind(&fixture);
    success(record(&fixture, "0", "100", "more", &body));
    for (previous, time, end) in [
        ("0", "101", "more"),
        ("0", "100", "exhausted"),
        ("1", "100", "more"),
    ] {
        rejected(
            record(&fixture, previous, time, end, &body),
            "discovery page body or position conflicts",
        );
    }
    let original: serde_json::Value = serde_json::from_str(&body).unwrap();
    let mut variants = Vec::new();
    let mut swapped = original.clone();
    swapped["items"].as_array_mut().unwrap().swap(0, 1);
    variants.push(swapped);
    let mut eligibility = original.clone();
    eligibility["items"][0]["eligibility"] = "ineligible".into();
    variants.push(eligibility);
    let mut shorter = original.clone();
    shorter["items"].as_array_mut().unwrap().pop();
    variants.push(shorter);
    let mut key = original.clone();
    key["key"] = "changed-key".into();
    variants.push(key);
    for value in variants {
        rejected(
            record(&fixture, "0", "100", "more", &value.to_string()),
            "discovery page body or position conflicts",
        );
    }
    let old = success(fixture.call("inspect-discovery-page-head", &["--cycle", "1"], None));
    assert!(old.contains("sequence 1, source 1, observed-at 100, end more, seen 6, eligible 4"));
    assert!(old.contains("current true\n"));
    let empty = r#"{"key":"empty","items":[]}"#;
    let saved = success(record(&fixture, "1", "200", "exhausted", empty));
    assert_eq!(saved.lines().count(), 1);
    assert!(saved.contains("sequence 2, source 1, observed-at 200, end exhausted, seen 0, eligible 0, ineligible 0, undetermined 0, admitted 0"));
    for (command, tail) in [
        (
            "inspect-discovery-page",
            vec!["--cycle", "1", "--sequence", "999"],
        ),
        ("inspect-discovery-page-head", vec!["--cycle", "999"]),
    ] {
        assert_eq!(
            success(fixture.call(command, &tail, None)),
            "discovery page observed: found false\n"
        );
    }
    rejected(
        record(
            &fixture,
            "2",
            "300",
            "more",
            r#"{"key":"third","items":[]}"#,
        ),
        "discovery page body or position conflicts",
    );
    success(fixture.call("close-discovery-cycle", &["--cycle", "1"], None));
    rejected(
        record(
            &fixture,
            "2",
            "300",
            "more",
            r#"{"key":"third","items":[]}"#,
        ),
        "discovery cycle is closed",
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}

#[test]
fn page_commands_keep_current_grants_and_shared_scopes_for_new_reads_and_exact_replays() {
    let mut fixture = Fixture::new();
    let config = BootstrapConfig::from_file(&fixture.config).unwrap();
    let first = fixture.scope;
    fixture.register("source-A");
    fixture.open("first");
    bind(&fixture);
    let body = first_page();
    success(record(&fixture, "0", "100", "more", &body));
    let second = provision_local_scope(
        &fixture.root,
        &ProvisioningKey::parse("second-page-cli").unwrap(),
    )
    .unwrap();
    let shared = ProvisionedScope {
        principal: first.principal,
        library: second.library,
    };
    assert_ne!(shared.principal.0, shared.library.0);
    native::set_download_grant(&config, shared, true).unwrap();
    fixture.scope = shared;
    assert_eq!(
        success(fixture.call("inspect-discovery-page-head", &["--cycle", "1"], None)),
        "discovery page observed: found false\n"
    );
    assert_eq!(
        success(fixture.call(
            "inspect-discovery-page",
            &["--cycle", "1", "--sequence", "1"],
            None
        )),
        "discovery page observed: found false\n"
    );
    rejected(
        record(&fixture, "0", "100", "more", &body),
        "discovery cycle not found",
    );
    fixture.register("source-B");
    fixture.open("shared");
    success(fixture.call(
        "bind-discovery-cycle-source",
        &["--cycle", "2", "--source", "2"],
        None,
    ));
    let tail = [
        "--cycle",
        "2",
        "--expected-previous",
        "0",
        "--observed-at",
        "200",
        "--end",
        "more",
    ];
    success(fixture.call("record-discovery-page", &tail, Some(&body)));
    let own = success(fixture.call("inspect-discovery-page-head", &["--cycle", "2"], None));
    assert!(own.contains("cycle 2, sequence 1, source 2"));
    native::set_download_grant(&config, second, true).unwrap();
    fixture.scope = second;
    assert_eq!(
        success(fixture.call("inspect-discovery-page-head", &["--cycle", "2"], None)),
        "discovery page observed: found false\n"
    );
    fixture.scope = shared;
    native::set_download_grant(&config, shared, false).unwrap();
    for (command, tail, input) in [
        ("record-discovery-page", tail.to_vec(), Some(body.as_str())),
        (
            "inspect-discovery-page",
            vec!["--cycle", "2", "--sequence", "1"],
            None,
        ),
        ("inspect-discovery-page-head", vec!["--cycle", "2"], None),
    ] {
        rejected(
            fixture.call(command, &tail, input),
            "acquisition permission denied",
        );
    }
    native::set_download_grant(&config, shared, true).unwrap();
    let replay = success(fixture.call("record-discovery-page", &tail, Some(&body)));
    assert!(replay.contains("cycle 2, sequence 1, source 2"));
    assert!(replay.contains("replayed true\n"));
    assert!(!fixture.root.join("acquisition.key").exists());
}

#[test]
fn page_command_roundtrips_all_256_ordered_items_with_bounded_drained_output() {
    let fixture = Fixture::new();
    fixture.register("source");
    fixture.open("maximum");
    bind(&fixture);
    let items: Vec<_> = (0..256)
        .map(|index| serde_json::json!({"item":format!("{index:064}"),"eligibility":"eligible"}))
        .collect();
    let body = serde_json::json!({"key":"maximum","items":items}).to_string();
    let saved = success(record(&fixture, "0", "100", "more", &body));
    assert_eq!(saved.lines().count(), 257);
    assert!(saved.contains("seen 256, eligible 256, ineligible 0, undetermined 0, admitted 0"));
    assert!(saved.ends_with(
        "page item: ordinal 256, eligibility eligible, job none, admission-ordinal none\n"
    ));
    let observed = success(fixture.call(
        "inspect-discovery-page",
        &["--cycle", "1", "--sequence", "1"],
        None,
    ));
    assert_eq!(
        observed,
        saved
            .replacen(" saved:", " observed:", 1)
            .replacen(", replayed false\n", "\n", 1)
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}
