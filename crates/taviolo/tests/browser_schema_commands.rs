use std::{
    io::Read,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};
use wait_timeout::ChildExt;

fn read_bounded(reader: impl Read + Send + 'static, maximum: u64) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        reader.take(maximum + 1).read_to_end(&mut bytes).unwrap();
        bytes
    })
}
fn run(arguments: &[&str], directory: &Path) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
        .args(arguments)
        .current_dir(directory)
        // Leave the parent writer open: schema/help must not wait for stdin EOF.
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = read_bounded(child.stdout.take().unwrap(), 131072);
    let stderr = read_bounded(child.stderr.take().unwrap(), 16384);
    let result = child.wait_timeout(Duration::from_secs(20));
    let completed = matches!(result, Ok(Some(_)));
    if !completed {
        let _ = child.kill();
    }
    let status = child.wait().unwrap();
    drop(child.stdin.take());
    let stdout = stdout.join().unwrap();
    let stderr = stderr.join().unwrap();
    assert!(
        completed,
        "schema command must finish without stdin or a service"
    );
    assert!(
        stdout.len() <= 131072 && stderr.len() <= 16384,
        "bounded fixture output"
    );
    Output {
        status,
        stdout,
        stderr,
    }
}
fn owned_directory() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("operator.json"),
        b"owned unchanged sentinel",
    )
    .unwrap();
    directory
}
fn unchanged(directory: &Path) {
    assert_eq!(std::fs::read_dir(directory).unwrap().count(), 1);
    assert_eq!(
        std::fs::read(directory.join("operator.json")).unwrap(),
        b"owned unchanged sentinel"
    );
}
fn reviewed(name: &str) -> Vec<u8> {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/openapi")
            .join(name),
    )
    .unwrap()
    .replace("\r\n", "\n")
    .into_bytes()
}
fn success(output: Output, expected: &[u8]) {
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert!(
        output.stdout == expected,
        "standalone output must match the reviewed schema bytes"
    );
}

#[test]
fn session_schema_command_is_exact_and_state_free_with_stdin_left_open() {
    let directory = owned_directory();
    success(
        run(
            &["export-browser-schema-v1", "--composition", "session"],
            directory.path(),
        ),
        &reviewed("v1-browser-session.json"),
    );
    unchanged(directory.path());
}

#[test]
fn queue_schema_command_is_exact_and_repeatable_without_native_configuration() {
    let directory = owned_directory();
    let expected = reviewed("v1-browser-http-queue.json");
    for _ in 0..2 {
        success(
            run(
                &["export-browser-schema-v1", "--composition", "http-queue"],
                directory.path(),
            ),
            &expected,
        );
    }
    unchanged(directory.path());
}

#[test]
fn control_schema_command_describes_only_the_explicit_additional_operation() {
    let directory = owned_directory();
    let output = run(
        &[
            "export-browser-schema-v1",
            "--composition",
            "http-queue-control",
        ],
        directory.path(),
    );
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let cancel = &document["paths"]["/api/v1/libraries/{library}/http-jobs/{job}/cancel"]["post"];
    assert_eq!(cancel["operationId"], "cancelHttpJob");
    assert!(cancel.get("requestBody").is_none());
    assert_eq!(
        cancel["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/HttpJobObservation"
    );
    let read_only: serde_json::Value =
        serde_json::from_slice(&reviewed("v1-browser-http-queue.json")).unwrap();
    for (path, operation) in read_only["paths"].as_object().unwrap() {
        assert_eq!(&document["paths"][path], operation);
    }
    unchanged(directory.path());
}

#[test]
fn admission_schema_command_is_exact_and_state_free_with_stdin_left_open() {
    let directory = owned_directory();
    let output = run(
        &[
            "export-browser-schema-v1",
            "--composition",
            "http-queue-admission",
        ],
        directory.path(),
    );
    assert!(
        output.status.success(),
        "explicit admission export must exist"
    );
    success(output, &reviewed("v1-browser-http-queue-admission.json"));
    unchanged(directory.path());
}

#[test]
fn schema_composition_is_explicit_and_invalid_syntax_emits_no_document() {
    let directory = owned_directory();
    for arguments in [
        vec!["export-browser-schema-v1"],
        vec!["export-browser-schema-v1", "--composition"],
        vec!["export-browser-schema-v1", "--mode", "session"],
        vec!["export-browser-schema-v1", "--composition", "unknown"],
        vec![
            "export-browser-schema-v1",
            "--composition",
            "session",
            "--composition",
            "http-queue",
        ],
        vec![
            "export-browser-schema-v1",
            "--composition",
            "session",
            "--config",
            "owned-sentinel-config",
        ],
    ] {
        let output = run(&arguments, directory.path());
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .starts_with("usage:")
        );
    }
    unchanged(directory.path());
}

#[test]
fn help_lists_the_state_free_schema_command_without_loading_configuration() {
    let directory = owned_directory();
    let output = run(&["--help"], directory.path());
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert!(String::from_utf8(output.stdout).unwrap().contains(
            "export-browser-schema-v1 --composition <session|http-queue|http-queue-control|http-queue-admission>"
    ));
    unchanged(directory.path());
}
