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
            provision_local_scope(&root, &ProvisioningKey::parse("cycle-source-cli").unwrap())
                .unwrap();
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
            drop(input);
        }
        if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("cycle-source CLI fixture deadline");
        }
        child.wait_with_output().unwrap()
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
    assert_eq!(
        output.status.code(),
        Some(0),
        "cycle-source command must succeed"
    );
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}
fn without_replay(line: &str) -> &str {
    line.strip_suffix(", replayed false\n").unwrap()
}

#[test]
fn cycle_source_binding_preserves_exact_historical_selection_after_alias_changes_and_close() {
    let fixture = Fixture::new();
    fixture.register("source-A");
    fixture.register("source-B");
    fixture.revise("0", "1", "100");
    fixture.revise("1", "2", "200");
    fixture.open("cycle-one");
    let inspect = ["--cycle", "1"];
    assert_eq!(
        success(fixture.call("inspect-discovery-cycle-source", &inspect, None)),
        "discovery cycle source observed: found false\n"
    );
    let bind = [
        "--cycle",
        "1",
        "--source",
        "1",
        "--alias",
        "1",
        "--alias-revision",
        "1",
    ];
    let receipt = success(fixture.call("bind-discovery-cycle-source", &bind, None));
    assert!(receipt.starts_with(
        "discovery cycle source saved: cycle 1, source 1, alias 1, alias-revision 1, bound-at "
    ));
    let saved = without_replay(&receipt);
    let bound: i64 = saved.rsplit_once(", bound-at ").unwrap().1.parse().unwrap();
    assert!(bound >= 0);
    fixture.revise("2", "none", "300");
    success(fixture.call("close-discovery-cycle", &inspect, None));
    assert_eq!(
        success(fixture.call("bind-discovery-cycle-source", &bind, None)),
        format!("{saved}, replayed true\n")
    );
    assert_eq!(
        success(fixture.call("inspect-discovery-cycle-source", &inspect, None)),
        format!("{}\n", saved.replacen(" saved:", " observed:", 1))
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
fn admit(fixture: &Fixture, cycle: &str) {
    let key = format!("request-cycle-{cycle}");
    success(fixture.call(
        "admit-cycle-http",
        &[
            "--cycle",
            cycle,
            "--item-key",
            "one",
            "--request-key",
            &key,
            "--max-bytes",
            "100",
            "--max-attempts",
            "2",
            "--max-pending",
            "4",
        ],
        Some("https://fixture.invalid/owned-item"),
    ));
}

#[test]
fn cycle_source_binding_refuses_retroactive_or_changed_provenance_and_keeps_original_charge() {
    let fixture = Fixture::new();
    fixture.register("source-A");
    fixture.register("source-B");
    fixture.revise("0", "1", "100");
    fixture.revise("1", "2", "200");
    fixture.open("selected");
    let inspect = ["--cycle", "1"];
    for (source, revision) in [("1", "2"), ("2", "1")] {
        rejected(
            fixture.call(
                "bind-discovery-cycle-source",
                &[
                    "--cycle",
                    "1",
                    "--source",
                    source,
                    "--alias",
                    "1",
                    "--alias-revision",
                    revision,
                ],
                None,
            ),
            "discovery source or alias revision conflicts",
        );
        assert_eq!(
            success(fixture.call("inspect-discovery-cycle-source", &inspect, None)),
            "discovery cycle source observed: found false\n"
        );
    }
    let bind = [
        "--cycle",
        "1",
        "--source",
        "2",
        "--alias",
        "1",
        "--alias-revision",
        "2",
    ];
    let receipt = success(fixture.call("bind-discovery-cycle-source", &bind, None));
    assert!(receipt.contains("cycle 1, source 2, alias 1, alias-revision 2, bound-at "));
    admit(&fixture, "1");
    success(fixture.call("cancel-http", &["--job", "1"], None));
    fixture.revise("2", "none", "300");
    success(fixture.call("close-discovery-cycle", &inspect, None));
    assert_eq!(
        success(fixture.call("inspect-discovery-cycle", &inspect, None)),
        "discovery cycle observed: cycle 1, limit 4, admitted 1, closed true\n"
    );
    assert_eq!(
        success(fixture.call("bind-discovery-cycle-source", &bind, None)),
        format!("{}, replayed true\n", without_replay(&receipt))
    );
    for tail in [
        vec!["--cycle", "1", "--source", "2"],
        vec![
            "--cycle",
            "1",
            "--source",
            "1",
            "--alias",
            "1",
            "--alias-revision",
            "1",
        ],
    ] {
        rejected(
            fixture.call("bind-discovery-cycle-source", &tail, None),
            "discovery source or alias revision conflicts",
        );
    }
    fixture.open("admitted-unbound");
    admit(&fixture, "2");
    rejected(
        fixture.call(
            "bind-discovery-cycle-source",
            &["--cycle", "2", "--source", "1"],
            None,
        ),
        "discovery cycle input conflicts with its original receipt",
    );
    fixture.open("closed-unbound");
    success(fixture.call("close-discovery-cycle", &["--cycle", "3"], None));
    rejected(
        fixture.call(
            "bind-discovery-cycle-source",
            &["--cycle", "3", "--source", "1"],
            None,
        ),
        "discovery cycle is closed",
    );
    for cycle in ["2", "3", "999"] {
        assert_eq!(
            success(fixture.call("inspect-discovery-cycle-source", &["--cycle", cycle], None)),
            "discovery cycle source observed: found false\n"
        );
    }
    fixture.open("without-alias");
    let no_alias = ["--cycle", "4", "--source", "1"];
    let plain = success(fixture.call("bind-discovery-cycle-source", &no_alias, None));
    assert!(plain.contains("cycle 4, source 1, alias none, alias-revision none, bound-at "));
    assert_eq!(
        success(fixture.call("bind-discovery-cycle-source", &no_alias, None)),
        format!("{}, replayed true\n", without_replay(&plain))
    );
}

#[test]
fn cycle_source_commands_keep_scope_and_current_grants_on_reads_and_replays() {
    let mut fixture = Fixture::new();
    let config = BootstrapConfig::from_file(&fixture.config).unwrap();
    let first = fixture.scope;
    fixture.register("source-A");
    fixture.open("first");
    let bind = ["--cycle", "1", "--source", "1"];
    let receipt = success(fixture.call("bind-discovery-cycle-source", &bind, None));
    let second = provision_local_scope(
        &fixture.root,
        &ProvisioningKey::parse("second-cycle-source").unwrap(),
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
        success(fixture.call("inspect-discovery-cycle-source", &["--cycle", "1"], None)),
        "discovery cycle source observed: found false\n"
    );
    fixture.register("source-B");
    fixture.open("shared");
    let foreign = fixture.call(
        "bind-discovery-cycle-source",
        &["--cycle", "2", "--source", "1"],
        None,
    );
    assert_eq!(foreign.status.code(), Some(1));
    assert!(foreign.stdout.is_empty());
    let own = ["--cycle", "2", "--source", "2"];
    success(fixture.call("bind-discovery-cycle-source", &own, None));
    native::set_download_grant(&config, second, true).unwrap();
    fixture.scope = second;
    assert_eq!(
        success(fixture.call("inspect-discovery-cycle-source", &["--cycle", "2"], None)),
        "discovery cycle source observed: found false\n"
    );
    fixture.scope = shared;
    native::set_download_grant(&config, shared, false).unwrap();
    rejected(
        fixture.call("bind-discovery-cycle-source", &own, None),
        "acquisition permission denied",
    );
    rejected(
        fixture.call("inspect-discovery-cycle-source", &["--cycle", "2"], None),
        "acquisition permission denied",
    );
    fixture.scope = first;
    assert_eq!(
        success(fixture.call("bind-discovery-cycle-source", &bind, None)),
        format!("{}, replayed true\n", without_replay(&receipt))
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}

#[test]
fn cycle_source_cli_binds_empty_interval_cycle_without_advancing_its_occurrence() {
    use std::num::{NonZeroU16, NonZeroU32};
    use taviolo_runtime::persistence::{
        acquisitions::{IntervalCatchUp, IntervalPolicy, IntervalScheduleKey},
        store::StoreOwner,
    };
    let fixture = Fixture::new();
    fixture.register("interval-source");
    let scope = fixture.scope;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let owner = StoreOwner::open(&fixture.root, NonZeroU16::new(16).unwrap()).unwrap();
    let (reference, first, before) = runtime.block_on(async {
        let client = owner.client();
        let policy = IntervalPolicy::new(
            100,
            NonZeroU32::new(10).unwrap(),
            IntervalCatchUp::All,
            NonZeroU32::new(4).unwrap(),
        )
        .unwrap();
        let reference = client
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("owned-interval").unwrap(),
                0,
                policy,
            )
            .await
            .unwrap()
            .schedule
            .reference;
        let first = client
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        let before = client
            .inspect_interval_schedule(scope.principal, scope.library, true, reference)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        (reference, first, before)
    });
    let receipt = success(fixture.call(
        "bind-discovery-cycle-source",
        &["--cycle", "1", "--source", "1"],
        None,
    ));
    assert!(receipt.starts_with("discovery cycle source saved: cycle 1, source 1, alias none, alias-revision none, bound-at "));
    let owner = StoreOwner::open(&fixture.root, NonZeroU16::new(16).unwrap()).unwrap();
    runtime.block_on(async {
        let client = owner.client();
        let replay = client
            .plan_next_interval_cycle(scope.principal, scope.library, true, reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.occurrence, first.occurrence);
        assert_eq!(replay.cycle, first.cycle);
        assert_eq!(
            client
                .inspect_interval_schedule(scope.principal, scope.library, true, reference)
                .await
                .unwrap(),
            before
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!fixture.root.join("acquisition.key").exists());
}
