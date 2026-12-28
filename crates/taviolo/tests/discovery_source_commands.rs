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
            &ProvisioningKey::parse("source-cli-consumer").unwrap(),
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
            panic!("source CLI fixture deadline");
        }
        child.wait_with_output().unwrap()
    }
}
fn success(output: Output) -> String {
    assert_eq!(output.status.code(), Some(0), "source command must succeed");
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn stable_source_commands_register_replay_and_find_exact_scoped_identity_without_source_key() {
    let fixture = Fixture::new();
    let input = r#"{"namespace":"private-account","identifier":"Channel:réel"}"#;
    let scope = format!(
        "principal {}, library {}",
        fixture.scope.principal.0, fixture.scope.library.0
    );
    assert_eq!(
        success(fixture.call("register-discovery-source", &[], Some(input))),
        format!("discovery source registered: source 1, {scope}, replayed false\n")
    );
    assert_eq!(
        success(fixture.call("register-discovery-source", &[], Some(input))),
        format!("discovery source registered: source 1, {scope}, replayed true\n")
    );
    assert_eq!(
        success(fixture.call("find-discovery-source", &[], Some(input))),
        format!("discovery source observed: source 1, {scope}\n")
    );
    assert_eq!(
        success(fixture.call("inspect-discovery-source", &["--source", "1"], None)),
        format!("discovery source observed: source 1, {scope}\n")
    );
    let other_case = r#"{"namespace":"private-account","identifier":"Channel:Réel"}"#;
    assert_eq!(
        success(fixture.call("find-discovery-source", &[], Some(other_case))),
        "discovery source observed: found false\n"
    );
    assert_eq!(
        success(fixture.call("register-discovery-source", &[], Some(other_case))),
        format!("discovery source registered: source 2, {scope}, replayed false\n")
    );
    assert_eq!(
        success(fixture.call("find-discovery-source", &[], Some(input))),
        format!("discovery source observed: source 1, {scope}\n")
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}

#[test]
fn source_commands_preserve_shared_scope_namespace_and_current_grants() {
    let mut fixture = Fixture::new();
    let config = BootstrapConfig::from_file(&fixture.config).unwrap();
    let original = fixture.scope;
    let input = r#"{"namespace":"account-A","identifier":"stable-source"}"#;
    success(fixture.call("register-discovery-source", &[], Some(input)));
    let second = provision_local_scope(
        &fixture.root,
        &ProvisioningKey::parse("second-source-cli-scope").unwrap(),
    )
    .unwrap();
    let shared = ProvisionedScope {
        principal: original.principal,
        library: second.library,
    };
    assert_ne!(shared.principal.0, shared.library.0);
    native::set_download_grant(&config, shared, true).unwrap();
    fixture.scope = shared;
    assert_eq!(
        success(fixture.call("find-discovery-source", &[], Some(input))),
        "discovery source observed: found false\n"
    );
    let foreign = fixture.call("inspect-discovery-source", &["--source", "1"], None);
    assert_eq!(foreign.status.code(), Some(1));
    assert!(foreign.stdout.is_empty());
    assert_eq!(foreign.stderr, b"native content record unavailable\n");
    assert_eq!(
        success(fixture.call("register-discovery-source", &[], Some(input))),
        format!(
            "discovery source registered: source 2, principal {}, library {}, replayed false\n",
            shared.principal.0, shared.library.0
        )
    );
    let other_namespace = r#"{"namespace":"account-B","identifier":"stable-source"}"#;
    assert_eq!(
        success(fixture.call("find-discovery-source", &[], Some(other_namespace))),
        "discovery source observed: found false\n"
    );
    fixture.scope = original;
    native::set_download_grant(&config, original, false).unwrap();
    for (command, tail, body) in [
        ("register-discovery-source", &[][..], Some(input)),
        ("find-discovery-source", &[][..], Some(input)),
        ("inspect-discovery-source", &["--source", "1"][..], None),
    ] {
        let denied = fixture.call(command, tail, body);
        assert_eq!(denied.status.code(), Some(1));
        assert!(denied.stdout.is_empty());
        assert_eq!(
            denied.stderr,
            b"state store operation failed: acquisition permission denied\n"
        );
    }
    native::set_download_grant(&config, original, true).unwrap();
    assert_eq!(
        success(fixture.call("register-discovery-source", &[], Some(input))),
        format!(
            "discovery source registered: source 1, principal {}, library {}, replayed true\n",
            original.principal.0, original.library.0
        )
    );
    assert!(!fixture.root.join("acquisition.key").exists());
}

#[test]
fn invalid_identity_documents_leave_registration_unchanged_and_diagnostics_private() {
    let fixture = Fixture::new();
    let mut oversized =
        r#"{"namespace":"fixture-account","identifier":"private-stable-value"}"#.to_owned();
    oversized.extend(std::iter::repeat_n(' ', 8193 - oversized.len()));
    for body in [
        "",
        r#"{"namespace":"private-fixture-account"}"#,
        r#"{"namespace":"private-fixture-account","identifier":"private-id","extra":1}"#,
        r#"{"namespace":"private-fixture-account","identifier":" private-id "}"#,
        oversized.as_str(),
    ] {
        let output = fixture.call("register-discovery-source", &[], Some(body));
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, b"invalid native content input\n");
    }
    let input = r#"{"namespace":"fixture-account","identifier":"stable-value"}"#;
    assert_eq!(
        success(fixture.call("register-discovery-source", &[], Some(input))),
        format!(
            "discovery source registered: source 1, principal {}, library {}, replayed false\n",
            fixture.scope.principal.0, fixture.scope.library.0
        )
    );
    let missing = fixture.call("inspect-discovery-source", &["--source", "999"], None);
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());
    assert_eq!(missing.stderr, b"native content record unavailable\n");
    assert!(!fixture.root.join("acquisition.key").exists());
}
