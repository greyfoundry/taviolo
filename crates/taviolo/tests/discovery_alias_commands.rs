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
            &ProvisioningKey::parse("alias-cli-consumer").unwrap(),
        )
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
            panic!("alias CLI fixture deadline");
        }
        child.wait_with_output().unwrap()
    }
    fn register(&self, identifier: &str) -> String {
        let body =
            serde_json::json!({"namespace":"fixture-account","identifier":identifier}).to_string();
        success(self.call("register-discovery-source", &[], Some(&body)))
    }
    fn revise(&self, expected: &str, target: &str, observed: &str) -> Output {
        self.call(
            "revise-discovery-source-alias",
            &[
                "--expected-revision",
                expected,
                "--target-source",
                target,
                "--observed-at",
                observed,
            ],
            Some(NAME),
        )
    }
}
const NAME: &str = r#"{"namespace":"fixture-account","alias":"mutable-channel"}"#;
fn success(output: Output) -> String {
    assert_eq!(output.status.code(), Some(0), "alias command must succeed");
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn alias_commands_preserve_original_history_after_reassignment_unbinding_and_restart() {
    let fixture = Fixture::new();
    fixture.register("source-A");
    fixture.register("source-B");
    assert_eq!(
        success(fixture.call("resolve-discovery-source-alias", &[], Some(NAME))),
        "discovery alias observed: found false\n"
    );
    assert_eq!(
        success(fixture.revise("0", "1", "100")),
        "discovery alias saved: alias 1, revision 1, target 1, observed-at 100, current true, replayed false\n"
    );
    assert_eq!(
        success(fixture.revise("1", "2", "200")),
        "discovery alias saved: alias 1, revision 2, target 2, observed-at 200, current true, replayed false\n"
    );
    assert_eq!(
        success(fixture.revise("2", "none", "300")),
        "discovery alias saved: alias 1, revision 3, target none, observed-at 300, current true, replayed false\n"
    );
    assert_eq!(
        success(fixture.call("resolve-discovery-source-alias", &[], Some(NAME))),
        "discovery alias observed: alias 1, revision 3, target none, observed-at 300, current true\n"
    );
    assert_eq!(
        success(fixture.call(
            "inspect-discovery-source-alias",
            &["--alias", "1", "--revision", "1"],
            None
        )),
        "discovery alias observed: alias 1, revision 1, target 1, observed-at 100, current false\n"
    );
    assert_eq!(
        success(fixture.call(
            "inspect-discovery-source-alias",
            &["--alias", "1", "--revision", "2"],
            None
        )),
        "discovery alias observed: alias 1, revision 2, target 2, observed-at 200, current false\n"
    );
    assert_eq!(
        success(fixture.revise("0", "1", "100")),
        "discovery alias saved: alias 1, revision 1, target 1, observed-at 100, current false, replayed true\n"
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
fn alias_changed_target_time_and_predecessor_fail_without_advancing_history() {
    let fixture = Fixture::new();
    fixture.register("source-A");
    fixture.register("source-B");
    success(fixture.revise("0", "1", "100"));
    for (expected, target, observed) in [("0", "2", "100"), ("0", "1", "101"), ("9", "1", "100")] {
        rejected(
            fixture.revise(expected, target, observed),
            "discovery source or alias revision conflicts",
        );
    }
    assert_eq!(
        success(fixture.call("resolve-discovery-source-alias", &[], Some(NAME))),
        "discovery alias observed: alias 1, revision 1, target 1, observed-at 100, current true\n"
    );
    success(fixture.revise("1", "2", "200"));
    let unknown_target = fixture.revise("2", "999", "300");
    assert_eq!(unknown_target.status.code(), Some(1));
    assert!(unknown_target.stdout.is_empty());
    let diagnostic = String::from_utf8(unknown_target.stderr).unwrap();
    assert!(!diagnostic.contains("mutable-channel") && !diagnostic.contains("fixture-account"));
    assert_eq!(
        success(fixture.call("resolve-discovery-source-alias", &[], Some(NAME))),
        "discovery alias observed: alias 1, revision 2, target 2, observed-at 200, current true\n"
    );
    let unknown = fixture.call(
        "inspect-discovery-source-alias",
        &["--alias", "999", "--revision", "1"],
        None,
    );
    assert_eq!(unknown.status.code(), Some(1));
    assert!(unknown.stdout.is_empty());
    assert_eq!(unknown.stderr, b"native content record unavailable\n");
    assert_eq!(
        success(fixture.revise("0", "1", "100")),
        "discovery alias saved: alias 1, revision 1, target 1, observed-at 100, current false, replayed true\n"
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}

#[test]
fn alias_operator_scope_namespace_and_current_grants_remain_sdk_boundaries() {
    let mut fixture = Fixture::new();
    let config = BootstrapConfig::from_file(&fixture.config).unwrap();
    let original = fixture.scope;
    fixture.register("source-A");
    success(fixture.revise("0", "1", "100"));
    let second = provision_local_scope(
        &fixture.root,
        &ProvisioningKey::parse("second-alias-cli").unwrap(),
    )
    .unwrap();
    let shared = ProvisionedScope {
        principal: original.principal,
        library: second.library,
    };
    assert_ne!(shared.principal.0, shared.library.0);
    native::set_download_grant(&config, shared, true).unwrap();
    fixture.scope = shared;
    fixture.register("source-A");
    assert_eq!(
        success(fixture.call("resolve-discovery-source-alias", &[], Some(NAME))),
        "discovery alias observed: found false\n"
    );
    let foreign = fixture.call(
        "inspect-discovery-source-alias",
        &["--alias", "1", "--revision", "1"],
        None,
    );
    assert_eq!(foreign.status.code(), Some(1));
    assert_eq!(foreign.stderr, b"native content record unavailable\n");
    assert_eq!(
        success(fixture.revise("0", "2", "200")),
        "discovery alias saved: alias 2, revision 1, target 2, observed-at 200, current true, replayed false\n"
    );
    let foreign_target = fixture.revise("1", "1", "300");
    assert_eq!(foreign_target.status.code(), Some(1));
    assert!(foreign_target.stdout.is_empty());
    let other_name = r#"{"namespace":"other-account","alias":"mutable-channel"}"#;
    let wrong_namespace = fixture.call(
        "revise-discovery-source-alias",
        &[
            "--expected-revision",
            "0",
            "--target-source",
            "2",
            "--observed-at",
            "300",
        ],
        Some(other_name),
    );
    assert_eq!(wrong_namespace.status.code(), Some(1));
    assert!(wrong_namespace.stdout.is_empty());
    assert_eq!(
        success(fixture.call("resolve-discovery-source-alias", &[], Some(other_name))),
        "discovery alias observed: found false\n"
    );
    native::set_download_grant(&config, second, true).unwrap();
    fixture.scope = second;
    fixture.register("source-A");
    assert_eq!(
        success(fixture.call("resolve-discovery-source-alias", &[], Some(NAME))),
        "discovery alias observed: found false\n"
    );
    success(fixture.revise("0", "3", "300"));
    fixture.scope = shared;
    native::set_download_grant(&config, shared, false).unwrap();
    for (command, tail, body) in [
        (
            "revise-discovery-source-alias",
            &[
                "--expected-revision",
                "0",
                "--target-source",
                "2",
                "--observed-at",
                "200",
            ][..],
            Some(NAME),
        ),
        ("resolve-discovery-source-alias", &[][..], Some(NAME)),
        (
            "inspect-discovery-source-alias",
            &["--alias", "2", "--revision", "1"][..],
            None,
        ),
    ] {
        rejected(
            fixture.call(command, tail, body),
            "acquisition permission denied",
        );
    }
    native::set_download_grant(&config, shared, true).unwrap();
    assert_eq!(
        success(fixture.revise("0", "2", "200")),
        "discovery alias saved: alias 2, revision 1, target 2, observed-at 200, current true, replayed true\n"
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}
