use std::{
    io::Write,
    process::{Command, Output, Stdio},
    time::Duration,
};
use taviolo_runtime::persistence::acquisitions::{AcquisitionId, DiscoveryCycleId, JobState};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native,
    persistence::local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
};
use wait_timeout::ChildExt;

struct Fixture {
    _directory: tempfile::TempDir,
    config: std::path::PathBuf,
    scope: ProvisionedScope,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("cycle-cli").unwrap()).unwrap();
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
            config,
            scope,
        }
    }
    fn call(&self, command: &str, tail: &[&str], source: Option<&str>) -> Output {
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
        if let Some(source) = source {
            let mut input = child.stdin.take().unwrap();
            input.write_all(source.as_bytes()).unwrap();
            drop(input);
        }
        if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("cycle CLI fixture deadline");
        }
        child.wait_with_output().unwrap()
    }
    fn admit(&self, index: u32, source: &str, pending: &str) -> Output {
        let item = format!("private-item-{index}");
        let key = format!("private-request-{index}");
        self.call(
            "admit-cycle-http",
            &[
                "--cycle",
                "1",
                "--item-key",
                &item,
                "--request-key",
                &key,
                "--max-bytes",
                "100",
                "--max-attempts",
                "2",
                "--max-pending",
                pending,
            ],
            Some(source),
        )
    }
}
fn success(output: Output) -> String {
    assert_eq!(output.status.code(), Some(0), "cycle command must succeed");
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn native_cycle_open_inspect_close_and_replay_never_read_source_stdin() {
    let fixture = Fixture::new();
    let open = ["--cycle-key", "private-cycle-name", "--item-limit", "4"];
    assert_eq!(
        success(fixture.call("open-discovery-cycle", &open, None)),
        "discovery cycle opened: cycle 1, limit 4, admitted 0, closed false, replayed false\n"
    );
    assert_eq!(
        success(fixture.call("inspect-discovery-cycle", &["--cycle", "1"], None)),
        "discovery cycle observed: cycle 1, limit 4, admitted 0, closed false\n"
    );
    let closed = success(fixture.call("close-discovery-cycle", &["--cycle", "1"], None));
    assert_eq!(
        closed,
        "discovery cycle closed: cycle 1, limit 4, admitted 0, closed true\n"
    );
    assert_eq!(
        success(fixture.call("close-discovery-cycle", &["--cycle", "1"], None)),
        closed
    );
    assert_eq!(
        success(fixture.call("open-discovery-cycle", &open, None)),
        "discovery cycle opened: cycle 1, limit 4, admitted 0, closed true, replayed true\n"
    );
}

fn source(index: u32) -> String {
    format!("https://fixture.invalid/private/item-{index}?token=CYCLE-SOURCE-FIXTURE")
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
fn native_six_four_piped_admission_recovers_original_receipts_after_close_and_restart() {
    let fixture = Fixture::new();
    let open = ["--cycle-key", "private-cycle-name", "--item-limit", "4"];
    success(fixture.call("open-discovery-cycle", &open, None));
    for n in 1..=4 {
        let output = success(fixture.admit(n, &source(n), "10"));
        assert_eq!(
            output,
            format!(
                "cycle item: cycle 1, ordinal {n}, job {n}, admitted {n}, state ready, replayed false\n"
            )
        );
        assert!(
            !output.contains("private-item")
                && !output.contains("private-request")
                && !output.contains("fixture.invalid")
                && !output.contains("CYCLE-SOURCE-FIXTURE")
        );
        if n == 1 {
            rejected(
                fixture.admit(2, &source(2), "1"),
                "acquisition queue ceiling reached",
            );
        }
    }
    for n in 5..=6 {
        rejected(
            fixture.admit(n, &source(n), "10"),
            "discovery cycle item budget exhausted",
        );
    }
    success(fixture.call("close-discovery-cycle", &["--cycle", "1"], None));
    assert_eq!(
        success(fixture.admit(1, &source(1), "1")),
        "cycle item: cycle 1, ordinal 1, job 1, admitted 4, state ready, replayed true\n"
    );
    rejected(
        fixture.admit(
            1,
            "https://fixture.invalid/different?token=CHANGED-SOURCE-FIXTURE",
            "1",
        ),
        "acquisition request key conflicts with its original input",
    );
    rejected(
        fixture.call(
            "admit-cycle-http",
            &[
                "--cycle",
                "1",
                "--item-key",
                "private-item-1",
                "--request-key",
                "different-request",
                "--max-bytes",
                "100",
                "--max-attempts",
                "2",
                "--max-pending",
                "1",
            ],
            Some(&source(1)),
        ),
        "discovery cycle input conflicts with its original receipt",
    );
    let config = BootstrapConfig::from_file(&fixture.config).unwrap();
    let cancelled =
        native::cancel_http(&config, fixture.scope, AcquisitionId::from_u64(1).unwrap())
            .unwrap()
            .unwrap();
    assert_eq!(cancelled.snapshot.state, JobState::Cancelled);
    assert_eq!(
        success(fixture.admit(1, &source(1), "1")),
        "cycle item: cycle 1, ordinal 1, job 1, admitted 4, state cancelled, replayed true\n"
    );
    assert_eq!(
        success(fixture.call("inspect-discovery-cycle", &["--cycle", "1"], None)),
        "discovery cycle observed: cycle 1, limit 4, admitted 4, closed true\n"
    );
}

#[test]
fn native_cycle_commands_preserve_deliberately_shared_principal_library_scope() {
    let mut fixture = Fixture::new();
    let original = fixture.scope;
    let config = BootstrapConfig::from_file(&fixture.config).unwrap();
    let second = provision_local_scope(
        config.state_root(),
        &ProvisioningKey::parse("second-cycle-library").unwrap(),
    )
    .unwrap();
    let shared = ProvisionedScope {
        principal: original.principal,
        library: second.library,
    };
    assert_ne!(shared.principal.0, shared.library.0);
    native::set_download_grant(&config, shared, true).unwrap();
    fixture.scope = shared;
    success(fixture.call(
        "open-discovery-cycle",
        &["--cycle-key", "shared-cycle", "--item-limit", "4"],
        None,
    ));
    let record =
        native::inspect_discovery_cycle(&config, shared, DiscoveryCycleId::from_u64(1).unwrap())
            .unwrap()
            .unwrap();
    assert_eq!(
        (record.principal, record.library),
        (shared.principal, shared.library)
    );
    fixture.scope = original;
    rejected(
        fixture.call("inspect-discovery-cycle", &["--cycle", "1"], None),
        "discovery cycle not found",
    );
}

#[test]
fn native_cycle_missing_records_and_current_revocation_return_safe_failures() {
    let fixture = Fixture::new();
    rejected(
        fixture.call("inspect-discovery-cycle", &["--cycle", "999"], None),
        "discovery cycle not found",
    );
    success(fixture.call(
        "open-discovery-cycle",
        &["--cycle-key", "private-cycle-name", "--item-limit", "4"],
        None,
    ));
    native::set_download_grant(
        &BootstrapConfig::from_file(&fixture.config).unwrap(),
        fixture.scope,
        false,
    )
    .unwrap();
    rejected(
        fixture.call("inspect-discovery-cycle", &["--cycle", "1"], None),
        "acquisition permission denied",
    );
    rejected(
        fixture.call("close-discovery-cycle", &["--cycle", "1"], None),
        "acquisition permission denied",
    );
    rejected(
        fixture.admit(1, &source(1), "10"),
        "acquisition permission denied",
    );
}
