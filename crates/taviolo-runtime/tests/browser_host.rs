//! Owned SDK hosting over disposable local roots and generated fixture TLS.
use std::{
    fs, future,
    net::{SocketAddr, TcpListener},
    num::{NonZeroU16, NonZeroU32},
    path::Path,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    credentials::{
        CredentialError, LoginName, Password, sessions::SessionError, set_local_password,
    },
    execution::native::{
        BrowserHostComposition, BrowserHostError, BrowserHostSettings, serve_browser_until,
        set_download_grant,
    },
    http::{BrowserAuthError, HttpJobAdmissionLimits, ServerError, TlsIdentity},
    persistence::{
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::{RwLock, RwLockWriteGuard, oneshot},
    time::timeout,
};
use tokio_rustls::TlsConnector;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

// Match the existing TLS fixture policy: a new listener must not reuse a retired
// port while another test is checking its closure. Active requests stay parallel.
static LISTENER_OBSERVATION: RwLock<()> = RwLock::const_new(());
fn allocate_listener() -> RwLockWriteGuard<'static, ()> {
    runtime().block_on(async {
        timeout(Duration::from_secs(20), LISTENER_OBSERVATION.write())
            .await
            .expect("owned fixture listener allocation deadline")
    })
}
fn config(root: &Path) -> BootstrapConfig {
    BootstrapConfig::from_json(
        &serde_json::to_vec(&serde_json::json!({
            "schema_version":1,"state_root":root,"max_parallelism":2
        }))
        .unwrap(),
    )
    .unwrap()
}
fn settings(composition: BrowserHostComposition) -> BrowserHostSettings {
    BrowserHostSettings {
        address: "127.0.0.1:0".parse().unwrap(),
        canonical_origin: "https://taviolo.test".into(),
        password_workers: NonZeroU16::new(1).unwrap(),
        session_lifetime: Duration::from_secs(3600),
        requests_per_minute: NonZeroU32::new(6000).unwrap(),
        max_in_flight: NonZeroU16::new(8).unwrap(),
        max_connections: NonZeroU16::new(8).unwrap(),
        composition,
    }
}
struct Fixture {
    root: tempfile::TempDir,
    _identity_files: tempfile::TempDir,
    scope: ProvisionedScope,
    identity: TlsIdentity,
    client: TlsConnector,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("owned-browser-host").unwrap(),
        )
        .unwrap();
        let files = tempfile::tempdir().unwrap();
        let generated = rcgen::generate_simple_self_signed(vec!["taviolo.test".into()]).unwrap();
        let certificate = files.path().join("fixture-certificate.pem");
        let key = files.path().join("fixture-key.pem");
        fs::write(&certificate, generated.cert.pem()).unwrap();
        fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
        let identity = TlsIdentity::from_files(&certificate, &key).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(generated.cert.der().clone()).unwrap();
        let client = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
        Self {
            root,
            _identity_files: files,
            scope,
            identity,
            client: TlsConnector::from(Arc::new(client)),
        }
    }
    fn reopen(&self) {
        let owner = StoreOwner::open(self.root.path(), NonZeroU16::new(1).unwrap()).unwrap();
        runtime().block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn native_host_acknowledges_store_and_listener_closure_after_explicit_stop() {
    let fixture = Fixture::new();
    let mut address = None;
    let allocation = allocate_listener();
    let mut observation = None;
    serve_browser_until(
        &config(fixture.root.path()),
        settings(BrowserHostComposition::Session),
        fixture.identity.clone(),
        |bound| {
            observation = Some(RwLockWriteGuard::downgrade(allocation));
            address = Some(bound);
            assert!(StoreOwner::open(fixture.root.path(), NonZeroU16::MIN).is_err());
            Ok(())
        },
        future::ready(()),
    )
    .unwrap();
    fixture.reopen();
    let listener = TcpListener::bind(address.unwrap()).unwrap();
    drop(listener);
    drop(observation);
}

#[test]
fn readiness_failure_releases_both_owners_without_claiming_success() {
    let fixture = Fixture::new();
    let mut address = None;
    let allocation = allocate_listener();
    let mut observation = None;
    let error = serve_browser_until(
        &config(fixture.root.path()),
        settings(BrowserHostComposition::Session),
        fixture.identity.clone(),
        |bound| {
            observation = Some(RwLockWriteGuard::downgrade(allocation));
            address = Some(bound);
            Err(())
        },
        future::pending(),
    )
    .unwrap_err();
    assert_eq!(error, BrowserHostError::Ready);
    fixture.reopen();
    drop(TcpListener::bind(address.unwrap()).unwrap());
    drop(observation);
}

#[test]
fn occupied_bind_returns_fixed_error_and_acknowledges_store_closure() {
    let fixture = Fixture::new();
    let allocation = allocate_listener();
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut selected = settings(BrowserHostComposition::Session);
    selected.address = occupied.local_addr().unwrap();
    let error = serve_browser_until(
        &config(fixture.root.path()),
        selected,
        fixture.identity.clone(),
        |_| {
            drop(allocation);
            panic!("failed bind must never report ready")
        },
        future::pending(),
    )
    .unwrap_err();
    assert_eq!(error, BrowserHostError::Server(ServerError::Bind));
    fixture.reopen();
}

#[test]
fn invalid_explicit_budgets_never_report_ready_and_leave_the_root_reopenable() {
    let fixture = Fixture::new();
    for case in 0..5 {
        let mut selected = settings(BrowserHostComposition::Session);
        match case {
            0 => selected.password_workers = NonZeroU16::new(17).unwrap(),
            1 => selected.session_lifetime = Duration::from_millis(1),
            2 => selected.requests_per_minute = NonZeroU32::new(6001).unwrap(),
            3 => selected.max_in_flight = NonZeroU16::new(65).unwrap(),
            _ => selected.max_connections = NonZeroU16::new(1025).unwrap(),
        }
        let allocation = allocate_listener();
        let error = serve_browser_until(
            &config(fixture.root.path()),
            selected,
            fixture.identity.clone(),
            |_| {
                drop(allocation);
                panic!("invalid budget must never report ready")
            },
            future::pending(),
        )
        .unwrap_err();
        let expected = match case {
            0 => BrowserHostError::Credential(CredentialError::InvalidLimit),
            1 => BrowserHostError::Session(SessionError::InvalidLifetime),
            2 | 3 => BrowserHostError::Auth(BrowserAuthError::InvalidLimits),
            _ => BrowserHostError::Server(ServerError::InvalidLimits),
        };
        assert_eq!(error, expected);
        assert!(std::error::Error::source(&error).is_none());
        assert!(
            !format!("{error:?}: {error}").contains(&fixture.root.path().display().to_string())
        );
        fixture.reopen();
    }
}

#[test]
fn nested_runtime_is_refused_before_native_root_or_listener_access() {
    let fixture = Fixture::new();
    let absent = fixture.root.path().join("unprepared-do-not-create");
    runtime().block_on(async {
        assert_eq!(
            serve_browser_until(
                &config(&absent),
                settings(BrowserHostComposition::Session),
                fixture.identity.clone(),
                |_| panic!("nested runtime must not report ready"),
                future::ready(()),
            ),
            Err(BrowserHostError::InvalidContext)
        );
    });
    assert!(!absent.exists());
}

async fn request(
    client: &TlsConnector,
    address: SocketAddr,
    method: &str,
    path: &str,
    body: &str,
    cookie: Option<&str>,
) -> String {
    timeout(Duration::from_secs(5), async {
        let tcp = TcpStream::connect(address).await.unwrap();
        let name = rustls_pki_types::ServerName::try_from("taviolo.test").unwrap();
        let mut tls = client.connect(name, tcp).await.unwrap();
        let mut wire = format!("{method} {path} HTTP/1.1\r\nHost: taviolo.test\r\nConnection: close\r\n");
        if let Some(cookie) = cookie {
            wire.push_str(&format!("Cookie: {cookie}\r\n"));
        }
        if method == "POST" {
            wire.push_str("Origin: https://taviolo.test\r\nX-Taviolo-Request: 1\r\nContent-Type: application/json\r\n");
        }
        wire.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
        tls.write_all(wire.as_bytes()).await.unwrap();
        tls.flush().await.unwrap();
        let mut response = Vec::new();
        tls.take(32769).read_to_end(&mut response).await.unwrap();
        assert!(response.len() <= 32768);
        String::from_utf8(response).unwrap()
    })
    .await
    .expect("owned fixture HTTP deadline")
}
fn value(response: &str) -> serde_json::Value {
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[test]
fn sdk_host_runs_explicit_compositions_over_verified_tls_and_restores_its_session() {
    for (composition, expected_queue_status) in [
        (BrowserHostComposition::Session, "HTTP/1.1 404"),
        (
            BrowserHostComposition::HttpQueue {
                operator_permits: true,
            },
            "HTTP/1.1 200",
        ),
        (
            BrowserHostComposition::HttpQueue {
                operator_permits: false,
            },
            "HTTP/1.1 403",
        ),
    ] {
        let fixture = Fixture::new();
        set_local_password(
            fixture.root.path(),
            fixture.scope.principal,
            &LoginName::parse("fixture-user").unwrap(),
            0,
            Password::new(b"owned host fixture password".to_vec()).unwrap(),
        )
        .unwrap();
        set_download_grant(&config(fixture.root.path()), fixture.scope, true).unwrap();
        let mut saved_cookie = None;
        for restart in [false, true] {
            let allocation = allocate_listener();
            let (bound, address) = mpsc::channel();
            let (stop, stopped) = oneshot::channel();
            let client = fixture.client.clone();
            let library = fixture.scope.library.0;
            let previous_cookie = saved_cookie.take();
            let observer = thread::spawn(move || {
                let address = address.recv_timeout(Duration::from_secs(20)).unwrap();
                runtime().block_on(async {
                    let discovery = request(&client, address, "GET", "/api", "", None).await;
                    assert!(discovery.starts_with("HTTP/1.1 200"));
                    assert_eq!(value(&discovery)["local_password_setup_needed"], false);
                    let expected_capabilities = if matches!(composition, BrowserHostComposition::Session) {
                        serde_json::json!(["browser-session-v1"])
                    } else {
                        serde_json::json!(["browser-session-v1", "http-queue-read-v1", "http-job-read-v1"])
                    };
                    assert_eq!(value(&discovery)["capabilities"], expected_capabilities);
                    let cookie = if restart {
                        previous_cookie.unwrap()
                    } else {
                        let login = request(&client,address,"POST","/api/v1/session",r#"{"login_name":"fixture-user","password":"owned host fixture password"}"#,None).await;
                        assert!(login.starts_with("HTTP/1.1 200"));
                        assert_eq!(value(&login)["authenticated"], true);
                        login.lines().find(|x|x.starts_with("set-cookie: ")).unwrap().strip_prefix("set-cookie: ").unwrap().split(';').next().unwrap().to_owned()
                    };
                    let status=request(&client,address,"GET","/api/v1/session","",Some(&cookie)).await;
                    assert_eq!(value(&status)["authenticated"],true);
                    let path=if matches!(composition,BrowserHostComposition::Session) {
                        format!("/api/v1/libraries/{library}/http-jobs")
                    } else {
                        format!("/api/v1/libraries/{library}/http-jobs?after=0&limit=1")
                    };
                    let page=request(&client,address,"GET",&path,"",Some(&cookie)).await;
                    assert!(page.starts_with(expected_queue_status));
                    if expected_queue_status=="HTTP/1.1 200" {
                        assert_eq!(value(&page)["entries"],serde_json::json!([]));
                    }
                    let missing_job = request(
                        &client,
                        address,
                        "GET",
                        &format!("/api/v1/libraries/{library}/http-jobs/1"),
                        "",
                        Some(&cookie),
                    ).await;
                    let expected_job_status = if expected_queue_status == "HTTP/1.1 403" {
                        "HTTP/1.1 403"
                    } else {
                        "HTTP/1.1 404"
                    };
                    assert!(missing_job.starts_with(expected_job_status));
                    let problem = value(&missing_job);
                    assert_eq!(problem["code"], if expected_job_status == "HTTP/1.1 403" {
                        "access_denied"
                    } else {
                        "not_found"
                    });
                    stop.send(()).unwrap();
                    cookie
                })
            });
            serve_browser_until(
                &config(fixture.root.path()),
                settings(composition),
                fixture.identity.clone(),
                |address| {
                    drop(allocation);
                    bound.send(address).map_err(|_| ())
                },
                async {
                    let _ = stopped.await;
                },
            )
            .unwrap();
            saved_cookie = Some(observer.join().unwrap());
            fixture.reopen();
        }
    }
}

#[test]
fn sdk_admission_host_restores_exact_intent_over_verified_owned_tls() {
    let fixture = Fixture::new();
    set_local_password(
        fixture.root.path(),
        fixture.scope.principal,
        &LoginName::parse("fixture-user").unwrap(),
        0,
        Password::new(b"owned host fixture password".to_vec()).unwrap(),
    )
    .unwrap();
    set_download_grant(&config(fixture.root.path()), fixture.scope, true).unwrap();
    let mut saved: Option<(String, serde_json::Value)> = None;
    for restart in [false, true] {
        let allocation = allocate_listener();
        let (bound, address) = mpsc::channel();
        let (stop, stopped) = oneshot::channel();
        let client = fixture.client.clone();
        let library = fixture.scope.library.0;
        let previous = saved.take();
        let observer = thread::spawn(move || {
            let address = address.recv_timeout(Duration::from_secs(20)).unwrap();
            runtime().block_on(async {
                let (cookie, prior_id) = if let Some((cookie, id)) = previous {
                    (cookie, Some(id))
                } else {
                    let login = request(&client,address,"POST","/api/v1/session",r#"{"login_name":"fixture-user","password":"owned host fixture password"}"#,None).await;
                    assert!(login.starts_with("HTTP/1.1 200"));
                    let cookie = login.lines().find(|line|line.starts_with("set-cookie: ")).unwrap().strip_prefix("set-cookie: ").unwrap().split(';').next().unwrap().to_owned();
                    (cookie, None)
                };
                let path = format!("/api/v1/libraries/{library}/http-jobs");
                let input = serde_json::json!({"request_key":"owned-host-request","source":"https://fixture.invalid/owned-host-media","max_bytes":"128","max_attempts":2}).to_string();
                let admitted = request(&client, address, "POST", &path, &input, Some(&cookie)).await;
                assert!(admitted.starts_with(if restart {"HTTP/1.1 200"} else {"HTTP/1.1 201"}));
                let receipt = value(&admitted);
                assert_eq!(receipt["replayed"], restart);
                assert!(!admitted.contains("fixture.invalid"));
                let id = receipt["entry"]["id"].clone();
                if let Some(prior_id) = prior_id { assert_eq!(id, prior_id); }
                let observed = request(&client, address, "GET", &format!("{path}/{}", id.as_str().unwrap()), "", Some(&cookie)).await;
                assert!(observed.starts_with("HTTP/1.1 200"));
                assert_eq!(value(&observed)["entry"], receipt["entry"]);
                let page = request(&client, address, "GET", &format!("{path}?after=0&limit=1"), "", Some(&cookie)).await;
                assert_eq!(value(&page)["entries"], serde_json::json!([receipt["entry"].clone()]));
                if restart {
                    let cancelled = request(&client, address, "POST", &format!("{path}/{}/cancel", id.as_str().unwrap()), "", Some(&cookie)).await;
                    assert!(cancelled.starts_with("HTTP/1.1 200"));
                    assert_eq!(value(&cancelled)["entry"]["state"], serde_json::json!({"state":"cancelled"}));
                }
                stop.send(()).unwrap();
                (cookie, id)
            })
        });
        serve_browser_until(
            &config(fixture.root.path()),
            settings(BrowserHostComposition::HttpQueueAdmission {
                operator_permits: true,
                limits: HttpJobAdmissionLimits::new(NonZeroU32::MIN, 128, 2).unwrap(),
            }),
            fixture.identity.clone(),
            |address| {
                drop(allocation);
                bound.send(address).map_err(|_| ())
            },
            async {
                let _ = stopped.await;
            },
        )
        .unwrap();
        saved = Some(observer.join().unwrap());
        fixture.reopen();
    }
}

#[test]
fn native_operator_admission_recipe_uses_explicit_trusted_limits_and_closes_on_ready_error() {
    let fixture = Fixture::new();
    let recipe = serde_json::json!({
        "schema_version":1,
        "address":"127.0.0.1:0",
        "canonical_origin":"https://taviolo.test",
        "certificate_chain":fixture._identity_files.path().join("fixture-certificate.pem"),
        "private_key":fixture._identity_files.path().join("fixture-key.pem"),
        "password_workers":1,
        "session_lifetime_seconds":3600,
        "requests_per_minute":6000,
        "max_in_flight":8,
        "max_connections":8,
        "composition":{"kind":"http_queue_admission","operator_permits":true,"max_pending":1,"max_bytes":128,"max_attempts":2}
    });
    let allocation = allocate_listener();
    let result = taviolo_runtime::execution::native::serve_browser(
        &config(fixture.root.path()),
        serde_json::to_vec(&recipe).unwrap().as_slice(),
        |_| {
            drop(allocation);
            Err(())
        },
    );
    assert_eq!(
        result,
        Err(
            taviolo_runtime::execution::native::BrowserOperatorError::Host(BrowserHostError::Ready)
        )
    );
    fixture.reopen();
}
