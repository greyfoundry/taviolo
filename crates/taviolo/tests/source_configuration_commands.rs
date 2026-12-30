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
    source: u64,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("source-configuration-cli-owned").unwrap(),
        )
        .unwrap();
        let config = directory.path().join("operator.json");
        std::fs::write(
            &config,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":8}),
            )
            .unwrap(),
        )
        .unwrap();
        let cfg = BootstrapConfig::from_file(&config).unwrap();
        native::set_download_grant(&cfg, scope, true).unwrap();
        let identity = native::DiscoverySourceIdentityInput::from_reader(
            br#"{"namespace":"configuration-command-fixture","identifier":"original-source"}"#
                .as_slice(),
        )
        .unwrap();
        let source = native::register_discovery_source(&cfg, scope, &identity)
            .unwrap()
            .source
            .id
            .get();
        Self {
            _directory: directory,
            root,
            config,
            scope,
            source,
        }
    }
    fn call(
        &self,
        family: &str,
        operation: &str,
        revision: Option<&str>,
        body: &str,
        hold_stdin: bool,
    ) -> Output {
        self.call_as(self.scope, family, operation, revision, body, hold_stdin)
    }
    fn call_as(
        &self,
        scope: ProvisionedScope,
        family: &str,
        operation: &str,
        revision: Option<&str>,
        body: &str,
        hold_stdin: bool,
    ) -> Output {
        let command = match operation {
            "revise" => format!("revise-{family}-source-configuration"),
            "inspect" => format!("inspect-{family}-source-configuration"),
            "head" => format!("inspect-{family}-source-configuration-head"),
            _ => panic!("owned fixture operation"),
        };
        let mut c = Command::new(env!("CARGO_BIN_EXE_taviolo"));
        c.arg(command)
            .arg("--config")
            .arg(&self.config)
            .arg("--principal")
            .arg(scope.principal.0.to_string())
            .arg("--library")
            .arg(scope.library.0.to_string())
            .arg("--source")
            .arg(self.source.to_string());
        if let Some(r) = revision {
            c.arg(if operation == "revise" {
                "--expected-revision"
            } else {
                "--revision"
            })
            .arg(r);
        }
        finish(c, body, hold_stdin)
    }
}
fn finish(mut command: Command, input: &str, hold_stdin: bool) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    fn drain(stream: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stream.take(65537).read_to_end(&mut bytes).unwrap();
            assert!(bytes.len() <= 65536, "owned CLI output bound");
            bytes
        })
    }
    let out = drain(child.stdout.take().unwrap());
    let err = drain(child.stderr.take().unwrap());
    let mut writer = child.stdin.take().unwrap();
    writer.write_all(input.as_bytes()).unwrap();
    let writer = if hold_stdin {
        Some(writer)
    } else {
        drop(writer);
        None
    };
    if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
        drop(writer);
        let _ = out.join();
        let _ = err.join();
        panic!("source configuration CLI fixture deadline")
    }
    drop(writer);
    let status = child.wait().unwrap();
    Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}
fn success(out: Output) -> String {
    assert_eq!(out.status.code(), Some(0), "configuration command succeeds");
    assert!(out.stderr.is_empty());
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(!s.contains("source.example.test") && !s.contains("owned-private"));
    s
}
fn body(family: &str) -> serde_json::Value {
    let limits = match family {
        "feed" => {
            serde_json::json!({"bytes":65536,"entries":64,"depth":16,"text":4096,"representations":4})
        }
        "opds2" => {
            serde_json::json!({"bytes":65536,"publications":64,"depth":16,"text":4096,"links":32,"nodes":8192})
        }
        "opds12" => {
            serde_json::json!({"bytes":65536,"entries":64,"depth":16,"text":4096,"links":32,"events":8192,"attributes":32,"namespaces":256})
        }
        _ => panic!("owned family"),
    };
    serde_json::json!({"document":"https://source.example.test/input?owned-private-original","limits":limits})
}
fn field<'a>(line: &'a str, name: &str) -> &'a str {
    line.split_once(&format!("{name} "))
        .unwrap()
        .1
        .split(',')
        .next()
        .unwrap()
        .trim()
}
fn exercise_history(family: &str) {
    let f = Fixture::new();
    assert!(success(f.call(family, "head", None, "", true)).ends_with("found false\n"));
    let desired = body(family);
    let first = success(f.call(family, "revise", Some("0"), &desired.to_string(), false));
    assert!(
        first.contains("revision 1, current true")
            && first.contains("replayed false")
            && first.contains("bytes 65536")
    );
    let first_time = field(&first, "recorded-at").to_owned();
    let original = success(f.call(family, "inspect", Some("1"), "", true));
    assert!(original.contains("revision 1, current true"));
    let mut later = desired.clone();
    later["document"] = "https://source.example.test/later?owned-private-future".into();
    later["limits"]["bytes"] = 131072.into();
    let second = success(f.call(family, "revise", Some("1"), &later.to_string(), false));
    assert!(second.contains("revision 2, current true") && second.contains("bytes 131072"));
    let retry = success(f.call(family, "revise", Some("0"), &desired.to_string(), false));
    assert!(
        retry.contains("revision 1, current false")
            && retry.contains("replayed true")
            && retry.contains("bytes 65536")
    );
    assert_eq!(field(&retry, "recorded-at"), first_time);
    let history = success(f.call(family, "inspect", Some("1"), "", true));
    assert!(history.contains("revision 1, current false") && history.contains("bytes 65536"));
    assert_eq!(field(&history, "recorded-at"), first_time);
    let current = success(f.call(family, "head", None, "", true));
    assert!(current.contains("revision 2, current true") && current.contains("bytes 131072"));
    let mut changed = desired.clone();
    changed["document"] = "https://source.example.test/changed?owned-private-conflict".into();
    let refused = f.call(family, "revise", Some("0"), &changed.to_string(), false);
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    assert_eq!(success(f.call(family, "head", None, "", true)), current);
    for (name, value) in desired["limits"].as_object().unwrap() {
        assert_eq!(field(&history, name), value.to_string());
    }
    let cfg = BootstrapConfig::from_file(&f.config).unwrap();
    let queue =
        native::list_http_jobs(&cfg, f.scope, None, std::num::NonZeroU8::new(8).unwrap()).unwrap();
    assert!(queue.entries.is_empty());
}
#[test]
fn feed_configuration_history_and_original_body_retry_survive_later_heads_without_job_admission() {
    exercise_history("feed")
}
#[test]
fn json_configuration_history_keeps_publication_and_node_limits_through_cold_commands() {
    exercise_history("opds2")
}
#[test]
fn xml_configuration_history_keeps_all_eight_bounds_through_original_retries() {
    exercise_history("opds12")
}
#[test]
fn metadata_is_input_free_and_current_grants_and_library_scope_are_rechecked() {
    let f = Fixture::new();
    for family in ["feed", "opds2", "opds12"] {
        success(f.call(
            family,
            "revise",
            Some("0"),
            &body(family).to_string(),
            false,
        ));
        success(f.call(family, "inspect", Some("1"), "", true));
        success(f.call(family, "head", None, "", true));
    }
    let other = provision_local_scope(
        &f.root,
        &ProvisioningKey::parse("other-source-configuration-library").unwrap(),
    )
    .unwrap();
    let cfg = BootstrapConfig::from_file(&f.config).unwrap();
    native::set_download_grant(&cfg, other, true).unwrap();
    for family in ["feed", "opds2", "opds12"] {
        let refused = f.call_as(other, family, "inspect", Some("1"), "", true);
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty());
    }
    native::set_download_grant(&cfg, f.scope, false).unwrap();
    for family in ["feed", "opds2", "opds12"] {
        for operation in ["inspect", "head", "revise"] {
            let refused = f.call(
                family,
                operation,
                if operation == "head" {
                    None
                } else {
                    Some(if operation == "revise" { "0" } else { "1" })
                },
                &body(family).to_string(),
                operation != "revise",
            );
            assert_eq!(refused.status.code(), Some(1));
            assert!(refused.stdout.is_empty());
            let error = String::from_utf8(refused.stderr).unwrap();
            assert!(!error.contains("owned-private") && !error.contains("source.example.test"));
        }
    }
    native::set_download_grant(&cfg, f.scope, true).unwrap();
    for family in ["feed", "opds2", "opds12"] {
        assert!(
            success(f.call(family, "head", None, "", true)).contains("revision 1, current true")
        );
    }
}
