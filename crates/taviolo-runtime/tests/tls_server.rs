use rustls::{ClientConfig, RootCertStore};
use rustls_pki_types::ServerName;
use std::{
    error::Error,
    fs,
    future::Future,
    num::{NonZeroU16, NonZeroU32},
    sync::Arc,
    time::Duration,
};
use taviolo_runtime::{
    credentials::{CredentialService, LoginName, Password, sessions::SessionService},
    http::{BrowserAuth, BrowserServer, ServerError, TlsError, TlsIdentity},
    persistence::{
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::{RwLock, oneshot},
    time::timeout,
};
use tokio_rustls::TlsConnector;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn identity_loading_is_bounded_matching_and_redacted() {
    let root = tempfile::tempdir().unwrap();
    let certificate = root.path().join("operator-sensitive-certificate.pem");
    let key = root.path().join("operator-sensitive-key.pem");
    let generated = rcgen::generate_simple_self_signed(vec!["taviolo.test".into()]).unwrap();
    fs::write(&certificate, generated.cert.pem()).unwrap();
    fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
    let identity = TlsIdentity::from_files(&certificate, &key).unwrap();
    assert_eq!(format!("{identity:?}"), "TlsIdentity([REDACTED])");
    let other = rcgen::generate_simple_self_signed(vec!["other.test".into()]).unwrap();
    fs::write(&key, other.signing_key.serialize_pem()).unwrap();
    assert_eq!(
        TlsIdentity::from_files(&certificate, &key).unwrap_err(),
        TlsError::InvalidIdentity
    );
    fs::write(&key, vec![b'x'; 65_537]).unwrap();
    assert_eq!(
        TlsIdentity::from_files(&certificate, &key).unwrap_err(),
        TlsError::TooLarge
    );
    fs::write(&key, "not a private key").unwrap();
    let error = TlsIdentity::from_files(&certificate, &key).unwrap_err();
    assert_eq!(error, TlsError::InvalidIdentity);
    assert!(error.source().is_none());
    assert!(!format!("{error:?}: {error}").contains("operator-sensitive"));
    assert!(matches!(
        TlsIdentity::from_files(root.path(), &key).unwrap_err(),
        TlsError::NotRegularFile | TlsError::ReadFailed
    ));
    fs::write(&key, generated.signing_key.serialize_pem().repeat(2)).unwrap();
    assert_eq!(
        TlsIdentity::from_files(&certificate, &key).unwrap_err(),
        TlsError::InvalidIdentity
    );
    fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
    fs::write(&certificate, generated.cert.pem().repeat(17)).unwrap();
    assert_eq!(
        TlsIdentity::from_files(&certificate, &key).unwrap_err(),
        TlsError::InvalidIdentity
    );
    fs::write(&certificate, vec![b'x'; 262_145]).unwrap();
    assert_eq!(
        TlsIdentity::from_files(&certificate, &key).unwrap_err(),
        TlsError::TooLarge
    );
    fs::write(&certificate, []).unwrap();
    assert_eq!(
        TlsIdentity::from_files(&certificate, &key).unwrap_err(),
        TlsError::InvalidIdentity
    );
}

// Prevent parallel fixtures from allocating a replacement listener while a test
// observes that its original listener has closed. Observations and requests
// remain parallel; only new listener allocation requires exclusive access.
type ListenerObservation = RwLock<()>;
static LISTENER_OBSERVATION: ListenerObservation = ListenerObservation::const_new(());

struct Fixture {
    _files: tempfile::TempDir,
    identity: TlsIdentity,
    trusted: TlsConnector,
    untrusted: TlsConnector,
}
impl Fixture {
    fn new() -> Self {
        let files = tempfile::tempdir().unwrap();
        let generated = rcgen::generate_simple_self_signed(vec!["taviolo.test".into()]).unwrap();
        let cert = files.path().join("cert.pem");
        let key = files.path().join("key.pem");
        fs::write(&cert, generated.cert.pem()).unwrap();
        fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
        let identity = TlsIdentity::from_files(&cert, &key).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(generated.cert.der().clone()).unwrap();
        let connector = |roots| {
            let config = ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
            TlsConnector::from(Arc::new(config))
        };
        Self {
            _files: files,
            identity,
            trusted: connector(roots),
            untrusted: connector(RootCertStore::empty()),
        }
    }
    async fn bind(&self, limit: u16) -> BrowserServer {
        let _allocation = LISTENER_OBSERVATION.write().await;
        BrowserServer::bind(
            "127.0.0.1:0".parse().unwrap(),
            self.identity.clone(),
            NonZeroU16::new(limit).unwrap(),
        )
        .await
        .unwrap()
    }
}
#[test]
fn independent_listener_observations_can_overlap() {
    // An owned coordinator isolates this overlap check from queued allocations
    // in other tests: Tokio's write-preferring lock must remain free to be fair.
    let listeners = ListenerObservation::const_new(());
    runtime().block_on(async {
        let _first = listeners.read().await;
        let mut second = std::pin::pin!(listeners.read());
        let observation =
            std::future::poll_fn(|cx| std::task::Poll::Ready(second.as_mut().poll(cx))).await;
        assert!(
            observation.is_ready(),
            "independent observations blocked each other"
        );
    });
}

#[test]
fn fixture_binding_waits_until_a_retired_listener_observation_finishes() {
    let fixture = Fixture::new();
    runtime().block_on(async {
        let retired = fixture.bind(1).await;
        let observation = LISTENER_OBSERVATION.read().await;
        drop(retired);
        let mut binding = std::pin::pin!(fixture.bind(1));
        let first_poll =
            std::future::poll_fn(|cx| std::task::Poll::Ready(binding.as_mut().poll(cx))).await;
        assert!(
            first_poll.is_pending(),
            "fixture rebound during observation"
        );
        drop(observation);
        let server = timeout(Duration::from_secs(1), binding)
            .await
            .expect("fixture binding did not resume after observation");
        assert_ne!(server.local_addr().unwrap().port(), 0);
    });
}

fn auth(owner: &StoreOwner, port: u16) -> (CredentialService, BrowserAuth) {
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
    let sessions = SessionService::new(credentials.clone(), Duration::from_secs(3600)).unwrap();
    let browser = BrowserAuth::new(
        sessions,
        &format!("https://taviolo.test:{port}"),
        NonZeroU32::new(6000).unwrap(),
        NonZeroU16::new(8).unwrap(),
    )
    .unwrap();
    (credentials, browser)
}
fn wire(method: &str, path: &str, port: u16, body: &str, cookie: Option<&str>) -> String {
    let mut request =
        format!("{method} {path} HTTP/1.1\r\nHost: taviolo.test:{port}\r\nConnection: close\r\n");
    if let Some(cookie) = cookie {
        request.push_str(&format!("Cookie: {cookie}\r\n"));
    }
    if matches!(method, "POST" | "DELETE") {
        request.push_str(&format!(
            "Origin: https://taviolo.test:{port}\r\nX-Taviolo-Request: 1\r\n"
        ));
    }
    if method == "POST" {
        request.push_str("Content-Type: application/json\r\n");
    }
    request.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    request
}
async fn request(
    connector: &TlsConnector,
    port: u16,
    hostname: &'static str,
    request: &str,
) -> Result<String, ()> {
    timeout(Duration::from_secs(5), async {
        let tcp = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|_| ())?;
        let mut tls = connector
            .connect(ServerName::try_from(hostname).unwrap(), tcp)
            .await
            .map_err(|_| ())?;
        tls.write_all(request.as_bytes()).await.map_err(|_| ())?;
        tls.flush().await.map_err(|_| ())?;
        let mut bytes = Vec::new();
        tls.take(32_768)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| ())?;
        String::from_utf8(bytes).map_err(|_| ())
    })
    .await
    .map_err(|_| ())?
}
fn value(response: &str) -> serde_json::Value {
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}
async fn join_server(task: tokio::task::JoinHandle<Result<(), ServerError>>) {
    timeout(Duration::from_secs(12), task)
        .await
        .expect("server did not stop")
        .unwrap()
        .unwrap();
}

#[test]
fn real_https_authentication_logout_revocation_and_owner_shutdown() {
    let fixture = Fixture::new();
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(root.path(), &ProvisioningKey::parse("tls-fixture").unwrap())
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    runtime().block_on(async {
        let server = fixture.bind(8).await;
        assert_eq!(format!("{server:?}"), "BrowserServer([REDACTED])");
        let port = server.local_addr().unwrap().port();
        let (credentials, browser) = auth(&owner, port);
        credentials
            .set_password(
                scope.principal,
                &LoginName::parse("user").unwrap(),
                0,
                Password::new(b"synthetic TLS password".to_vec()).unwrap(),
            )
            .await
            .unwrap();
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(server.serve_until(browser, async {
            let _ = stopped.await;
        }));
        let discovery = request(
            &fixture.trusted,
            port,
            "taviolo.test",
            &wire("GET", "/api", port, "", None),
        )
        .await
        .unwrap();
        assert!(discovery.starts_with("HTTP/1.1 200"));
        assert_eq!(value(&discovery)["local_password_setup_needed"], false);
        let login = r#"{"login_name":"user","password":"synthetic TLS password"}"#;
        let logged_in = request(
            &fixture.trusted,
            port,
            "taviolo.test",
            &wire("POST", "/api/v1/session", port, login, None),
        )
        .await
        .unwrap();
        assert!(logged_in.starts_with("HTTP/1.1 200"));
        assert_eq!(value(&logged_in)["authenticated"], true);
        let cookie_line = logged_in
            .lines()
            .find(|line| line.starts_with("set-cookie: "))
            .unwrap();
        let parsed =
            cookie::Cookie::parse(cookie_line.strip_prefix("set-cookie: ").unwrap()).unwrap();
        assert_eq!(parsed.secure(), Some(true));
        assert_eq!(parsed.http_only(), Some(true));
        assert_eq!(parsed.same_site(), Some(cookie::SameSite::Strict));
        assert_eq!(parsed.path(), Some("/"));
        assert_eq!(parsed.domain(), None);
        let cookie = format!("{}={}", parsed.name(), parsed.value());
        assert!(!value(&logged_in).to_string().contains(parsed.value()));
        let status = wire("GET", "/api/v1/session", port, "", Some(&cookie));
        assert_eq!(
            value(
                &request(&fixture.trusted, port, "taviolo.test", &status)
                    .await
                    .unwrap()
            )["authenticated"],
            true
        );
        let logout = request(
            &fixture.trusted,
            port,
            "taviolo.test",
            &wire("DELETE", "/api/v1/session", port, "", Some(&cookie)),
        )
        .await
        .unwrap();
        assert!(logout.starts_with("HTTP/1.1 204"));
        assert_eq!(
            value(
                &request(&fixture.trusted, port, "taviolo.test", &status)
                    .await
                    .unwrap()
            )["authenticated"],
            false
        );
        let logged_in = request(
            &fixture.trusted,
            port,
            "taviolo.test",
            &wire("POST", "/api/v1/session", port, login, None),
        )
        .await
        .unwrap();
        let cookie = logged_in
            .lines()
            .find(|line| line.starts_with("set-cookie: "))
            .unwrap()
            .strip_prefix("set-cookie: ")
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        credentials
            .revoke_password(scope.principal, 1)
            .await
            .unwrap();
        assert_eq!(
            value(
                &request(
                    &fixture.trusted,
                    port,
                    "taviolo.test",
                    &wire("GET", "/api/v1/session", port, "", Some(cookie))
                )
                .await
                .unwrap()
            )["authenticated"],
            false
        );
        stop.send(()).unwrap();
        join_server(task).await;
        assert!(
            TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
                .await
                .is_err()
        );
        assert!(
            StoreOwner::open(root.path(), NonZeroU16::new(1).unwrap()).is_err(),
            "native owner released before shutdown"
        );
        owner.shutdown().await.unwrap();
        StoreOwner::open(root.path(), NonZeroU16::new(1).unwrap())
            .unwrap()
            .shutdown()
            .await
            .unwrap();
    });
}

#[test]
fn tls_verification_and_plaintext_denial_do_not_stop_the_listener() {
    let fixture = Fixture::new();
    let root = tempfile::tempdir().unwrap();
    taviolo_runtime::persistence::prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime().block_on(async {
        let server = fixture.bind(8).await;
        let port = server.local_addr().unwrap().port();
        let (_, browser) = auth(&owner, port);
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(server.serve_until(browser, async {
            let _ = stopped.await;
        }));
        let wire = wire("GET", "/api", port, "", None);
        assert!(
            request(&fixture.trusted, port, "wrong.test", &wire)
                .await
                .is_err()
        );
        assert!(
            request(&fixture.untrusted, port, "taviolo.test", &wire)
                .await
                .is_err()
        );
        let mut plaintext = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        plaintext.write_all(wire.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        let _ = timeout(Duration::from_secs(2), plaintext.read_to_end(&mut response))
            .await
            .unwrap();
        assert!(!response.windows(5).any(|part| part == b"HTTP/"));
        let valid = request(&fixture.trusted, port, "taviolo.test", &wire)
            .await
            .unwrap();
        assert_eq!(value(&valid)["local_password_setup_needed"], true);
        let wrong_host = wire.replace(&format!("Host: taviolo.test:{port}"), "Host: other.test");
        assert!(
            request(&fixture.trusted, port, "taviolo.test", &wrong_host)
                .await
                .unwrap()
                .starts_with("HTTP/1.1 403")
        );
        stop.send(()).unwrap();
        join_server(task).await;
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn connection_capacity_recovers_and_cancelled_serving_closes_owned_sockets() {
    let fixture = Fixture::new();
    let root = tempfile::tempdir().unwrap();
    taviolo_runtime::persistence::prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime().block_on(async {
        let server = fixture.bind(1).await;
        let port = server.local_addr().unwrap().port();
        // Coordinate before starting network activity, outside its deadlines.
        let observation = LISTENER_OBSERVATION.read().await;
        let (_, browser) = auth(&owner, port);
        let task = tokio::spawn(server.serve_until(browser, std::future::pending()));
        let mut pending = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        pending.write_all(&[0x16]).await.unwrap();
        let probe = wire("GET", "/api", port, "", None);
        let mut rejected = false;
        for _ in 0..10 {
            if request(&fixture.trusted, port, "taviolo.test", &probe)
                .await
                .is_err()
            {
                rejected = true;
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            rejected,
            "connection admission exceeded its configured bound"
        );
        drop(pending);
        let mut recovered = false;
        for _ in 0..20 {
            if let Ok(response) = request(&fixture.trusted, port, "taviolo.test", &probe).await {
                assert!(response.starts_with("HTTP/1.1 200"));
                recovered = true;
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(recovered, "connection admission did not recover");
        let pending = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let mut pending = fixture
            .trusted
            .connect(ServerName::try_from("taviolo.test").unwrap(), pending)
            .await
            .unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        let mut buffer = [0; 8];
        let closed = timeout(Duration::from_secs(2), pending.read(&mut buffer))
            .await
            .unwrap();
        assert!(
            matches!(closed, Ok(0) | Err(_)),
            "accepted socket survived serving cancellation"
        );
        assert!(
            TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
                .await
                .is_err()
        );
        drop(observation);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn shutdown_stops_accepting_before_draining_an_existing_tls_request() {
    let fixture = Fixture::new();
    let root = tempfile::tempdir().unwrap();
    taviolo_runtime::persistence::prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime().block_on(async {
        let server = fixture.bind(8).await;
        let port = server.local_addr().unwrap().port();
        // Coordinate before starting network activity, outside its deadlines.
        let allocation = LISTENER_OBSERVATION.read().await;
        let (_, browser) = auth(&owner, port);
        let (stop, stopped) = oneshot::channel();
        let (observed, observation) = oneshot::channel();
        let task = tokio::spawn(server.serve_until(browser, async {
            let _ = stopped.await;
            let _ = observed.send(());
        }));
        let tcp = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let mut tls = fixture
            .trusted
            .connect(ServerName::try_from("taviolo.test").unwrap(), tcp)
            .await
            .unwrap();
        tls.write_all(format!("GET /api HTTP/1.1\r\nHost: taviolo.test:{port}\r\n").as_bytes())
            .await
            .unwrap();
        tls.flush().await.unwrap();
        stop.send(()).unwrap();
        timeout(Duration::from_secs(1), observation)
            .await
            .unwrap()
            .unwrap();
        let new_connection = timeout(
            Duration::from_secs(4),
            TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)),
        )
        .await
        .expect("listener closure could not be observed");
        assert!(
            new_connection.is_err(),
            "listener remained bound during drain"
        );
        drop(allocation);
        tls.write_all(b"Connection: close\r\n\r\n").await.unwrap();
        tls.flush().await.unwrap();
        let mut bytes = Vec::new();
        timeout(Duration::from_secs(3), tls.read_to_end(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        let response = String::from_utf8(bytes).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        assert_eq!(value(&response)["local_password_setup_needed"], true);
        join_server(task).await;
        assert!(StoreOwner::open(root.path(), NonZeroU16::new(1).unwrap()).is_err());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn native_http_parser_and_router_bounds_apply_over_verified_tls() {
    let fixture = Fixture::new();
    let root = tempfile::tempdir().unwrap();
    taviolo_runtime::persistence::prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime().block_on(async {
        let server = fixture.bind(8).await;
        let port = server.local_addr().unwrap().port();
        let (_, browser) = auth(&owner, port);
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(server.serve_until(browser, async {
            let _ = stopped.await;
        }));
        let excessive_headers = format!(
            "GET /api HTTP/1.1\r\nHost: taviolo.test:{port}\r\n{}\r\n",
            (0..40)
                .map(|index| format!("X-Test-{index}: value\r\n"))
                .collect::<String>()
        );
        assert!(
            request(&fixture.trusted, port, "taviolo.test", &excessive_headers)
                .await
                .unwrap()
                .starts_with("HTTP/1.1 431")
        );
        let excessive_bytes = format!(
            "GET /api HTTP/1.1\r\nHost: taviolo.test:{port}\r\nX-Test: {}\r\n\r\n",
            "x".repeat(20_000)
        );
        assert!(
            request(&fixture.trusted, port, "taviolo.test", &excessive_bytes)
                .await
                .unwrap()
                .starts_with("HTTP/1.1 431")
        );
        let too_large = wire("POST", "/api/v1/session", port, &"x".repeat(9000), None);
        assert!(
            request(&fixture.trusted, port, "taviolo.test", &too_large)
                .await
                .unwrap()
                .starts_with("HTTP/1.1 413")
        );
        let cross_origin = wire("POST", "/api/v1/session", port, "{}", None).replace(
            &format!("Origin: https://taviolo.test:{port}"),
            "Origin: https://other.test",
        );
        assert!(
            request(&fixture.trusted, port, "taviolo.test", &cross_origin)
                .await
                .unwrap()
                .starts_with("HTTP/1.1 403")
        );
        let one = wire("GET", "/api", port, "", None);
        let pipelined = request(
            &fixture.trusted,
            port,
            "taviolo.test",
            &format!("{one}{one}"),
        )
        .await
        .unwrap();
        assert_eq!(pipelined.matches("HTTP/1.1 ").count(), 1);
        stop.send(()).unwrap();
        join_server(task).await;
        owner.shutdown().await.unwrap();
    });
}

#[cfg(unix)]
#[test]
fn unix_tls_fifo_is_rejected_without_waiting_for_a_writer() {
    let root = tempfile::tempdir().unwrap();
    let fifo = root.path().join("identity.fifo");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(
        TlsIdentity::from_files(&fifo, &fifo).unwrap_err(),
        TlsError::NotRegularFile
    );
}

#[test]
fn invalid_limits_and_bind_conflicts_have_fixed_value_free_errors() {
    let fixture = Fixture::new();
    runtime().block_on(async {
        let error = BrowserServer::bind(
            "127.0.0.1:0".parse().unwrap(),
            fixture.identity.clone(),
            NonZeroU16::new(1025).unwrap(),
        )
        .await
        .unwrap_err();
        assert_eq!(error, ServerError::InvalidLimits);
        assert!(error.source().is_none());
        let server = fixture.bind(1).await;
        let address = server.local_addr().unwrap();
        let error = BrowserServer::bind(
            address,
            fixture.identity.clone(),
            NonZeroU16::new(1).unwrap(),
        )
        .await
        .unwrap_err();
        assert_eq!(error, ServerError::Bind);
        assert!(error.source().is_none());
        assert!(!format!("{error:?}: {error}").contains(&address.to_string()));
        drop(server);
        BrowserServer::bind(
            address,
            fixture.identity.clone(),
            NonZeroU16::new(1).unwrap(),
        )
        .await
        .unwrap();
    });
}
