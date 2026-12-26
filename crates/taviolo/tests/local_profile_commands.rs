use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;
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

fn run(arguments: &[OsString], cwd: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_taviolo"));
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut running = Running(Some(command.spawn().unwrap()));
    running
        .0
        .as_mut()
        .unwrap()
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .expect("profile command exceeded its process deadline");
    running.0.take().unwrap().wait_with_output().unwrap()
}

struct Fixture {
    directory: tempfile::TempDir,
    root: PathBuf,
    source: PathBuf,
}

impl Fixture {
    fn new(create_root: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("sensitive-state");
        let source = directory.path().join("operator.json");
        if create_root {
            std::fs::create_dir(&root).unwrap();
        }
        let fixture = Self {
            directory,
            root,
            source,
        };
        fixture.ceiling(4);
        fixture
    }

    fn ceiling(&self, ceiling: u16) {
        std::fs::write(&self.source, serde_json::to_vec(&serde_json::json!({ "schema_version": 1, "state_root": self.root, "max_parallelism": ceiling })).unwrap()).unwrap();
    }

    fn provision(&self) {
        let scope =
            provision_local_scope(&self.root, &ProvisioningKey::parse("first").unwrap()).unwrap();
        assert_eq!(scope.library.0, 1);
    }

    fn arguments(&self, command: &str, revision: &str, parallelism: Option<&str>) -> Vec<OsString> {
        let mut arguments = vec![
            OsString::from(command),
            OsString::from("--config"),
            self.source.clone().into_os_string(),
            OsString::from("--library"),
            OsString::from("1"),
            OsString::from("--profile-key"),
            OsString::from("sensitive-profile"),
            OsString::from(if command == "revise-local-profile" {
                "--expected-revision"
            } else {
                "--revision"
            }),
            OsString::from(revision),
        ];
        if let Some(parallelism) = parallelism {
            arguments.extend([OsString::from("--parallelism"), OsString::from(parallelism)]);
        }
        arguments
    }

    fn revise(&self, expected: &str, parallelism: &str) -> Output {
        run(
            &self.arguments("revise-local-profile", expected, Some(parallelism)),
            None,
        )
    }

    fn explain(&self, revision: &str, parallelism: Option<&str>) -> Output {
        run(
            &self.arguments("explain-local-profile", revision, parallelism),
            None,
        )
    }
}

fn success(output: Output, message: &str) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), message);
}

fn failure(output: Output, message: &str) {
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), message);
}

#[test]
fn help_lists_the_actual_revision_and_explanation_grammars() {
    let output = run(&[OsString::from("--help")], None);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("revise-local-profile --config <path> --library <id> --profile-key <key> --expected-revision <n> --parallelism <n>"));
    assert!(text.contains(
        "explain-local-profile --config <path> --library <id> --profile-key <key> --revision <n>"
    ));
    assert!(output.stderr.is_empty());
}

#[test]
fn actual_restart_retries_return_the_addressed_snapshot_after_later_edits() {
    let fixture = Fixture::new(true);
    fixture.provision();
    success(
        fixture.revise("0", "3"),
        "local profile revised: revision 1, parallelism 3\n",
    );
    success(
        fixture.revise("1", "5"),
        "local profile revised: revision 2, parallelism 5\n",
    );
    success(
        fixture.revise("0", "3"),
        "local profile revised: revision 1, parallelism 3\n",
    );
    success(
        fixture.explain("1", None),
        "local profile explained: revision 1, stored 3, effective 3, source stored-revision, ceiling 4\n",
    );
}

#[test]
fn conflicting_payloads_gaps_and_missing_exact_selections_fail_safely() {
    let fixture = Fixture::new(true);
    fixture.provision();
    success(
        fixture.revise("0", "3"),
        "local profile revised: revision 1, parallelism 3\n",
    );
    for output in [fixture.revise("0", "4"), fixture.revise("3", "3")] {
        failure(
            output,
            "local profile revision conflicts with stored history\n",
        );
    }
    failure(
        fixture.explain("2", None),
        "local profile library or revision was not found\n",
    );
    let mut unknown = fixture.arguments("revise-local-profile", "0", Some("3"));
    unknown[4] = OsString::from("999");
    failure(
        run(&unknown, None),
        "local profile library or revision was not found\n",
    );
}

#[test]
fn library_and_key_case_select_independent_chains_in_the_actual_binary() {
    let fixture = Fixture::new(true);
    fixture.provision();
    let second =
        provision_local_scope(&fixture.root, &ProvisioningKey::parse("second").unwrap()).unwrap();
    assert_eq!(second.library.0, 2);
    for (library, key, parallelism) in [
        ("1", "normal", "1"),
        ("2", "normal", "2"),
        ("1", "Normal", "3"),
    ] {
        let mut arguments = fixture.arguments("revise-local-profile", "0", Some(parallelism));
        arguments[4] = OsString::from(library);
        arguments[6] = OsString::from(key);
        success(
            run(&arguments, None),
            &format!("local profile revised: revision 1, parallelism {parallelism}\n"),
        );
    }
    for (library, key, parallelism) in [
        ("1", "normal", "1"),
        ("2", "normal", "2"),
        ("1", "Normal", "3"),
    ] {
        let mut arguments = fixture.arguments("explain-local-profile", "1", None);
        arguments[4] = OsString::from(library);
        arguments[6] = OsString::from(key);
        success(
            run(&arguments, None),
            &format!(
                "local profile explained: revision 1, stored {parallelism}, effective {parallelism}, source stored-revision, ceiling 4\n"
            ),
        );
    }
}

#[test]
fn current_configuration_ceiling_and_explicit_replacement_do_not_rewrite_history() {
    let fixture = Fixture::new(true);
    fixture.provision();
    success(
        fixture.revise("0", "6"),
        "local profile revised: revision 1, parallelism 6\n",
    );
    failure(
        fixture.explain("1", None),
        "local profile parallelism policy failed\n",
    );
    success(
        fixture.explain("1", Some("2")),
        "local profile explained: revision 1, stored 6, effective 2, source explicit-override, ceiling 4\n",
    );
    failure(
        fixture.explain("1", Some("5")),
        "local profile parallelism policy failed\n",
    );
    fixture.ceiling(8);
    success(
        fixture.explain("1", None),
        "local profile explained: revision 1, stored 6, effective 6, source stored-revision, ceiling 8\n",
    );
}

#[test]
fn malformed_grammar_and_noncanonical_decimals_fail_before_loading_or_state() {
    let fixture = Fixture::new(false);
    std::fs::write(&fixture.source, b"sensitive invalid config").unwrap();
    let mut cases = vec![
        vec![OsString::from("revise-local-profile")],
        fixture.arguments("revise-local-profile", "0", None),
    ];
    for (index, value) in [
        (1, "--wrong"),
        (3, "--wrong"),
        (5, "--wrong"),
        (7, "--revision"),
        (9, "--wrong"),
        (4, "01"),
        (4, "+1"),
        (8, "-1"),
        (8, " 0"),
        (8, "00"),
        (10, "3.0"),
        (10, "\u{0663}"),
    ] {
        let mut arguments = fixture.arguments("revise-local-profile", "0", Some("3"));
        arguments[index] = OsString::from(value);
        cases.push(arguments);
    }
    let mut extra = fixture.arguments("explain-local-profile", "1", None);
    extra.push(OsString::from("sensitive-extra"));
    cases.push(extra);
    for arguments in cases {
        let output = run(&arguments, None);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.starts_with("usage:\n"));
        assert!(!text.contains("sensitive"));
    }
    assert!(!fixture.root.exists());
}

#[test]
fn canonical_but_invalid_ranges_and_keys_fail_before_configuration_loading() {
    let fixture = Fixture::new(false);
    std::fs::write(&fixture.source, b"sensitive invalid config").unwrap();
    for (index, value) in [
        (4, "0"),
        (4, "9223372036854775808"),
        (4, "99999999999999999999999999999999999999999"),
        (8, "9223372036854775807"),
        (8, "18446744073709551616"),
        (10, "0"),
        (10, "65536"),
    ] {
        let mut arguments = fixture.arguments("revise-local-profile", "0", Some("3"));
        arguments[index] = OsString::from(value);
        failure(run(&arguments, None), "local profile request is invalid\n");
    }
    failure(
        fixture.explain("0", None),
        "local profile request is invalid\n",
    );
    for value in ["", "a/b", "caf\u{e9}", &"a".repeat(65)] {
        let mut arguments = fixture.arguments("revise-local-profile", "0", Some("3"));
        arguments[6] = OsString::from(value);
        failure(run(&arguments, None), "local profile key is invalid\n");
    }
    assert!(!fixture.root.exists());
}

#[test]
fn owned_missing_and_unprepared_roots_have_no_creation_fallback() {
    let fixture = Fixture::new(true);
    {
        let _owner = StateAuthority::try_acquire(&fixture.root).unwrap();
        failure(fixture.revise("0", "3"), "local profile ownership failed\n");
        failure(
            fixture.explain("1", None),
            "local profile ownership failed\n",
        );
    }
    failure(fixture.revise("0", "3"), "local profile storage failed\n");
    failure(fixture.explain("1", None), "local profile storage failed\n");
    assert!(!fixture.root.join("state.sqlite3").exists());
    let missing = Fixture::new(false);
    failure(missing.revise("0", "3"), "local profile ownership failed\n");
    assert!(!missing.root.exists());
}

#[test]
fn native_relative_unicode_configuration_path_is_preserved() {
    let fixture = Fixture::new(true);
    fixture.provision();
    let relative = OsStr::new("op\u{e9}rateur-\u{6771}.json");
    std::fs::copy(&fixture.source, fixture.directory.path().join(relative)).unwrap();
    let mut arguments = fixture.arguments("revise-local-profile", "0", Some("3"));
    arguments[2] = relative.to_os_string();
    success(
        run(&arguments, Some(fixture.directory.path())),
        "local profile revised: revision 1, parallelism 3\n",
    );
}

#[test]
fn failed_real_open_is_safe_and_process_exit_releases_retained_ownership() {
    let fixture = Fixture::new(true);
    std::fs::write(
        fixture.root.join("state.sqlite3"),
        b"sensitive not a database",
    )
    .unwrap();
    failure(
        fixture.revise("0", "3"),
        "local profile shutdown unconfirmed; process restart required\n",
    );
    let _owner = StateAuthority::try_acquire(&fixture.root).unwrap();
    assert_eq!(
        std::fs::read(fixture.root.join("state.sqlite3")).unwrap(),
        b"sensitive not a database"
    );
}

fn reject_native_values(value: OsString) {
    let fixture = Fixture::new(false);
    let mut arguments = fixture.arguments("revise-local-profile", "0", Some("3"));
    arguments[6] = value.clone();
    failure(run(&arguments, None), "local profile key is invalid\n");
    arguments[6] = OsString::from("normal");
    arguments[4] = value;
    let output = run(&arguments, None);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(!fixture.root.exists());
}

#[cfg(windows)]
#[test]
fn unpaired_utf16_profile_and_numeric_arguments_are_not_converted_lossily() {
    use std::os::windows::ffi::OsStringExt;
    reject_native_values(OsString::from_wide(&[0xD800]));
}

#[cfg(unix)]
#[test]
fn non_utf8_profile_and_numeric_arguments_are_not_converted_lossily() {
    use std::os::unix::ffi::OsStringExt;
    reject_native_values(OsString::from_vec(vec![0xff]));
}
