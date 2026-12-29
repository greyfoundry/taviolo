use std::{
    ffi::OsString,
    io::{Read, Write},
    net::TcpListener,
    process::{Child, Command, Output, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

const BYTES: &[u8] = b"native CLI fixture bytes";
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reply {
    Success,
    Hold,
    RateLimited,
    Truncated,
    TruncatedThenSuccess,
}
struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    requests: Arc<AtomicUsize>,
    release: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Server {
    fn new(reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&stop);
        let requests = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&requests);
        let release = Arc::new(AtomicBool::new(false));
        let released = Arc::clone(&release);
        let thread = std::thread::spawn(move || {
            while !done.load(Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => panic!("fixture accept: {error}"),
                };
                // Windows can inherit nonblocking mode from the listener.
                // This fixture uses blocking reads with explicit deadlines.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut input = Vec::new();
                loop {
                    let mut byte = [0];
                    match stream.read(&mut byte) {
                        Ok(1) => input.push(byte[0]),
                        _ => break,
                    }
                    if input.ends_with(b"\r\n\r\n") || input.len() >= 16384 {
                        break;
                    }
                }
                if !input.ends_with(b"\r\n\r\n") {
                    continue;
                }
                let previous = count.fetch_add(1, Ordering::AcqRel);
                let reply = if reply == Reply::TruncatedThenSuccess && previous > 0 {
                    Reply::Success
                } else {
                    reply
                };
                match reply {
                    Reply::Success => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            BYTES.len()
                        );
                        let _ = stream.write_all(BYTES);
                    }
                    Reply::RateLimited => {
                        let _=stream.write_all(b"HTTP/1.1 429 Fixture\r\nContent-Length: 0\r\nRetry-After: 120\r\nConnection: close\r\n\r\n");
                    }
                    Reply::Truncated | Reply::TruncatedThenSuccess => {
                        let _=stream.write_all(b"HTTP/1.1 200 Fixture\r\nContent-Length: 100\r\nConnection: close\r\n\r\npartial");
                        while !done.load(Ordering::Acquire) && !released.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                    Reply::Hold => {
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 Fixture\r\nContent-Length: 100\r\n\r\npartial",
                        );
                        stream
                            .set_read_timeout(Some(Duration::from_millis(50)))
                            .unwrap();
                        while !done.load(Ordering::Acquire) {
                            let mut byte = [0];
                            match stream.read(&mut byte) {
                                Ok(0) => break,
                                Ok(_) => {}
                                Err(error)
                                    if matches!(
                                        error.kind(),
                                        std::io::ErrorKind::WouldBlock
                                            | std::io::ErrorKind::TimedOut
                                    ) => {}
                                Err(_) => break,
                            }
                        }
                    }
                }
            }
        });
        Self {
            port,
            stop,
            requests,
            release,
            thread: Some(thread),
        }
    }
    fn origin(&self) -> String {
        format!("http://content.test:{}", self.port)
    }
    fn uri(&self) -> Vec<u8> {
        format!(
            "{}/file?credential=synthetic-private-query\n",
            self.origin()
        )
        .into_bytes()
    }
    fn count(&self) -> usize {
        self.requests.load(Ordering::Acquire)
    }
    fn release(&self) {
        self.release.store(true, Ordering::Release);
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}
struct OwnedChild(Option<Child>);
impl OwnedChild {
    fn finish(mut self) -> Output {
        let child = self.0.as_mut().unwrap();
        assert!(
            child
                .wait_timeout(Duration::from_secs(20))
                .unwrap()
                .is_some(),
            "native command deadline"
        );
        self.0.take().unwrap().wait_with_output().unwrap()
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
fn start(args: &[OsString], input: &[u8]) -> OwnedChild {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let command = args
        .first()
        .and_then(|v| v.to_str())
        .filter(|value| {
            matches!(
                *value,
                "prepare-state"
                    | "provision-local-scope"
                    | "grant-local-download"
                    | "revoke-local-download"
                    | "fetch-http"
                    | "inspect-http"
                    | "verify-asset"
                    | "read-asset"
                    | "recover-http-partials"
                    | "retry-http-partials"
                    | "recover-prepared-assets"
                    | "list-retained-partials"
                    | "cleanup-retained-partial"
                    | "list-source-cooldowns"
                    | "clear-source-cooldown"
            )
        })
        .unwrap_or("unrecognized");
    eprintln!(
        "native fixture {}: {} pid={}",
        std::thread::current().name().unwrap_or("unnamed"),
        command,
        child.id()
    );
    child.stdin.take().unwrap().write_all(input).unwrap();
    OwnedChild(Some(child))
}
fn call(args: &[OsString], input: &[u8]) -> Output {
    start(args, input).finish()
}
fn ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
struct Setup {
    directory: tempfile::TempDir,
    config: std::path::PathBuf,
    root: std::path::PathBuf,
}
impl Setup {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let config = directory.path().join("operator.json");
        std::fs::write(
            &config,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":2}),
            )
            .unwrap(),
        )
        .unwrap();
        let setup = Self {
            directory,
            config,
            root,
        };
        ok(call(&setup.args("prepare-state", &[]), b""));
        ok(call(
            &setup.args("provision-local-scope", &["--request-key", "content"]),
            b"",
        ));
        setup
    }
    fn args(&self, command: &str, extra: &[&str]) -> Vec<OsString> {
        let mut args = vec![
            command.into(),
            "--config".into(),
            self.config.as_os_str().to_owned(),
        ];
        args.extend(extra.iter().map(OsString::from));
        args
    }
    fn scoped(&self, command: &str, extra: &[&str]) -> Vec<OsString> {
        let mut args = self.args(command, &["--principal", "1", "--library", "1"]);
        args.extend(extra.iter().map(OsString::from));
        args
    }
    fn grant(&self) {
        ok(call(&self.scoped("grant-local-download", &[]), b""));
    }
    fn fetch(&self, key: &str, server: &Server) -> Vec<OsString> {
        self.scoped(
            "fetch-http",
            &[
                "--request-key",
                key,
                "--max-bytes",
                "256",
                "--max-temp-bytes",
                "1024",
                "--pin-origin",
                &server.origin(),
                "--pin-address",
                "127.0.0.1",
            ],
        )
    }
    fn partial(&self) -> bool {
        std::fs::read_dir(self.root.join("content-v1/staging")).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| std::fs::read(entry.path()).is_ok_and(|bytes| bytes == b"partial"))
        })
    }
}
fn wait_for(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "native fixture deadline");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn retire_cli_prefix(setup: &Setup, key: &str) -> String {
    let prefix_count = || {
        std::fs::read_dir(setup.root.join("content-v1/staging"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| std::fs::read(entry.path()).is_ok_and(|b| b == b"partial"))
                    .count()
            })
            .unwrap_or(0)
    };
    let before = prefix_count();
    let server = Server::new(Reply::Truncated);
    let child = start(&setup.fetch(key, &server), &server.uri());
    wait_for(|| server.count() == 1 && prefix_count() == before + 1);
    server.release();
    assert!(!child.finish().status.success());
    ok(call(
        &setup.args(
            "recover-http-partials",
            &["--after-job", "0", "--limit", "8"],
        ),
        b"",
    ));
    ok(call(
        &setup.args(
            "list-retained-partials",
            &["--after-stage", "0", "--limit", "8"],
        ),
        b"",
    ))
}
fn stage_ids(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("retired stage: "))
        .map(|line| line.split(',').next().unwrap().to_owned())
        .collect()
}

fn source_cooldown_id(output: &str) -> String {
    output
        .lines()
        .find_map(|line| line.strip_prefix("source cooldown: "))
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .to_owned()
}

#[test]
fn cli_source_cooldown_blocks_new_work_until_checked_clear_without_touching_existing_attempts() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::RateLimited);
    assert!(
        !call(&setup.fetch("limited", &server), &server.uri())
            .status
            .success()
    );
    assert_eq!(server.count(), 1);
    let list = setup.args(
        "list-source-cooldowns",
        &["--after-cooldown", "0", "--limit", "1"],
    );
    let metadata = ok(call(&list, b""));
    let id = source_cooldown_id(&metadata);
    assert!(metadata.contains("scope Host, revision 1"));
    assert!(metadata.contains("status 429"));
    assert!(!metadata.contains("synthetic-private-query"));
    assert!(
        !call(&setup.fetch("deferred", &server), &server.uri())
            .status
            .success()
    );
    assert_eq!(server.count(), 1);
    let current = ok(call(&setup.scoped("inspect-http", &["--job", "2"]), b""));
    assert!(current.contains("Ready"));
    assert!(current.contains("attempts 0"));
    let files = std::fs::read_dir(setup.root.join("content-v1/staging"))
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 1);
    let clear = setup.args(
        "clear-source-cooldown",
        &["--cooldown", &id, "--expected-revision", "1"],
    );
    let cleared = ok(call(&clear, b""));
    assert!(cleared.contains("revision 2"));
    assert!(!call(&clear, b"").status.success());
    let metadata = ok(call(&list, b""));
    assert!(metadata.contains("revision 2"));
    assert!(metadata.contains("not-before 0"));
    assert_eq!(
        ok(call(&setup.scoped("inspect-http", &["--job", "2"]), b"")),
        current
    );
    for (path, bytes) in files {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    assert_eq!(server.count(), 1);
}

#[test]
fn cli_source_clear_lost_output_leaves_an_inspectable_revision_without_recreating_a_lost_key() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::RateLimited);
    assert!(
        !call(&setup.fetch("limited", &server), &server.uri())
            .status
            .success()
    );
    let list = setup.args(
        "list-source-cooldowns",
        &["--after-cooldown", "0", "--limit", "1"],
    );
    let id = source_cooldown_id(&ok(call(&list, b"")));
    ok(call(&setup.scoped("revoke-local-download", &[]), b""));
    std::fs::remove_file(setup.root.join("acquisition.key")).unwrap();
    let clear = setup.args(
        "clear-source-cooldown",
        &["--cooldown", &id, "--expected-revision", "1"],
    );
    eprintln!("native fixture: clear-source-cooldown with closed stdout");
    let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
        .args(&clear)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let failed = OwnedChild(Some(child)).finish();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("inspect current revision"));
    let metadata = ok(call(&list, b""));
    assert!(metadata.contains("revision 2"));
    assert!(metadata.contains("not-before 0"));
    assert!(!call(&clear, b"").status.success());
    assert!(!setup.root.join("acquisition.key").exists());
    assert_eq!(server.count(), 1);
}

#[test]
fn cli_cleanup_selects_later_partial_and_preserves_an_earlier_partial_and_asset() {
    let setup = Setup::new();
    setup.grant();
    let first = retire_cli_prefix(&setup, "first");
    let first_id = stage_ids(&first)[0].clone();
    killed_prepared(&setup, "asset", "published");
    let completed = std::fs::read_dir(setup.root.join("content-v1/staging"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| std::fs::read(entry.path()).is_ok_and(|b| b == BYTES))
        .unwrap()
        .path();
    let completed_id = completed.file_stem().unwrap().to_str().unwrap().to_owned();
    ok(call(
        &setup.args(
            "recover-prepared-assets",
            &["--after-job", "0", "--limit", "8"],
        ),
        b"",
    ));
    let second = retire_cli_prefix(&setup, "second");
    let ids = stage_ids(&second);
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], first_id);
    let later = &ids[1];
    let page = ok(call(
        &setup.args(
            "list-retained-partials",
            &["--after-stage", &first_id, "--limit", "1"],
        ),
        b"",
    ));
    assert_eq!(stage_ids(&page), vec![later.clone()]);
    let first_path = setup
        .root
        .join("content-v1/staging")
        .join(format!("{first_id}.part"));
    let later_path = setup
        .root
        .join("content-v1/staging")
        .join(format!("{later}.part"));
    let args = setup.args("cleanup-retained-partial", &["--stage", later]);
    let cleaned = ok(call(&args, b""));
    assert!(cleaned.contains("namespace cleanup confirmed"));
    assert!(!later_path.exists());
    assert_eq!(std::fs::read(&first_path).unwrap(), b"partial");
    assert_eq!(ok(call(&args, b"")), cleaned);
    let metadata = ok(call(
        &setup.args(
            "list-retained-partials",
            &["--after-stage", "0", "--limit", "8"],
        ),
        b"",
    ));
    let first_line = metadata
        .lines()
        .find(|line| line.starts_with(&format!("retired stage: {first_id},")))
        .unwrap();
    let second_line = metadata
        .lines()
        .find(|line| line.starts_with(&format!("retired stage: {later},")))
        .unwrap();
    assert!(first_line.contains("retained 256, cleanup Unrequested"));
    assert!(second_line.contains("retained 0, cleanup Confirmed"));
    let bytes = call(&setup.scoped("read-asset", &["--asset", "1"]), b"");
    assert!(bytes.status.success());
    assert_eq!(bytes.stdout, BYTES);
    assert!(
        !call(
            &setup.args("cleanup-retained-partial", &["--stage", &completed_id]),
            b""
        )
        .status
        .success()
    );
    let still_valid = call(&setup.scoped("read-asset", &["--asset", "1"]), b"");
    assert!(still_valid.status.success());
    assert_eq!(still_valid.stdout, BYTES);
}

#[test]
fn cli_cleanup_preserves_pending_charge_then_replays_after_lost_output() {
    let setup = Setup::new();
    setup.grant();
    let listing = retire_cli_prefix(&setup, "pending");
    let id = stage_ids(&listing)[0].clone();
    let path = setup
        .root
        .join("content-v1/staging")
        .join(format!("{id}.part"));
    let permissions = std::fs::metadata(&path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&path, readonly).unwrap();
    let args = setup.args("cleanup-retained-partial", &["--stage", &id]);
    let failed = call(&args, b"");
    assert!(!failed.status.success());
    assert!(!String::from_utf8_lossy(&failed.stderr).contains(&setup.root.display().to_string()));
    let pending = ok(call(
        &setup.args(
            "list-retained-partials",
            &["--after-stage", "0", "--limit", "1"],
        ),
        b"",
    ));
    assert!(pending.contains("retained 256, cleanup Pending"));
    assert_eq!(std::fs::read(&path).unwrap(), b"partial");
    std::fs::set_permissions(&path, permissions).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    assert!(!OwnedChild(Some(child)).finish().status.success());
    assert!(!path.exists());
    let confirmed = ok(call(
        &setup.args(
            "list-retained-partials",
            &["--after-stage", "0", "--limit", "1"],
        ),
        b"",
    ));
    assert!(confirmed.contains("retained 0, cleanup Confirmed"));
    assert!(ok(call(&args, b"")).contains("namespace cleanup confirmed"));
    std::fs::write(&path, b"reappeared, do not delete").unwrap();
    assert!(!call(&args, b"").status.success());
    assert_eq!(std::fs::read(&path).unwrap(), b"reappeared, do not delete");
}

#[test]
fn cli_cleanup_is_root_bound_and_works_without_source_keys_or_user_grants() {
    let setup = Setup::new();
    setup.grant();
    let listing = retire_cli_prefix(&setup, "keyless");
    let id = stage_ids(&listing)[0].clone();
    let path = setup
        .root
        .join("content-v1/staging")
        .join(format!("{id}.part"));
    let foreign = Setup::new();
    for rejected in [&id, "00000000000000000000000000000001"] {
        for arguments in [
            foreign.args("cleanup-retained-partial", &["--stage", rejected]),
            foreign.args(
                "list-retained-partials",
                &["--after-stage", rejected, "--limit", "1"],
            ),
        ] {
            assert!(!call(&arguments, b"").status.success());
            assert_eq!(std::fs::read(&path).unwrap(), b"partial");
        }
    }
    ok(call(&setup.scoped("revoke-local-download", &[]), b""));
    std::fs::remove_file(setup.root.join("acquisition.key")).unwrap();
    let keyless = ok(call(
        &setup.args(
            "list-retained-partials",
            &["--after-stage", "0", "--limit", "1"],
        ),
        b"",
    ));
    assert_eq!(stage_ids(&keyless), vec![id.clone()]);
    assert!(keyless.contains("retained 256, cleanup Unrequested"));
    ok(call(
        &setup.args("cleanup-retained-partial", &["--stage", &id]),
        b"",
    ));
    assert!(!path.exists());
    let confirmed = ok(call(
        &setup.args(
            "list-retained-partials",
            &["--after-stage", "0", "--limit", "1"],
        ),
        b"",
    ));
    assert!(confirmed.contains("retained 0, cleanup Confirmed"));
    assert!(!setup.root.join("acquisition.key").exists());
}

#[test]
#[ignore = "owned native recovery fixture, explicitly invoked and killed by parent"]
fn native_recovery_fixture_child() {
    use std::num::{NonZeroU16, NonZeroU32};
    use taviolo_runtime::{
        content::LocalContent,
        credentials::PrincipalId,
        persistence::{
            acquisitions::{
                AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
            },
            local_profiles::LibraryId,
            store::StoreOwner,
        },
    };
    let root = std::env::var_os("TAVIOLO_RECOVERY_TEST_ROOT").unwrap();
    let key = std::env::var("TAVIOLO_RECOVERY_TEST_KEY").unwrap();
    let mode = std::env::var("TAVIOLO_RECOVERY_TEST_MODE").unwrap();
    let ready = std::env::var_os("TAVIOLO_RECOVERY_TEST_READY").unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let owner =
        StoreOwner::open(std::path::Path::new(&root), NonZeroU16::new(16).unwrap()).unwrap();
    let claim = runtime.block_on(async {
        let client = owner.client();
        client
            .admit_http_acquisition(
                PrincipalId(1),
                LibraryId(1),
                true,
                &AcquisitionKey::parse(&key).unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/recovery".into()).unwrap(),
                    256,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(32).unwrap(),
            )
            .await
            .unwrap();
        client
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(8).unwrap(), 4096).unwrap(),
                NonZeroU16::new(600).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
    });
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let mut writer = content.begin(claim.lease).unwrap();
    let bytes = if key == "corrupt" {
        b"original corrupt-candidate bytes".as_slice()
    } else {
        BYTES
    };
    writer.append(0, bytes).unwrap();
    let sealed = writer.seal().unwrap();
    let hold = || {
        std::fs::write(&ready, b"NATIVE_RECOVERY_READY").unwrap();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
    };
    match mode.as_str() {
        "sealed" => {
            let _sealed = sealed;
            hold();
        }
        "published" => {
            let _published = sealed.publish().unwrap();
            hold();
        }
        _ => panic!("unknown recovery fixture mode"),
    }
    drop(content);
    runtime.block_on(owner.shutdown()).unwrap();
}

fn killed_prepared(setup: &Setup, key: &str, mode: &str) {
    let ready = setup.directory.path().join(format!("ready-{key}"));
    let mut child = OwnedChild(Some(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "native_recovery_fixture_child",
                "--nocapture",
            ])
            .env("TAVIOLO_RECOVERY_TEST_ROOT", &setup.root)
            .env("TAVIOLO_RECOVERY_TEST_KEY", key)
            .env("TAVIOLO_RECOVERY_TEST_MODE", mode)
            .env("TAVIOLO_RECOVERY_TEST_READY", &ready)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    ));
    wait_for(|| {
        let process = child.0.as_mut().unwrap();
        if let Some(status) = process.try_wait().unwrap() {
            let mut error = String::new();
            process
                .stderr
                .take()
                .unwrap()
                .read_to_string(&mut error)
                .unwrap();
            panic!("recovery fixture exited {status}: {error}");
        }
        std::fs::read(&ready).is_ok_and(|value| value == b"NATIVE_RECOVERY_READY")
    });
    child.0.as_mut().unwrap().kill().unwrap();
    assert!(!child.finish().status.success());
}

#[test]
fn cli_recovers_killed_prepared_and_published_content_without_network_or_duplicates() {
    for mode in ["sealed", "published"] {
        let setup = Setup::new();
        setup.grant();
        killed_prepared(&setup, "original", mode);
        if mode == "published" {
            ok(call(&setup.scoped("revoke-local-download", &[]), b""));
        }
        let args = setup.args(
            "recover-prepared-assets",
            &["--after-job", "0", "--limit", "8"],
        );
        let recovered = ok(call(&args, b""));
        assert!(recovered.contains("completed 1, blocked 0"));
        assert!(recovered.contains("asset 1"));
        if mode == "published" {
            assert!(
                !call(&setup.scoped("inspect-http", &["--job", "1"]), b"")
                    .status
                    .success()
            );
            setup.grant();
        }
        assert!(
            ok(call(&setup.scoped("inspect-http", &["--job", "1"]), b"")).contains("Completed")
        );
        let bytes = call(&setup.scoped("read-asset", &["--asset", "1"]), b"");
        assert!(bytes.status.success());
        assert_eq!(bytes.stdout, BYTES);
        assert!(ok(call(&args, b"")).contains("completed 0, blocked 0"));
        assert!(
            !call(&setup.scoped("verify-asset", &["--asset", "2"]), b"")
                .status
                .success()
        );
        assert_eq!(
            std::fs::read_dir(setup.root.join("content-v1/objects"))
                .unwrap()
                .count(),
            1
        );
    }
}

#[test]
fn cli_prepared_cursor_advances_past_corrupt_bytes_and_preserves_them() {
    let setup = Setup::new();
    setup.grant();
    killed_prepared(&setup, "corrupt", "sealed");
    let corrupt = std::fs::read_dir(setup.root.join("content-v1/staging"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let corrupt_length = std::fs::metadata(&corrupt).unwrap().len() as usize;
    std::fs::write(&corrupt, vec![b'x'; corrupt_length]).unwrap();
    killed_prepared(&setup, "valid", "sealed");
    let blocked = ok(call(
        &setup.args(
            "recover-prepared-assets",
            &["--after-job", "0", "--limit", "1"],
        ),
        b"",
    ));
    assert!(blocked.contains("completed 0, blocked 1, after-job 1"));
    assert_eq!(std::fs::read(&corrupt).unwrap(), vec![b'x'; corrupt_length]);
    let recovered = ok(call(
        &setup.args(
            "recover-prepared-assets",
            &["--after-job", "1", "--limit", "1"],
        ),
        b"",
    ));
    assert!(recovered.contains("completed 1, blocked 0, after-job 2"));
    let read = call(&setup.scoped("read-asset", &["--asset", "1"]), b"");
    assert!(read.status.success());
    assert_eq!(read.stdout, BYTES);
    let replay = ok(call(
        &setup.args(
            "recover-prepared-assets",
            &["--after-job", "0", "--limit", "8"],
        ),
        b"",
    ));
    assert!(replay.contains("completed 0, blocked 1"));
    assert_eq!(std::fs::read(&corrupt).unwrap(), vec![b'x'; corrupt_length]);
}

#[test]
fn cli_explicit_retry_preserves_partial_and_original_key_until_a_requested_fetch() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::TruncatedThenSuccess);
    let child = start(&setup.fetch("same-intent", &server), &server.uri());
    wait_for(|| setup.partial());
    server.release();
    assert!(!child.finish().status.success());
    let args = setup.args(
        "retry-http-partials",
        &["--after-job", "0", "--limit", "8", "--not-before", "0"],
    );
    let retry = ok(call(&args, b""));
    assert!(retry.contains("retired 1, blocked 0"));
    assert!(retry.contains("Ready"));
    assert!(setup.partial());
    assert_eq!(server.count(), 1);
    assert!(ok(call(&args, b"")).contains("retired 0, blocked 0"));
    assert_eq!(server.count(), 1);
    let result = ok(call(&setup.fetch("same-intent", &server), &server.uri()));
    assert!(result.contains("HTTP job: 1"));
    assert!(result.contains("asset available: asset 1"));
    assert_eq!(server.count(), 2);
    assert!(setup.partial());
    let status = ok(call(&setup.scoped("inspect-http", &["--job", "1"]), b""));
    assert!(status.contains("Completed"));
    assert!(status.contains("attempts 2"));
    assert!(
        !call(&setup.scoped("inspect-http", &["--job", "2"]), b"")
            .status
            .success()
    );
    let read = call(&setup.scoped("read-asset", &["--asset", "1"]), b"");
    assert!(read.status.success());
    assert_eq!(read.stdout, BYTES);
}

#[test]
fn cli_lost_prepared_recovery_output_keeps_the_committed_asset_inspectable() {
    let setup = Setup::new();
    setup.grant();
    killed_prepared(&setup, "lost-output", "published");
    let args = setup.args(
        "recover-prepared-assets",
        &["--after-job", "0", "--limit", "8"],
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let output = OwnedChild(Some(child)).finish();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains(&setup.root.display().to_string()));
    assert!(ok(call(&setup.scoped("inspect-http", &["--job", "1"]), b"")).contains("Completed"));
    assert!(ok(call(&args, b"")).contains("completed 0, blocked 0"));
    let bytes = call(&setup.scoped("read-asset", &["--asset", "1"]), b"");
    assert!(bytes.status.success());
    assert_eq!(bytes.stdout, BYTES);
    assert!(
        !call(&setup.scoped("verify-asset", &["--asset", "2"]), b"")
            .status
            .success()
    );
}

#[test]
fn fixture_waits_for_headers_on_an_accepted_socket() {
    let server = Server::new(Reply::Success);
    let mut client = std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let mut byte = [0];
    let waiting = client.read(&mut byte).unwrap_err();
    assert!(matches!(
        waiting.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    ));
    client
        .write_all(b"GET / HTTP/1.1\r\nHost: content.test\r\nConnection: close\r\n\r\n")
        .unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut response = Vec::new();
    client.read_to_end(&mut response).unwrap();
    assert!(response.ends_with(BYTES));
    assert_eq!(server.count(), 1);
}

#[test]
fn cli_retry_requires_current_authority_and_preserves_future_and_terminal_policy() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::Truncated);
    let child = start(&setup.fetch("future", &server), &server.uri());
    wait_for(|| setup.partial());
    server.release();
    assert!(!child.finish().status.success());
    ok(call(&setup.scoped("revoke-local-download", &[]), b""));
    let retry = setup.args(
        "retry-http-partials",
        &["--after-job", "0", "--limit", "8", "--not-before", "0"],
    );
    let denied = ok(call(&retry, b""));
    assert!(denied.contains("retired 0, blocked 1"));
    assert!(setup.partial());
    assert_eq!(server.count(), 1);
    setup.grant();
    let before = ok(call(&setup.scoped("inspect-http", &["--job", "1"]), b""));
    assert!(!before.contains("Ready"));
    assert!(before.contains("attempts 1"));
    let future = setup.args(
        "retry-http-partials",
        &[
            "--after-job",
            "0",
            "--limit",
            "8",
            "--not-before",
            "9223372036854775807",
        ],
    );
    let scheduled = ok(call(&future, b""));
    assert!(scheduled.contains("retired 1, blocked 0"));
    assert!(scheduled.contains("Ready"));
    assert!(setup.partial());
    assert!(
        !call(&setup.fetch("future", &server), &server.uri())
            .status
            .success()
    );
    assert_eq!(server.count(), 1);
    assert!(ok(call(&retry, b"")).contains("retired 0, blocked 0"));
    let retained = ok(call(&setup.scoped("inspect-http", &["--job", "1"]), b""));
    assert!(retained.contains("9223372036854775807"));
    assert!(retained.contains("attempts 1"));
    assert!(setup.partial());

    let terminal = Setup::new();
    terminal.grant();
    let limited = Server::new(Reply::RateLimited);
    assert!(
        !call(&terminal.fetch("terminal", &limited), &limited.uri())
            .status
            .success()
    );
    ok(call(
        &terminal.args(
            "recover-http-partials",
            &["--after-job", "0", "--limit", "8"],
        ),
        b"",
    ));
    let after_fail = ok(call(
        &terminal.args(
            "retry-http-partials",
            &["--after-job", "0", "--limit", "8", "--not-before", "0"],
        ),
        b"",
    ));
    assert!(after_fail.contains("retired 0, blocked 0"));
    assert!(ok(call(&terminal.scoped("inspect-http", &["--job", "1"]), b"")).contains("Failed"));
    assert_eq!(limited.count(), 1);
}

#[test]
fn cli_fetch_targets_only_its_job_replays_without_network_and_reads_offline() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::Success);
    // Lose the first admission banner: its committed ready job must never be
    // executed by the next one-target command.
    let mut abandoned = Command::new(env!("CARGO_BIN_EXE_taviolo"))
        .args(setup.fetch("older-unrelated", &server))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(abandoned.stdout.take());
    abandoned
        .stdin
        .take()
        .unwrap()
        .write_all(&server.uri())
        .unwrap();
    let abandoned = OwnedChild(Some(abandoned)).finish();
    assert!(!abandoned.status.success());
    assert_eq!(server.count(), 0);
    let before = ok(call(&setup.scoped("inspect-http", &["--job", "1"]), b""));
    assert!(before.contains("Ready"));
    assert!(before.contains("attempts 0"));
    let fetched = ok(call(&setup.fetch("requested", &server), &server.uri()));
    assert!(fetched.contains("HTTP job: 2"));
    assert!(fetched.contains("asset available: asset 1"));
    assert!(!fetched.contains("synthetic-private-query"));
    assert_eq!(server.count(), 1);
    let origin = server.origin();
    let uri = server.uri();
    drop(server);
    let again = setup.scoped(
        "fetch-http",
        &[
            "--request-key",
            "requested",
            "--max-bytes",
            "256",
            "--max-temp-bytes",
            "1024",
            "--pin-origin",
            &origin,
            "--pin-address",
            "127.0.0.1",
        ],
    );
    assert_eq!(ok(call(&again, &uri)), fetched);
    let inspected = ok(call(&setup.scoped("inspect-http", &["--job", "1"]), b""));
    assert!(inspected.contains("Ready"));
    assert!(inspected.contains("attempts 0"));
    assert!(
        ok(call(&setup.scoped("verify-asset", &["--asset", "1"]), b"")).contains("asset verified")
    );
    let read = call(&setup.scoped("read-asset", &["--asset", "1"]), b"");
    assert!(read.status.success());
    assert_eq!(read.stdout, BYTES);
    let blob = std::fs::read_dir(setup.root.join("content-v1/objects"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(&blob, vec![b'x'; BYTES.len()]).unwrap();
    let corrupt = call(&setup.scoped("verify-asset", &["--asset", "1"]), b"");
    assert!(!corrupt.status.success());
    assert!(
        !String::from_utf8_lossy(&corrupt.stderr)
            .contains(&setup.directory.path().display().to_string())
    );
    let corrupt_read = call(&setup.scoped("read-asset", &["--asset", "1"]), b"");
    assert!(!corrupt_read.status.success());
    assert!(corrupt_read.stdout.is_empty());
    let corrupt_replay = call(&again, &uri);
    assert!(!corrupt_replay.status.success());
    assert!(!String::from_utf8_lossy(&corrupt_replay.stdout).contains("asset available"));
    assert_eq!(std::fs::read(blob).unwrap(), vec![b'x'; BYTES.len()]);
}

#[test]
fn copied_cli_captures_replays_and_reads_offline_from_a_fresh_directory_without_workspace_arguments()
 {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("state");
    std::fs::create_dir(&root).unwrap();
    let config = directory.path().join("operator.json");
    std::fs::write(
        &config,
        serde_json::to_vec(
            &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":2}),
        )
        .unwrap(),
    )
    .unwrap();
    let setup = Setup {
        directory,
        config,
        root,
    };
    let copied = setup
        .directory
        .path()
        .join(format!("taviolo{}", std::env::consts::EXE_SUFFIX));
    let original = env!("CARGO_BIN_EXE_taviolo");
    let length = std::fs::metadata(original).unwrap().len();
    assert!(length > 0);
    assert_eq!(std::fs::copy(original, &copied).unwrap(), length);
    let working = setup.directory.path().join("working");
    std::fs::create_dir(&working).unwrap();
    let call_copied = |args: &[OsString], input: &[u8]| {
        let mut command = Command::new(&copied);
        command
            .args(args)
            .current_dir(&working)
            .env_clear()
            .env("LANG", "C.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Windows system services use this OS directory; no workspace, home,
        // toolchain, helper search path or application configuration is inherited.
        #[cfg(windows)]
        command.env(
            "SystemRoot",
            std::env::var_os("SystemRoot").expect("Windows system directory"),
        );
        let child = command.spawn().unwrap();
        let mut child = OwnedChild(Some(child));
        child
            .0
            .as_mut()
            .unwrap()
            .stdin
            .take()
            .unwrap()
            .write_all(input)
            .unwrap();
        let output = child.finish();
        assert!(output.stderr.is_empty());
        output
    };
    ok(call_copied(&setup.args("prepare-state", &[]), b""));
    let provisioned = ok(call_copied(
        &setup.args("provision-local-scope", &["--request-key", "copied-native"]),
        b"",
    ));
    assert!(provisioned.contains("principal 1") && provisioned.contains("library 1"));
    ok(call_copied(&setup.scoped("grant-local-download", &[]), b""));
    let server = Server::new(Reply::Success);
    let requests = Arc::clone(&server.requests);
    let source = format!("{}/copied-owned.bin\n", server.origin());
    let fetch = setup.fetch("copied-native", &server);
    let fetched = ok(call_copied(&fetch, source.as_bytes()));
    assert!(fetched.contains("HTTP job: 1") && fetched.contains("asset available: asset 1"));
    assert_eq!(server.count(), 1);
    drop(server);
    // Every command process has exited and closed its store. The owned source
    // has stopped before original request replay and offline verification.
    assert_eq!(ok(call_copied(&fetch, source.as_bytes())), fetched);
    assert!(
        ok(call_copied(
            &setup.scoped("inspect-http", &["--job", "1"]),
            b""
        ))
        .contains("Completed")
    );
    assert!(
        ok(call_copied(
            &setup.scoped("verify-asset", &["--asset", "1"]),
            b""
        ))
        .contains("asset verified")
    );
    let read = call_copied(&setup.scoped("read-asset", &["--asset", "1"]), b"");
    assert!(read.status.success());
    assert_eq!(read.stdout, BYTES);
    assert_eq!(requests.load(Ordering::Acquire), 1);
    assert_eq!(std::fs::read_dir(&working).unwrap().count(), 0);
}

#[test]
fn cli_requires_an_explicit_grant_and_never_retries_rate_limited_work() {
    let setup = Setup::new();
    let server = Server::new(Reply::RateLimited);
    let denied = call(&setup.fetch("limited", &server), &server.uri());
    assert!(!denied.status.success());
    assert_eq!(server.count(), 0);
    setup.grant();
    let limited = call(&setup.fetch("limited", &server), &server.uri());
    assert!(!limited.status.success());
    assert_eq!(
        server.count(),
        1,
        "{}",
        String::from_utf8_lossy(&limited.stderr)
    );
    let diagnostic = String::from_utf8_lossy(&limited.stderr);
    assert!(diagnostic.contains("429"));
    assert!(diagnostic.contains("120"));
    assert!(!diagnostic.contains("synthetic-private-query"));
    let replay = call(&setup.fetch("limited", &server), &server.uri());
    assert!(!replay.status.success());
    assert!(String::from_utf8_lossy(&replay.stderr).contains("explicit recovery"));
    assert_eq!(server.count(), 1);
    let recovery = ok(call(
        &setup.args(
            "recover-http-partials",
            &["--after-job", "0", "--limit", "8"],
        ),
        b"",
    ));
    assert!(recovery.contains("retired 1, blocked 0"));
    let repeat = ok(call(
        &setup.args(
            "recover-http-partials",
            &["--after-job", "0", "--limit", "8"],
        ),
        b"",
    ));
    assert!(repeat.contains("retired 0"));
    assert!(ok(call(&setup.scoped("inspect-http", &["--job", "1"]), b"")).contains("Failed"));
    ok(call(&setup.scoped("revoke-local-download", &[]), b""));
    assert!(
        !call(&setup.fetch("revoked", &server), &server.uri())
            .status
            .success()
    );
    assert_eq!(server.count(), 1);
}

#[test]
fn invalid_private_input_and_pin_fail_before_config_or_state_access() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("missing.json");
    let mut args = vec![
        OsString::from("fetch-http"),
        "--config".into(),
        config.into_os_string(),
    ];
    args.extend(
        [
            "--principal",
            "1",
            "--library",
            "1",
            "--request-key",
            "input",
            "--max-bytes",
            "100",
            "--max-temp-bytes",
            "100",
        ]
        .iter()
        .map(OsString::from),
    );
    for input in [
        b"https://fixture.test/a\nhttps://fixture.test/b".to_vec(),
        b"https://fixture.test/\xff".to_vec(),
        vec![b'x'; 8195],
        Vec::new(),
    ] {
        let output = call(&args, &input);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("invalid native content input"));
    }
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn declared_file_ceiling_and_foreign_asset_scope_cannot_be_bypassed() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::Success);
    let mut args = setup.fetch("small", &server);
    let index = args
        .iter()
        .position(|value| value == "--max-bytes")
        .unwrap()
        + 1;
    args[index] = "8".into();
    let output = call(&args, &server.uri());
    assert!(!output.status.success());
    assert_eq!(
        server.count(),
        1,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("byte limit"));
    ok(call(
        &setup.args(
            "recover-http-partials",
            &["--after-job", "0", "--limit", "8"],
        ),
        b"",
    ));
    ok(call(&setup.fetch("correct", &server), &server.uri()));
    ok(call(
        &setup.args("provision-local-scope", &["--request-key", "another"]),
        b"",
    ));
    let output = call(
        &setup.args(
            "read-asset",
            &["--principal", "2", "--library", "2", "--asset", "1"],
        ),
        b"",
    );
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        call(&setup.scoped("verify-asset", &["--asset", "1"]), b"")
            .status
            .success()
    );
}

#[test]
fn cli_detects_truncated_downloads_and_recovers_actual_killed_work_without_deletion() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::Truncated);
    let truncated = start(&setup.fetch("truncated", &server), &server.uri());
    wait_for(|| setup.partial());
    server.release();
    let failed = truncated.finish();
    assert!(!failed.status.success());
    assert!(setup.partial());
    drop(server);
    assert!(
        ok(call(
            &setup.args(
                "recover-http-partials",
                &["--after-job", "0", "--limit", "8"]
            ),
            b""
        ))
        .contains("retired 1")
    );
    let held = Server::new(Reply::Hold);
    let mut child = start(&setup.fetch("killed", &held), &held.uri());
    wait_for(|| {
        held.count() == 1
            && {
                let files = std::fs::read_dir(setup.root.join("content-v1/staging"))
                    .unwrap()
                    .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
                    .collect::<Vec<_>>();
                files.len() == 2 && files.iter().all(|bytes| bytes == b"partial")
            }
            && !child.0.as_mut().unwrap().try_wait().unwrap().is_some()
    });
    child.0.as_mut().unwrap().kill().unwrap();
    let killed = child.finish();
    assert!(!killed.status.success());
    assert!(
        ok(call(
            &setup.args(
                "recover-http-partials",
                &["--after-job", "0", "--limit", "8"]
            ),
            b""
        ))
        .contains("retired 1, blocked 0")
    );
    let partials = std::fs::read_dir(setup.root.join("content-v1/staging"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(partials.len(), 2);
    assert!(partials.iter().all(|bytes| bytes == b"partial"));
}

#[cfg(unix)]
#[test]
fn unix_interrupt_joins_http_and_native_work_before_exit() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::Hold);
    let mut child = start(&setup.fetch("interrupted", &server), &server.uri());
    wait_for(|| setup.partial() && child.0.as_mut().unwrap().try_wait().unwrap().is_none());
    let pid = child.0.as_ref().unwrap().id().to_string();
    assert!(
        Command::new("/bin/kill")
            .args(["-INT", &pid])
            .status()
            .unwrap()
            .success()
    );
    let output = child.finish();
    assert_eq!(output.status.code(), Some(130));
    assert!(setup.partial());
    assert!(
        ok(call(
            &setup.args(
                "recover-http-partials",
                &["--after-job", "0", "--limit", "8"]
            ),
            b""
        ))
        .contains("retired 1, blocked 0")
    );
}

#[cfg(unix)]
#[test]
fn failed_full_device_output_preserves_the_verified_original() {
    let setup = Setup::new();
    setup.grant();
    let server = Server::new(Reply::Success);
    ok(call(&setup.fetch("output", &server), &server.uri()));
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut child = OwnedChild(Some(
        Command::new(env!("CARGO_BIN_EXE_taviolo"))
            .args(setup.scoped("read-asset", &["--asset", "1"]))
            .stdout(Stdio::from(full))
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    ));
    assert!(
        child
            .0
            .as_mut()
            .unwrap()
            .wait_timeout(Duration::from_secs(15))
            .unwrap()
            .is_some()
    );
    assert!(!child.finish().status.success());
    assert!(
        call(&setup.scoped("verify-asset", &["--asset", "1"]), b"")
            .status
            .success()
    );
}
