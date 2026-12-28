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
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("interval-cli").unwrap()).unwrap();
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
        if let Some(body) = body {
            let mut input = child.stdin.take().unwrap();
            input.write_all(body.as_bytes()).unwrap();
            drop(input)
        }
        if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("interval CLI fixture deadline")
        }
        child.wait_with_output().unwrap()
    }
}
fn success(output: Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(0),
        "interval command must succeed"
    );
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}
const POLICY: [&str; 10] = [
    "--expected-revision",
    "0",
    "--anchor",
    "100",
    "--interval-seconds",
    "10",
    "--catch-up",
    "all",
    "--item-limit",
    "4",
];
fn plan(fixture: &Fixture, previous: &str, cutoff: &str) -> Output {
    fixture.call(
        "plan-next-interval-cycle",
        &[
            "--schedule",
            "1",
            "--revision",
            "1",
            "--previous-tick",
            previous,
            "--observed-at",
            cutoff,
        ],
        None,
    )
}
#[test]
fn interval_commands_keep_tick_zero_distinct_from_none_and_recover_original_cycle_after_progress() {
    let fixture = Fixture::new();
    let body = r#"{"key":"every-ten"}"#;
    assert_eq!(
        success(fixture.call("revise-interval-schedule", &POLICY, Some(body))),
        "interval schedule saved: schedule 1, revision 1, anchor 100, seconds 10, catch-up all, item-limit 4, last-tick none, current true, replayed false\n"
    );
    let inspect = ["--schedule", "1", "--revision", "1"];
    assert_eq!(
        success(fixture.call("inspect-interval-schedule", &inspect, None)),
        "interval schedule observed: schedule 1, revision 1, anchor 100, seconds 10, catch-up all, item-limit 4, last-tick none, current true\n"
    );
    assert_eq!(
        success(plan(&fixture, "none", "99")),
        "interval cycle observed: found false\n"
    );
    assert_eq!(
        success(plan(&fixture, "none", "135")),
        "interval cycle saved: schedule 1, revision 1, tick 0, scheduled-for 100, observed-at 135, previous-tick none, skipped-due 0, cycle 1, limit 4, admitted 0, closed false, replayed false\n"
    );
    assert_eq!(
        success(plan(&fixture, "0", "135")),
        "interval cycle saved: schedule 1, revision 1, tick 1, scheduled-for 110, observed-at 135, previous-tick 0, skipped-due 0, cycle 2, limit 4, admitted 0, closed false, replayed false\n"
    );
    success(fixture.call("close-discovery-cycle", &["--cycle", "1"], None));
    assert_eq!(
        success(plan(&fixture, "none", "135")),
        "interval cycle saved: schedule 1, revision 1, tick 0, scheduled-for 100, observed-at 135, previous-tick none, skipped-due 0, cycle 1, limit 4, admitted 0, closed true, replayed true\n"
    );
    assert!(
        success(fixture.call("inspect-interval-schedule", &inspect, None))
            .contains("last-tick 1, current true\n")
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}

fn rejected(output: Output, message: &str) {
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("state store operation failed: {message}\n")
    );
}
#[test]
fn interval_latest_policy_and_exact_old_receipts_survive_revision_and_cutoff_conflicts() {
    let fixture = Fixture::new();
    let body = r#"{"key":"every-ten"}"#;
    success(fixture.call("revise-interval-schedule", &POLICY, Some(body)));
    success(plan(&fixture, "none", "135"));
    let revised = [
        "--expected-revision",
        "1",
        "--anchor",
        "200",
        "--interval-seconds",
        "20",
        "--catch-up",
        "latest",
        "--item-limit",
        "2",
    ];
    let saved = success(fixture.call("revise-interval-schedule", &revised, Some(body)));
    assert_eq!(
        saved,
        "interval schedule saved: schedule 1, revision 2, anchor 200, seconds 20, catch-up latest, item-limit 2, last-tick none, current true, replayed false\n"
    );
    let old = success(fixture.call(
        "inspect-interval-schedule",
        &["--schedule", "1", "--revision", "1"],
        None,
    ));
    assert!(old.contains(
        "anchor 100, seconds 10, catch-up all, item-limit 4, last-tick 0, current false\n"
    ));
    let replay = success(fixture.call("revise-interval-schedule", &POLICY, Some(body)));
    assert!(replay.contains("revision 1, anchor 100"));
    assert!(replay.contains("last-tick 0, current false, replayed true\n"));
    assert!(
        success(plan(&fixture, "none", "135"))
            .contains("cycle 1, limit 4, admitted 0, closed false, replayed true\n")
    );
    let plan2 = |previous, cutoff| {
        fixture.call(
            "plan-next-interval-cycle",
            &[
                "--schedule",
                "1",
                "--revision",
                "2",
                "--previous-tick",
                previous,
                "--observed-at",
                cutoff,
            ],
            None,
        )
    };
    assert_eq!(
        success(plan2("none", "199")),
        "interval cycle observed: found false\n"
    );
    assert_eq!(
        success(plan2("none", "275")),
        "interval cycle saved: schedule 1, revision 2, tick 3, scheduled-for 260, observed-at 275, previous-tick none, skipped-due 3, cycle 2, limit 2, admitted 0, closed false, replayed false\n"
    );
    for output in [
        plan2("none", "276"),
        plan2("2", "275"),
        plan(&fixture, "0", "135"),
    ] {
        rejected(output, "interval schedule or planning position conflicts");
    }
    let mut changed = POLICY;
    changed[3] = "101";
    rejected(
        fixture.call("revise-interval-schedule", &changed, Some(body)),
        "interval schedule or planning position conflicts",
    );
    assert_eq!(
        success(plan2("3", "280")),
        "interval cycle saved: schedule 1, revision 2, tick 4, scheduled-for 280, observed-at 280, previous-tick 3, skipped-due 0, cycle 3, limit 2, admitted 0, closed false, replayed false\n"
    );
    assert!(
        success(fixture.call("inspect-interval-schedule", &["--schedule", "1", "--revision", "2"], None))
            .contains("revision 2, anchor 200, seconds 20, catch-up latest, item-limit 2, last-tick 4, current true\n")
    );
    assert_eq!(
        success(fixture.call(
            "inspect-interval-schedule",
            &["--schedule", "1", "--revision", "3"],
            None
        )),
        "interval schedule observed: found false\n"
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}

#[test]
fn interval_created_cycles_reuse_binding_pages_and_original_item_budget_without_starting_transfers()
{
    let fixture = Fixture::new();
    success(fixture.call(
        "revise-interval-schedule",
        &POLICY,
        Some(r#"{"key":"workflow"}"#),
    ));
    success(plan(&fixture, "none", "135"));
    success(fixture.call(
        "register-discovery-source",
        &[],
        Some(r#"{"namespace":"account","identifier":"stable"}"#),
    ));
    success(fixture.call(
        "bind-discovery-cycle-source",
        &["--cycle", "1", "--source", "1"],
        None,
    ));
    let items: Vec<_> = (1..=6)
        .map(|n| serde_json::json!({"item":format!("item-{n}"),"eligibility":"eligible"}))
        .collect();
    let page = serde_json::json!({"key":"first-page","items":items}).to_string();
    success(fixture.call(
        "record-discovery-page",
        &[
            "--cycle",
            "1",
            "--expected-previous",
            "0",
            "--observed-at",
            "135",
            "--end",
            "exhausted",
        ],
        Some(&page),
    ));
    assert!(!fixture.root.join("acquisition.key").exists());
    for n in 1..=4 {
        let item = format!("item-{n}");
        let request = format!("request-{n}");
        success(fixture.call(
            "admit-cycle-http",
            &[
                "--cycle",
                "1",
                "--item-key",
                &item,
                "--request-key",
                &request,
                "--max-bytes",
                "100",
                "--max-attempts",
                "2",
                "--max-pending",
                "10",
            ],
            Some("https://fixture.invalid/owned"),
        ));
    }
    success(fixture.call("cancel-http", &["--job", "1"], None));
    success(fixture.call("close-discovery-cycle", &["--cycle", "1"], None));
    let original = success(plan(&fixture, "none", "135"));
    assert!(original.contains("cycle 1, limit 4, admitted 4, closed true, replayed true\n"));
    success(plan(&fixture, "0", "135"));
    success(fixture.call(
        "bind-discovery-cycle-source",
        &["--cycle", "2", "--source", "1"],
        None,
    ));
    success(fixture.call(
        "admit-cycle-http",
        &[
            "--cycle",
            "2",
            "--item-key",
            "later",
            "--request-key",
            "later",
            "--max-bytes",
            "100",
            "--max-attempts",
            "2",
            "--max-pending",
            "10",
        ],
        Some("https://fixture.invalid/later"),
    ));
    assert!(
        success(plan(&fixture, "0", "135"))
            .contains("cycle 2, limit 4, admitted 1, closed false, replayed true\n")
    );
    let observed = success(fixture.call("inspect-discovery-page-head", &["--cycle", "1"], None));
    assert!(observed.contains("seen 6, eligible 6, ineligible 0, undetermined 0, admitted 4, cycle-admitted 4, cycle-limit 4, cycle-closed true"));
}

#[test]
fn interval_scope_and_current_grants_apply_to_policy_reads_planning_and_original_replays() {
    let mut fixture = Fixture::new();
    let config = BootstrapConfig::from_file(&fixture.config).unwrap();
    let first = fixture.scope;
    let body = r#"{"key":"scope"}"#;
    success(fixture.call("revise-interval-schedule", &POLICY, Some(body)));
    success(plan(&fixture, "none", "135"));
    let second = provision_local_scope(
        &fixture.root,
        &ProvisioningKey::parse("second-interval").unwrap(),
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
        success(fixture.call(
            "inspect-interval-schedule",
            &["--schedule", "1", "--revision", "1"],
            None
        )),
        "interval schedule observed: found false\n"
    );
    let own = success(fixture.call("revise-interval-schedule", &POLICY, Some(body)));
    assert!(own.contains("schedule 2, revision 1"));
    let inspect = ["--schedule", "2", "--revision", "1"];
    let plan = [
        "--schedule",
        "2",
        "--revision",
        "1",
        "--previous-tick",
        "none",
        "--observed-at",
        "135",
    ];
    assert!(
        success(fixture.call("plan-next-interval-cycle", &plan, None)).contains("cycle 2, limit 4")
    );
    native::set_download_grant(&config, second, true).unwrap();
    fixture.scope = second;
    assert_eq!(
        success(fixture.call("inspect-interval-schedule", &inspect, None)),
        "interval schedule observed: found false\n"
    );
    fixture.scope = shared;
    native::set_download_grant(&config, shared, false).unwrap();
    for (command, tail, input) in [
        ("revise-interval-schedule", POLICY.to_vec(), Some(body)),
        ("inspect-interval-schedule", inspect.to_vec(), None),
        ("plan-next-interval-cycle", plan.to_vec(), None),
    ] {
        rejected(
            fixture.call(command, &tail, input),
            "acquisition permission denied",
        );
    }
    native::set_download_grant(&config, shared, true).unwrap();
    assert!(
        success(fixture.call("plan-next-interval-cycle", &plan, None))
            .contains("cycle 2, limit 4, admitted 0, closed false, replayed true\n")
    );
    let case = success(fixture.call(
        "revise-interval-schedule",
        &POLICY,
        Some(r#"{"key":"Scope"}"#),
    ));
    assert!(case.contains("schedule 3, revision 1"));
    assert!(!fixture.root.join("acquisition.key").exists());
}
