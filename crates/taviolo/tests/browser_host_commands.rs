//! Foreground host commands use owned private recipes and disposable roots.
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};
use wait_timeout::ChildExt;

fn bounded(reader: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        reader.take(65537).read_to_end(&mut bytes).unwrap();
        bytes
    })
}

fn call(config: &Path, input: &[u8]) -> Output {
    let mut child = OwnedChild(
        Command::new(env!("CARGO_BIN_EXE_taviolo"))
            .arg("serve-browser")
            .arg("--config")
            .arg(config)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let out = bounded(child.0.stdout.take().unwrap());
    let err = bounded(child.0.stderr.take().unwrap());
    child.0.stdin.take().unwrap().write_all(input).unwrap();
    let result = child.0.wait_timeout(Duration::from_secs(20)).unwrap();
    if result.is_none() {
        let _ = child.0.kill();
    }
    let status = child.0.wait().unwrap();
    let stdout = out.join().unwrap();
    let stderr = err.join().unwrap();
    assert!(
        result.is_some(),
        "owned host startup failure must terminate"
    );
    assert!(stdout.len() <= 65536 && stderr.len() <= 65536);
    Output {
        status,
        stdout,
        stderr,
    }
}

fn bootstrap(directory: &Path) -> std::path::PathBuf {
    let path = directory.join("bootstrap.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "state_root": directory.join("unprepared-state"),
            "max_parallelism": 2
        }))
        .unwrap(),
    )
    .unwrap();
    path
}

#[test]
fn invalid_browser_recipe_is_fixed_and_does_not_touch_native_state() {
    let directory = tempfile::tempdir().unwrap();
    let config = bootstrap(directory.path());
    let output = call(
        &config,
        br#"{"canonical_origin":"PRIVATE_RECIPE_SENTINEL"}"#,
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("invalid browser host operator input"));
    assert!(!error.contains("PRIVATE_RECIPE_SENTINEL"));
    assert!(!directory.path().join("unprepared-state").exists());
}

#[test]
fn selected_identity_failure_precedes_native_open_without_echoing_paths() {
    let directory = tempfile::tempdir().unwrap();
    let config = bootstrap(directory.path());
    let input = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "address": "127.0.0.1:0",
        "canonical_origin": "https://taviolo.test",
        "certificate_chain": directory.path().join("PRIVATE_CERTIFICATE_SENTINEL.pem"),
        "private_key": directory.path().join("PRIVATE_KEY_SENTINEL.pem"),
        "password_workers": 1,
        "session_lifetime_seconds": 3600,
        "requests_per_minute": 60,
        "max_in_flight": 8,
        "max_connections": 8,
        "composition": { "kind": "session" }
    }))
    .unwrap();
    let output = call(&config, &input);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("TLS identity read failed"));
    assert!(!error.contains("PRIVATE_CERTIFICATE_SENTINEL"));
    assert!(!error.contains("PRIVATE_KEY_SENTINEL"));
    assert!(!directory.path().join("unprepared-state").exists());
}

// The process fixture owns its child even when an assertion fails. No signal is
// sent to the test runner, its console group, or another project's processes.
struct OwnedChild(std::process::Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            #[cfg(windows)]
            {
                let _ = Command::new("taskkill.exe")
                    .args(["/PID", &self.0.id().to_string(), "/T", "/F"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn discovery(
    client: &tokio_rustls::TlsConnector,
    address: std::net::SocketAddr,
) -> serde_json::Value {
    let response = https(
        client,
        address,
        b"GET /api HTTP/1.1\r\nHost: taviolo.test\r\nConnection: close\r\n\r\n",
    );
    assert!(response.starts_with("HTTP/1.1 200"));
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

fn https(
    client: &tokio_rustls::TlsConnector,
    address: std::net::SocketAddr,
    request: &[u8],
) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let tcp = tokio::net::TcpStream::connect(address).await.unwrap();
            let name = rustls_pki_types::ServerName::try_from("taviolo.test").unwrap();
            let mut tls = client.connect(name, tcp).await.unwrap();
            tls.write_all(request).await.unwrap();
            tls.flush().await.unwrap();
            let mut response = Vec::new();
            tls.take(32769).read_to_end(&mut response).await.unwrap();
            assert!(response.len() <= 32768);
            String::from_utf8(response).unwrap()
        })
        .await
        .expect("owned fixture HTTPS deadline")
    })
}

fn prepare_control_job(
    config: &Path,
    root: &Path,
    scope: taviolo_runtime::persistence::local_authority::ProvisionedScope,
) -> u64 {
    use std::num::{NonZeroU16, NonZeroU32};
    use taviolo_runtime::{
        credentials::{CredentialService, LoginName, Password},
        persistence::{
            acquisitions::{AcquisitionKey, HttpAcquisitionRequest, SourceUri},
            store::StoreOwner,
        },
    };
    let settings = taviolo_runtime::configuration::BootstrapConfig::from_file(config).unwrap();
    taviolo_runtime::execution::native::set_download_grant(&settings, scope, true).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(8).unwrap()).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let job = runtime.block_on(async {
        CredentialService::new(owner.client(), NonZeroU16::MIN)
            .unwrap()
            .set_password(
                scope.principal,
                &LoginName::parse("owned-controller").unwrap(),
                0,
                Password::new(b"owned control fixture passphrase".to_vec()).unwrap(),
            )
            .await
            .unwrap();
        owner
            .client()
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("owned-control-job").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/owned-control".into()).unwrap(),
                    128,
                    3,
                )
                .unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .record
            .id
            .get()
    });
    runtime.block_on(owner.shutdown()).unwrap();
    job
}

fn cancel_owned_job(
    client: &tokio_rustls::TlsConnector,
    address: std::net::SocketAddr,
    library: u128,
    job: u64,
) {
    let body = r#"{"login_name":"owned-controller","password":"owned control fixture passphrase"}"#;
    let response = https(client, address, format!("POST /api/v1/session HTTP/1.1\r\nHost: taviolo.test\r\nOrigin: https://taviolo.test\r\nX-Taviolo-Request: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
    assert!(response.starts_with("HTTP/1.1 200"));
    let cookie = response
        .split_once("\r\n\r\n")
        .unwrap()
        .0
        .lines()
        .find_map(|line| {
            line.split_once(':')
                .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, value)| value.trim().split(';').next().unwrap().to_owned())
        })
        .unwrap();
    for suffix in ["/cancel", "/cancel", ""] {
        let method = if suffix.is_empty() { "GET" } else { "POST" };
        let response = https(client, address, format!("{method} /api/v1/libraries/{library}/http-jobs/{job}{suffix} HTTP/1.1\r\nHost: taviolo.test\r\nOrigin: https://taviolo.test\r\nX-Taviolo-Request: 1\r\nContent-Type: application/json\r\nContent-Length: 0\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n").as_bytes());
        assert!(response.starts_with("HTTP/1.1 200"));
        let value: serde_json::Value =
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(value["api_major"], 1);
        assert_eq!(value["entry"]["id"], job.to_string());
        assert_eq!(value["entry"]["state"]["state"], "cancelled");
        assert_eq!(value["entry"]["attempts"], 0);
    }
}

fn signal_host(process: &mut OwnedChild, signal: &str) {
    assert!(process.0.try_wait().unwrap().is_none());
    #[cfg(unix)]
    assert!(
        Command::new("/bin/kill")
            .args([signal, &process.0.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    #[cfg(windows)]
    {
        assert_eq!(signal, "CTRL_BREAK");
        // This caller runs in the owned helper's separate console. The child
        // PID is its positive process-group ID; zero/broadcast is never used.
        let group = process.0.id();
        assert_ne!(group, 0);
        let script = format!(
            "Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public static class OwnedBrowserConsole {{ [DllImport(\"kernel32.dll\", SetLastError=true)] public static extern bool GenerateConsoleCtrlEvent(uint signal, uint group); }}'; if (-not [OwnedBrowserConsole]::GenerateConsoleCtrlEvent(1, [uint32]{group})) {{ throw 'Owned console signal failed' }}"
        );
        let mut sender = OwnedChild(
            Command::new("pwsh.exe")
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    &script,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        assert!(
            sender
                .0
                .wait_timeout(Duration::from_secs(20))
                .unwrap()
                .expect("owned console sender deadline")
                .success()
        );
    }
}

fn host_lifecycle(signal: &str) {
    use std::{
        io::BufRead,
        num::NonZeroU16,
        sync::{Arc, mpsc},
    };
    use taviolo_runtime::persistence::{
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    };
    // Keep this binary's retired-address observation separate from allocation
    // by its other signal fixture. The three existing compositions stay exercised.
    static LISTENER_OBSERVATION: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _observation = LISTENER_OBSERVATION.lock().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let config = bootstrap(directory.path());
    let root = directory.path().join("unprepared-state");
    std::fs::create_dir(&root).unwrap();
    let scope =
        provision_local_scope(&root, &ProvisioningKey::parse("owned-cli-host").unwrap()).unwrap();
    let generated = rcgen::generate_simple_self_signed(vec!["taviolo.test".into()]).unwrap();
    let cert = directory.path().join("PRIVATE_CERTIFICATE_SENTINEL.pem");
    let key = directory.path().join("PRIVATE_KEY_SENTINEL.pem");
    std::fs::write(&cert, generated.cert.pem()).unwrap();
    std::fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(generated.cert.der().clone()).unwrap();
    let client = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    let client = tokio_rustls::TlsConnector::from(Arc::new(client));
    for composition in [
        serde_json::json!({"kind":"session"}),
        serde_json::json!({"kind":"http_queue", "operator_permits":false}),
        serde_json::json!({"kind":"http_queue", "operator_permits":true}),
        serde_json::json!({"kind":"http_queue_control", "operator_permits":true}),
    ] {
        let controlled_job = (composition["kind"] == "http_queue_control")
            .then(|| prepare_control_job(&config, &root, scope));
        let input = serde_json::to_vec(&serde_json::json!({
            "schema_version":1, "address":"127.0.0.1:0",
            "canonical_origin":"https://taviolo.test",
            "certificate_chain":cert, "private_key":key,
            "password_workers":1, "session_lifetime_seconds":3600,
            "requests_per_minute":60, "max_in_flight":8, "max_connections":8,
            "composition":composition,
        }))
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_taviolo"));
        command
            .args([
                std::ffi::OsStr::new("serve-browser"),
                std::ffi::OsStr::new("--config"),
                config.as_os_str(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x00000200); // CREATE_NEW_PROCESS_GROUP
        }
        let mut process = OwnedChild(command.spawn().unwrap());
        let (send, recv) = mpsc::channel();
        let stdout = process.0.stdout.take().unwrap();
        let out = thread::spawn(move || {
            let mut reader = std::io::BufReader::new(stdout.take(65537));
            let mut bytes = Vec::new();
            reader.read_until(b'\n', &mut bytes).unwrap();
            let _ = send.send(bytes.clone());
            reader.read_to_end(&mut bytes).unwrap();
            bytes
        });
        let err = bounded(process.0.stderr.take().unwrap());
        process.0.stdin.take().unwrap().write_all(&input).unwrap();
        let line = recv
            .recv_timeout(Duration::from_secs(20))
            .expect("owned host readiness deadline");
        let line = std::str::from_utf8(&line).unwrap();
        let address: std::net::SocketAddr = line
            .strip_prefix("browser service ready: ")
            .expect("actual bound address readiness")
            .trim_end()
            .parse()
            .unwrap();
        assert!(address.ip().is_loopback() && address.port() != 0);
        assert!(StoreOwner::open(&root, NonZeroU16::MIN).is_err());
        let observed = discovery(&client, address);
        let capabilities = if composition["kind"] == "session" {
            serde_json::json!(["browser-session-v1"])
        } else if controlled_job.is_some() {
            serde_json::json!([
                "browser-session-v1",
                "http-queue-read-v1",
                "http-job-read-v1",
                "http-job-cancel-v1"
            ])
        } else {
            serde_json::json!([
                "browser-session-v1",
                "http-queue-read-v1",
                "http-job-read-v1"
            ])
        };
        assert_eq!(observed["capabilities"], capabilities);
        assert_eq!(
            observed["local_password_setup_needed"],
            controlled_job.is_none()
        );
        if let Some(job) = controlled_job {
            cancel_owned_job(&client, address, scope.library.0, job);
        }
        signal_host(&mut process, signal);
        let status = process
            .0
            .wait_timeout(Duration::from_secs(20))
            .unwrap()
            .expect("owned foreground shutdown deadline");
        assert_eq!(status.code(), Some(0));
        assert_eq!(out.join().unwrap(), line.as_bytes());
        assert!(err.join().unwrap().is_empty());
        let owner = StoreOwner::open(&root, NonZeroU16::MIN).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(owner.shutdown())
            .unwrap();
        assert!(std::net::TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_err());
    }
}

#[cfg(unix)]
#[test]
fn foreground_tls_host_acknowledges_interrupt_and_releases_state() {
    host_lifecycle("-INT");
}

#[cfg(unix)]
#[test]
fn foreground_tls_host_acknowledges_termination_and_releases_state() {
    host_lifecycle("-TERM");
}

#[cfg(windows)]
#[test]
fn foreground_tls_host_acknowledges_owned_console_break_and_releases_state() {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "windows_console_browser_child",
            "--nocapture",
        ])
        .env("TAVIOLO_OWNED_BROWSER_CONSOLE_FIXTURE", "1")
        .creation_flags(0x00000010) // CREATE_NEW_CONSOLE, separate from the CLI group
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut helper = OwnedChild(command.spawn().unwrap());
    let out = bounded(helper.0.stdout.take().unwrap());
    let err = bounded(helper.0.stderr.take().unwrap());
    let status = helper
        .0
        // Four compositions, each retaining 20-second ready/sender/stop bounds;
        // the control composition also performs five separately bounded TLS calls.
        .wait_timeout(Duration::from_secs(400))
        .unwrap()
        .expect("owned console fixture deadline");
    let stdout = String::from_utf8(out.join().unwrap()).unwrap();
    let stderr = String::from_utf8(err.join().unwrap()).unwrap();
    assert!(
        status.success(),
        "owned console fixture failed: {stdout}\n{stderr}"
    );
    assert!(stdout.contains("OWNED_BROWSER_CONSOLE_PASSED"));
}

#[cfg(windows)]
#[test]
#[ignore = "requires its parent test's explicitly owned separate console"]
fn windows_console_browser_child() {
    assert_eq!(
        std::env::var("TAVIOLO_OWNED_BROWSER_CONSOLE_FIXTURE").as_deref(),
        Ok("1")
    );
    host_lifecycle("CTRL_BREAK");
    println!("OWNED_BROWSER_CONSOLE_PASSED");
}
