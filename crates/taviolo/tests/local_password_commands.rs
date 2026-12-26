use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;
use taviolo_runtime::credentials::{PrincipalId, inspect_local_password};
use taviolo_runtime::persistence::StateAuthority;
use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};
use wait_timeout::ChildExt;

struct Running(Option<Child>);
impl Drop for Running {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
fn run(arguments: &[OsString], input: &[u8]) -> Output {
    let mut running = Running(Some(
        Command::new(env!("CARGO_BIN_EXE_taviolo"))
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    ));
    let mut stdin = running.0.as_mut().unwrap().stdin.take().unwrap();
    if let Err(error) = stdin.write_all(input) {
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }
    drop(stdin);
    running
        .0
        .as_mut()
        .unwrap()
        .wait_timeout(Duration::from_secs(30))
        .unwrap()
        .expect("password command deadline");
    running.0.take().unwrap().wait_with_output().unwrap()
}
struct Fixture {
    _directory: tempfile::TempDir,
    root: PathBuf,
    source: PathBuf,
}
impl Fixture {
    fn new(provision: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("private-state");
        let source = directory.path().join("operator.json");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            &source,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":4}),
            )
            .unwrap(),
        )
        .unwrap();
        if provision {
            assert_eq!(
                provision_local_scope(&root, &ProvisioningKey::parse("initial").unwrap())
                    .unwrap()
                    .principal
                    .0,
                1
            );
        }
        Self {
            _directory: directory,
            root,
            source,
        }
    }
    fn arguments(&self, command: &str, expected: &str) -> Vec<OsString> {
        let mut values = vec![
            command.into(),
            "--config".into(),
            self.source.clone().into_os_string(),
            "--principal".into(),
            "1".into(),
        ];
        if command == "set-local-password" {
            values.extend(["--login-name".into(), "private-login".into()]);
        }
        if command != "inspect-local-password" {
            values.extend(["--expected-revision".into(), expected.into()]);
        }
        values
    }
}
fn success(output: Output, expected: &str) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout, expected.as_bytes());
}
fn failure(output: Output, code: i32, expected: &str) {
    assert_eq!(output.status.code(), Some(code));
    assert!(output.stdout.is_empty());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), expected);
}

#[test]
fn password_setup_inspect_revoke_and_checked_reenable_survive_process_restarts() {
    let fixture = Fixture::new(true);
    success(
        run(
            &fixture.arguments("set-local-password", "0"),
            b"synthetic cli passphrase\r\n",
        ),
        "local password set: revision 1, enabled true\n",
    );
    success(
        run(&fixture.arguments("inspect-local-password", ""), b""),
        "local password credential: revision 1, enabled true\n",
    );
    success(
        run(&fixture.arguments("revoke-local-password", "1"), b""),
        "local password revoked: revision 2, enabled false\n",
    );
    success(
        run(&fixture.arguments("revoke-local-password", "2"), b""),
        "local password revoked: revision 2, enabled false\n",
    );
    failure(
        run(
            &fixture.arguments("set-local-password", "0"),
            b"synthetic new value",
        ),
        1,
        "local credential binding or revision conflicts\n",
    );
    success(
        run(
            &fixture.arguments("set-local-password", "2"),
            b"synthetic new value\n",
        ),
        "local password set: revision 3, enabled true\n",
    );
    assert_eq!(
        inspect_local_password(&fixture.root, PrincipalId(1))
            .unwrap()
            .unwrap()
            .revision,
        3
    );
}

#[test]
fn missing_prepared_database_is_never_created_by_credential_commands() {
    let fixture = Fixture::new(false);
    failure(
        run(
            &fixture.arguments("set-local-password", "0"),
            b"synthetic value\n",
        ),
        1,
        "local credential storage failed\n",
    );
    assert!(!fixture.root.join("state.sqlite3").exists());
    let _guard = StateAuthority::try_acquire(&fixture.root).unwrap();
}

#[test]
fn absent_credential_is_metadata_only_and_password_input_is_bounded() {
    let fixture = Fixture::new(true);
    success(
        run(&fixture.arguments("inspect-local-password", ""), b""),
        "local password credential: absent\n",
    );
    for input in [Vec::new(), vec![b'x'; 1027], b"first\nsecond\n".to_vec()] {
        failure(
            run(&fixture.arguments("set-local-password", "0"), &input),
            1,
            "local credential password input is invalid\n",
        );
        assert!(
            inspect_local_password(&fixture.root, PrincipalId(1))
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn grammar_and_canonical_numbers_fail_before_reading_or_creating_state() {
    let fixture = Fixture::new(false);
    for value in ["+1", "01", "-1", " 1"] {
        let mut arguments = fixture.arguments("set-local-password", "0");
        arguments[4] = value.into();
        let output = run(&arguments, b"sensitive password input");
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .starts_with("usage:")
        );
    }
    for value in [
        "0",
        "9223372036854775808",
        "340282366920938463463374607431768211456",
    ] {
        let mut arguments = fixture.arguments("set-local-password", "0");
        arguments[4] = value.into();
        failure(
            run(&arguments, b""),
            1,
            "local credential request is invalid\n",
        );
    }
    let mut arguments = fixture.arguments("set-local-password", "0");
    arguments.extend(["--password".into(), "never-print-this-argument".into()]);
    let output = run(&arguments, b"sensitive password input");
    assert_eq!(output.status.code(), Some(2));
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(!diagnostic.contains("never-print-this-argument"));
    assert!(!diagnostic.contains("sensitive password input"));
    assert!(!fixture.root.join("state.sqlite3").exists());
}

#[test]
fn invalid_login_or_revision_is_rejected_before_config_or_secret_loading() {
    let fixture = Fixture::new(false);
    let mut arguments = fixture.arguments("set-local-password", "0");
    arguments[2] = fixture.root.join("missing.json").into_os_string();
    arguments[6] = "invalid/name".into();
    failure(
        run(&arguments, b""),
        1,
        "local credential login name is invalid\n",
    );
    arguments[6] = "valid".into();
    arguments[8] = "9223372036854775807".into();
    failure(
        run(&arguments, b""),
        1,
        "local credential request is invalid\n",
    );
    let arguments = fixture.arguments("revoke-local-password", "0");
    failure(
        run(&arguments, b""),
        1,
        "local credential request is invalid\n",
    );
}

#[test]
fn active_root_ownership_denies_commands_without_echoing_sensitive_inputs() {
    let fixture = Fixture::new(true);
    let guard = StateAuthority::try_acquire(&fixture.root).unwrap();
    for (command, input) in [
        ("set-local-password", &b"synthetic private passphrase"[..]),
        ("inspect-local-password", &b""[..]),
    ] {
        failure(
            run(&fixture.arguments(command, "0"), input),
            1,
            "local credential operation unavailable; inspect current state\n",
        );
    }
    drop(guard);
    assert!(
        inspect_local_password(&fixture.root, PrincipalId(1))
            .unwrap()
            .is_none()
    );
}

#[test]
fn native_unicode_config_path_works_with_piped_secret_input() {
    let mut fixture = Fixture::new(true);
    let unicode = fixture.root.join("\u{914d}\u{7f6e}.json");
    std::fs::copy(&fixture.source, &unicode).unwrap();
    fixture.source = unicode;
    success(
        run(
            &fixture.arguments("set-local-password", "0"),
            b"synthetic unicode path password",
        ),
        "local password set: revision 1, enabled true\n",
    );
}

#[test]
fn nontext_login_and_numeric_arguments_fail_without_lossy_conversion() {
    #[cfg(unix)]
    let nontext = {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(vec![0xff])
    };
    #[cfg(windows)]
    let nontext = {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&[0xd800])
    };
    let fixture = Fixture::new(false);
    let mut arguments = fixture.arguments("set-local-password", "0");
    arguments[6] = nontext.clone();
    failure(
        run(&arguments, b""),
        1,
        "local credential login name is invalid\n",
    );
    arguments[6] = "valid".into();
    arguments[8] = nontext;
    let output = run(&arguments, b"");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .starts_with("usage:")
    );
}
