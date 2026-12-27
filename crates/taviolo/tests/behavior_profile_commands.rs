use std::{
    process::{Command, Output, Stdio},
    time::Duration,
};
use taviolo_runtime::persistence::{
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{ProfileKey, revise_local_profile},
};
use wait_timeout::ChildExt;

fn success(output: Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(0),
        "behavior profile command must succeed"
    );
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}
fn call(path: &std::path::Path, library: u128, command: &str, tail: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
        .arg(command)
        .arg("--config")
        .arg(path)
        .arg("--library")
        .arg(library.to_string())
        .args(tail)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
        panic!("profile CLI fixture deadline");
    }
    child.wait_with_output().unwrap()
}

// Ignored exact-parent references, implicit latest resolution or wrong
// target replay/head ordering breaks this real native user workflow.
#[test]
fn inherited_child_pins_the_parent_revision_and_replays_after_later_edits() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("state");
    std::fs::create_dir(&root).unwrap();
    let scope =
        provision_local_scope(&root, &ProvisioningKey::parse("behavior-cli").unwrap()).unwrap();
    let config = directory.path().join("operator.json");
    std::fs::write(
        &config,
        serde_json::to_vec(
            &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":8}),
        )
        .unwrap(),
    )
    .unwrap();
    let parent = ProfileKey::parse("parent").unwrap();
    revise_local_profile(&root, scope.library, &parent, 0, 5).unwrap();
    let save = [
        "--profile-key",
        "child",
        "--expected-revision",
        "0",
        "--parallelism",
        "inherit",
        "--parent-profile",
        "parent",
        "--parent-revision",
        "1",
    ];
    let saved = success(call(
        &config,
        scope.library.0,
        "revise-behavior-profile",
        &save,
    ));
    assert_eq!(
        saved,
        "behavior profile: schema 2, revision 1, parallelism inherited, parent revision 1\n"
    );
    revise_local_profile(&root, scope.library, &parent, 1, 7).unwrap();
    let read = ["--profile-key", "child", "--revision", "1"];
    assert_eq!(
        success(call(
            &config,
            scope.library.0,
            "explain-behavior-profile",
            &read
        )),
        "behavior profile explained: schema 2, revision 1, parallelism 5, source ProfileRevision, hops 2, ceiling 8\n"
    );
    success(call(
        &config,
        scope.library.0,
        "revise-behavior-profile",
        &[
            "--profile-key",
            "child",
            "--expected-revision",
            "1",
            "--parallelism",
            "3",
        ],
    ));
    assert_eq!(
        success(call(
            &config,
            scope.library.0,
            "revise-behavior-profile",
            &save
        )),
        saved
    );
    assert_eq!(
        success(call(
            &config,
            scope.library.0,
            "explain-behavior-profile",
            &read
        )),
        "behavior profile explained: schema 2, revision 1, parallelism 5, source ProfileRevision, hops 2, ceiling 8\n"
    );
}

#[test]
fn explanation_uses_the_current_bootstrap_ceiling_and_preserves_the_desired_receipt() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("state");
    std::fs::create_dir(&root).unwrap();
    let scope =
        provision_local_scope(&root, &ProvisioningKey::parse("ceiling-cli").unwrap()).unwrap();
    let config = directory.path().join("operator.json");
    let configure = |ceiling: u16| {
        std::fs::write(&config,serde_json::to_vec(&serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":ceiling})).unwrap()).unwrap()
    };
    configure(8);
    revise_local_profile(
        &root,
        scope.library,
        &ProfileKey::parse("parent").unwrap(),
        0,
        5,
    )
    .unwrap();
    let save = [
        "--profile-key",
        "child",
        "--expected-revision",
        "0",
        "--parallelism",
        "inherit",
        "--parent-profile",
        "parent",
        "--parent-revision",
        "1",
    ];
    let saved = success(call(
        &config,
        scope.library.0,
        "revise-behavior-profile",
        &save,
    ));
    configure(4);
    let denied = call(
        &config,
        scope.library.0,
        "explain-behavior-profile",
        &["--profile-key", "child", "--revision", "1"],
    );
    assert_eq!(denied.status.code(), Some(1));
    assert!(denied.stdout.is_empty());
    assert_eq!(
        String::from_utf8(denied.stderr).unwrap(),
        "local profile parallelism policy failed\n"
    );
    assert_eq!(
        success(call(
            &config,
            scope.library.0,
            "explain-behavior-profile",
            &[
                "--profile-key",
                "child",
                "--revision",
                "1",
                "--parallelism",
                "3"
            ]
        )),
        "behavior profile explained: schema 2, revision 1, parallelism 3, source OperationOverride, hops 2, ceiling 4\n"
    );
    assert_eq!(
        success(call(
            &config,
            scope.library.0,
            "revise-behavior-profile",
            &save
        )),
        saved
    );
    success(call(
        &config,
        scope.library.0,
        "revise-behavior-profile",
        &[
            "--profile-key",
            "defaults",
            "--expected-revision",
            "0",
            "--parallelism",
            "inherit",
        ],
    ));
    assert_eq!(
        success(call(
            &config,
            scope.library.0,
            "explain-behavior-profile",
            &["--profile-key", "defaults", "--revision", "1"]
        )),
        "behavior profile explained: schema 2, revision 1, parallelism 1, source Default, hops 1, ceiling 4\n"
    );
    configure(8);
    assert_eq!(
        success(call(
            &config,
            scope.library.0,
            "explain-behavior-profile",
            &["--profile-key", "parent", "--revision", "1"]
        )),
        "behavior profile explained: schema 1, revision 1, parallelism 5, source ProfileRevision, hops 1, ceiling 8\n"
    );
}
