use std::{
    io::{Read, Write},
    num::{NonZeroU16, NonZeroU32},
    path::PathBuf,
    process::{Command, Output, Stdio},
    time::Duration,
};
use taviolo_runtime::{
    adapters::sources::{
        feeds::FeedLimits,
        opds::{Opds12Bounds, Opds12Limits, OpdsLimits},
    },
    configuration::BootstrapConfig,
    execution::{native, source_observations::SourceObservationContext},
    persistence::{
        acquisitions::*,
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        local_profiles::ProfileResolutionContext,
        recurring_interests::RecurringInterestContext,
        store::StoreOwner,
    },
    sources::http::{
        FeedRunFailureDisposition, HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy,
        PinnedOrigin,
    },
};
use wait_timeout::ChildExt;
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
        panic!("source run CLI fixture deadline")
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
    assert_eq!(out.status.code(), Some(0), "source run command succeeds");
    assert!(out.stderr.is_empty());
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(!s.contains("source.example.test") && !s.contains("private-original"));
    s
}
struct Fixture {
    _directory: tempfile::TempDir,
    root: PathBuf,
    path: PathBuf,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
    schedule: IntervalScheduleRef,
    context: RecurringInterestContext,
}
impl Fixture {
    fn new(family: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("source-run-owned-fixture").unwrap(),
        )
        .unwrap();
        let path = directory.path().join("operator.json");
        std::fs::write(
            &path,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":8}),
            )
            .unwrap(),
        )
        .unwrap();
        let cfg = BootstrapConfig::from_file(&path).unwrap();
        native::set_download_grant(&cfg, scope, true).unwrap();
        let identity = native::DiscoverySourceIdentityInput::from_reader(
            br#"{"namespace":"run-command-fixture","identifier":"private-original-source"}"#
                .as_slice(),
        )
        .unwrap();
        let source = native::register_discovery_source(&cfg, scope, &identity)
            .unwrap()
            .source
            .id;
        let profile = native::DiscoveryProfileDesiredInput::from_reader(
            br#"{"key":"private-profile","parallelism":2,"discovery":{}}"#.as_slice(),
        )
        .unwrap();
        native::revise_discovery_profile(&cfg, scope.library, 0, &profile).unwrap();
        let desired=serde_json::json!({"key":"private-interest","source":source.get(),"profile":{"key":"private-profile","revision":1},"enabled":true,"discovery":{}}).to_string();
        let interest = native::revise_recurring_interest(
            &cfg,
            scope,
            0,
            &native::RecurringInterestDesiredInput::from_reader(desired.as_bytes()).unwrap(),
        )
        .unwrap()
        .snapshot
        .interest
        .id;
        let explanation=native::DiscoveryProfileExplanationInput::from_reader(br#"{"key":"private-profile","context":{"default_parallelism":2,"default_discovery":{"cadence":{"interval_seconds":60,"catch_up":"all"},"recurring_item_limit":4,"initial_backfill":{"kind":"disabled"},"order":"oldest_observed"},"bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}}}"#.as_slice()).unwrap();
        let explained =
            native::explain_discovery_profile(&cfg, scope.library, 1, &explanation).unwrap();
        let context = RecurringInterestContext {
            parallelism: ProfileResolutionContext {
                default_parallelism: 2,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
            default_discovery: explained.policy,
            group_discovery: Default::default(),
            operation_discovery: Default::default(),
            discovery_bounds: explained.bounds,
        };
        let name = native::IntervalScheduleNameInput::from_reader(
            br#"{"key":"private-schedule"}"#.as_slice(),
        )
        .unwrap();
        let schedule = native::revise_interval_schedule(
            &cfg,
            scope,
            &name,
            0,
            IntervalPolicy::new(
                100,
                NonZeroU32::new(60).unwrap(),
                IntervalCatchUp::All,
                NonZeroU32::new(4).unwrap(),
            )
            .unwrap(),
        )
        .unwrap()
        .schedule
        .reference;
        let owner = StoreOwner::open(&root, NonZeroU16::new(16).unwrap()).unwrap();
        let runtime = runtime();
        {
            let c = owner.client();
            match family {
                "feed" => {
                    runtime
                        .block_on(c.bind_recurring_feed_schedule(
                            scope.principal,
                            scope.library,
                            true,
                            interest,
                            schedule.schedule,
                        ))
                        .unwrap();
                }
                "opds2" => {
                    runtime
                        .block_on(c.bind_recurring_opds2_schedule(
                            scope.principal,
                            scope.library,
                            true,
                            interest,
                            schedule.schedule,
                        ))
                        .unwrap();
                }
                _ => {
                    runtime
                        .block_on(c.bind_recurring_opds12_schedule(
                            scope.principal,
                            scope.library,
                            true,
                            interest,
                            schedule.schedule,
                        ))
                        .unwrap();
                }
            }
        }
        runtime.block_on(owner.shutdown()).unwrap();
        Self {
            _directory: directory,
            root,
            path,
            scope,
            source,
            schedule,
            context,
        }
    }
    fn call_as(
        &self,
        scope: ProvisionedScope,
        family: &str,
        observation: bool,
        run: u64,
    ) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_taviolo"));
        c.arg(format!(
            "inspect-{family}-source-run{}",
            if observation { "-observation" } else { "" }
        ))
        .arg("--config")
        .arg(&self.path)
        .arg("--principal")
        .arg(scope.principal.0.to_string())
        .arg("--library")
        .arg(scope.library.0.to_string())
        .arg("--run")
        .arg(run.to_string());
        finish(c, "", true)
    }
    fn call(&self, family: &str, observation: bool, run: u64) -> String {
        success(self.call_as(self.scope, family, observation, run))
    }
    fn reject_scope_and_grant(&self, family: &str, run: u64) {
        let other = provision_local_scope(
            &self.root,
            &ProvisioningKey::parse("other-run-scope").unwrap(),
        )
        .unwrap();
        let cfg = BootstrapConfig::from_file(&self.path).unwrap();
        native::set_download_grant(&cfg, other, true).unwrap();
        for observation in [false, true] {
            let out = self.call_as(other, family, observation, run);
            if out.status.success() {
                assert!(
                    String::from_utf8(out.stdout)
                        .unwrap()
                        .contains("found false")
                );
            } else {
                assert!(out.stdout.is_empty());
            }
        }
        native::set_download_grant(&cfg, self.scope, false).unwrap();
        for observation in [false, true] {
            let out = self.call_as(self.scope, family, observation, run);
            assert!(!out.status.success() && out.stdout.is_empty());
            assert!(
                !String::from_utf8(out.stderr)
                    .unwrap()
                    .contains("private-original")
            );
        }
        native::set_download_grant(&cfg, self.scope, true).unwrap();
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}
// This producer is synthetic, loopback-only and positively joined; inspection never contacts it.
struct Producer {
    address: std::net::SocketAddr,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    requests: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Producer {
    fn new(body: &'static [u8]) -> Self {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(AtomicUsize::new(0));
        let s = stop.clone();
        let r = requests.clone();
        let thread = std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        socket
                            .set_write_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let mut request = Vec::new();
                        let mut byte = [0];
                        while !request.ends_with(b"\r\n\r\n") {
                            assert!(request.len() < 8192);
                            socket.read_exact(&mut byte).unwrap();
                            request.push(byte[0]);
                        }
                        r.fetch_add(1, Ordering::SeqCst);
                        write!(
                            socket,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .unwrap();
                        socket.write_all(body).unwrap();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(e) => panic!("owned producer failed: {e}"),
                }
            }
        });
        Self {
            address,
            stop,
            requests,
            thread: Some(thread),
        }
    }
    fn count(&self) -> usize {
        self.requests.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn source(&self) -> HttpSourceOwner {
        let origin = format!("http://owned-source-run.test:{}", self.address.port());
        HttpSourceOwner::new(
            NetworkPolicy::new(
                &[self.address.port()],
                vec![PinnedOrigin::new(&origin, &[self.address.ip()]).unwrap()],
            )
            .unwrap(),
            HttpTrust::bundled().unwrap(),
            HttpLimits::new(
                NonZeroU16::new(2).unwrap(),
                Duration::from_secs(2),
                Duration::from_secs(2),
                Duration::from_secs(10),
                4,
            )
            .unwrap(),
            HttpDns::system(),
        )
        .unwrap()
    }
    fn uri(&self) -> String {
        format!(
            "http://owned-source-run.test:{}/private-original",
            self.address.port()
        )
    }
}
impl Drop for Producer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
    }
}

#[test]
fn feed_run_and_observation_cold_metadata_preserve_original_and_never_repeat_http() {
    let producer=Producer::new(br#"<rss version="2.0"><channel><item><guid>owned-item</guid><enclosure url="/media" type="audio/ogg" length="4"/></item></channel></rss>"#);
    let f = Fixture::new("feed");
    let runtime = runtime();
    let owner = StoreOwner::open(&f.root, NonZeroU16::new(16).unwrap()).unwrap();
    let c = owner.client();
    let configuration = runtime
        .block_on(c.revise_feed_source_configuration(
            f.scope.principal,
            f.scope.library,
            true,
            f.source,
            0,
            FeedSourceConfigurationInput {
                document: SourceUri::from_owned(producer.uri()).unwrap(),
                limits: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
            },
        ))
        .unwrap()
        .configuration
        .reference;
    let input = RecurringFeedRunInput {
        schedule: f.schedule,
        previous: None,
        observed_at: 100,
        interest_revision: 1,
        configuration,
        alias: None,
        context: f.context,
        adapter: FeedRunAdapter::RssAtomV1,
        max_attempts: NonZeroU32::new(2).unwrap(),
    };
    let original = runtime
        .block_on(c.plan_next_recurring_feed_run(f.scope.principal, f.scope.library, true, input))
        .unwrap()
        .unwrap()
        .record;
    runtime.block_on(owner.shutdown()).unwrap();
    let ready = f.call("feed", false, original.id.get());
    assert!(
        ready.contains("mode observe")
            && ready.contains("configuration-revision 1")
            && ready.contains("state ready, not-before 100")
            && ready.contains("attempts 0")
    );
    assert!(
        f.call("feed", true, original.id.get())
            .contains("found false")
    );
    assert!(
        f.call("feed", false, i64::MAX as u64)
            .contains("found false")
    );
    assert_eq!(producer.count(), 0);
    let owner = StoreOwner::open(&f.root, NonZeroU16::new(16).unwrap()).unwrap();
    let http = producer.source();
    let mut host = SourceObservationContext::new(
        &owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let observed = host
        .plan_and_observe_feed(
            input,
            FeedRunClaimLimits {
                max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap(),
                feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
            },
            FeedRunFailureDisposition::Fail,
            |_| DiscoveryEligibility::Undetermined,
        )
        .unwrap()
        .unwrap();
    assert!(observed.plan.replayed);
    drop(host);
    http.shutdown().unwrap();
    assert_eq!(producer.count(), 1);
    runtime
        .block_on(
            owner.client().revise_feed_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.source,
                1,
                FeedSourceConfigurationInput {
                    document: SourceUri::from_owned(
                        "https://later-source.example.test/private-later".into(),
                    )
                    .unwrap(),
                    limits: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
                },
            ),
        )
        .unwrap();
    runtime.block_on(owner.shutdown()).unwrap();
    let run = f.call("feed", false, original.id.get());
    assert!(
        run.contains("state completed")
            && run.contains("attempts 1")
            && run.contains("configuration-revision 1")
    );
    let receipt = f.call("feed", true, original.id.get());
    assert!(
        receipt.contains("generation 1")
            && receipt.contains("status 200")
            && receipt.contains("redirects 0")
            && receipt.contains("configuration-revision 1")
    );
    assert!(
        !receipt.contains("owned-source-run.test")
            && !run.contains("private-interest")
            && !run.contains("private-profile")
    );
    assert_eq!(f.call("feed", false, original.id.get()), run);
    assert_eq!(f.call("feed", true, original.id.get()), receipt);
    assert_eq!(producer.count(), 1);
    f.reject_scope_and_grant("feed", original.id.get());
    assert_eq!(f.call("feed", true, original.id.get()), receipt);
    assert_eq!(producer.count(), 1);
}

#[test]
fn opds2_run_and_observation_cold_metadata_preserve_original_and_never_repeat_http() {
    let producer=Producer::new(br#"{"metadata":{"title":"Owned catalog"},"links":[{"rel":"self","href":"./original","type":"application/opds+json"}],"publications":[]}"#);
    let f = Fixture::new("opds2");
    let runtime = runtime();
    let owner = StoreOwner::open(&f.root, NonZeroU16::new(16).unwrap()).unwrap();
    let c = owner.client();
    let configuration = runtime
        .block_on(c.revise_opds2_source_configuration(
            f.scope.principal,
            f.scope.library,
            true,
            f.source,
            0,
            Opds2SourceConfigurationInput {
                document: SourceUri::from_owned(producer.uri()).unwrap(),
                limits: OpdsLimits::new(65536, 64, 16, 4096, 32, 8192).unwrap(),
            },
        ))
        .unwrap()
        .configuration
        .reference;
    let input = RecurringOpds2RunInput {
        schedule: f.schedule,
        previous: None,
        observed_at: 100,
        interest_revision: 1,
        configuration,
        alias: None,
        context: f.context,
        adapter: Opds2RunAdapter::Opds2V1,
        max_attempts: NonZeroU32::new(2).unwrap(),
    };
    let original = runtime
        .block_on(c.plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input))
        .unwrap()
        .unwrap()
        .record;
    runtime.block_on(owner.shutdown()).unwrap();
    let ready = f.call("opds2", false, original.id.get());
    assert!(
        ready.contains("mode observe")
            && ready.contains("configuration-revision 1")
            && ready.contains("state ready, not-before 100")
            && ready.contains("attempts 0")
    );
    assert!(
        f.call("opds2", true, original.id.get())
            .contains("found false")
    );
    assert!(
        f.call("opds2", false, i64::MAX as u64)
            .contains("found false")
    );
    assert_eq!(producer.count(), 0);
    let owner = StoreOwner::open(&f.root, NonZeroU16::new(16).unwrap()).unwrap();
    let http = producer.source();
    let mut host = SourceObservationContext::new(
        &owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let observed = host
        .plan_and_observe_opds2(
            input,
            Opds2RunClaimLimits {
                max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap(),
                opds: OpdsLimits::new(65536, 64, 16, 4096, 32, 8192).unwrap(),
            },
            Opds2RunFailureDisposition::Fail,
        )
        .unwrap()
        .unwrap();
    assert!(observed.plan.replayed);
    drop(host);
    http.shutdown().unwrap();
    assert_eq!(producer.count(), 1);
    runtime
        .block_on(
            owner.client().revise_opds2_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.source,
                1,
                Opds2SourceConfigurationInput {
                    document: SourceUri::from_owned(
                        "https://later-source.example.test/private-later".into(),
                    )
                    .unwrap(),
                    limits: OpdsLimits::new(65536, 64, 16, 4096, 32, 8192).unwrap(),
                },
            ),
        )
        .unwrap();
    runtime.block_on(owner.shutdown()).unwrap();
    let run = f.call("opds2", false, original.id.get());
    assert!(
        run.contains("state completed")
            && run.contains("attempts 1")
            && run.contains("configuration-revision 1")
    );
    let receipt = f.call("opds2", true, original.id.get());
    assert!(
        receipt.contains("generation 1")
            && receipt.contains("status 200")
            && receipt.contains("redirects 0")
            && receipt.contains("configuration-revision 1")
    );
    assert!(
        !receipt.contains("owned-source-run.test")
            && !run.contains("private-interest")
            && !run.contains("private-profile")
    );
    assert_eq!(f.call("opds2", false, original.id.get()), run);
    assert_eq!(f.call("opds2", true, original.id.get()), receipt);
    assert_eq!(producer.count(), 1);
    f.reject_scope_and_grant("opds2", original.id.get());
    assert_eq!(f.call("opds2", true, original.id.get()), receipt);
    assert_eq!(producer.count(), 1);
}

#[test]
fn opds12_run_and_observation_cold_metadata_preserve_original_and_never_repeat_http() {
    let producer=Producer::new(br#"<feed xmlns="http://www.w3.org/2005/Atom"><id>urn:owned:feed</id><title>Owned source</title><updated>2026-12-01T00:00:00Z</updated></feed>"#);
    let f = Fixture::new("opds12");
    let runtime = runtime();
    let owner = StoreOwner::open(&f.root, NonZeroU16::new(16).unwrap()).unwrap();
    let c = owner.client();
    let configuration = runtime
        .block_on(
            c.revise_opds12_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.source,
                0,
                Opds12SourceConfigurationInput {
                    document: SourceUri::from_owned(producer.uri()).unwrap(),
                    limits: Opds12Limits::new(Opds12Bounds {
                        bytes: 65536,
                        entries: 64,
                        depth: 16,
                        text: 4096,
                        links: 32,
                        events: 8192,
                        attributes: 32,
                        namespaces: 256,
                    })
                    .unwrap(),
                },
            ),
        )
        .unwrap()
        .configuration
        .reference;
    let input = RecurringOpds12RunInput {
        schedule: f.schedule,
        previous: None,
        observed_at: 100,
        interest_revision: 1,
        configuration,
        alias: None,
        context: f.context,
        adapter: Opds12RunAdapter::Opds12V1,
        max_attempts: NonZeroU32::new(2).unwrap(),
    };
    let original = runtime
        .block_on(c.plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input))
        .unwrap()
        .unwrap()
        .record;
    runtime.block_on(owner.shutdown()).unwrap();
    let ready = f.call("opds12", false, original.id.get());
    assert!(
        ready.contains("mode observe")
            && ready.contains("configuration-revision 1")
            && ready.contains("state ready, not-before 100")
            && ready.contains("attempts 0")
    );
    assert!(
        f.call("opds12", true, original.id.get())
            .contains("found false")
    );
    assert!(
        f.call("opds12", false, i64::MAX as u64)
            .contains("found false")
    );
    assert_eq!(producer.count(), 0);
    let owner = StoreOwner::open(&f.root, NonZeroU16::new(16).unwrap()).unwrap();
    let http = producer.source();
    let mut host = SourceObservationContext::new(
        &owner,
        &http,
        &runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let observed = host
        .plan_and_observe_opds12(
            input,
            Opds12RunClaimLimits {
                max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap(),
                opds: Opds12Limits::new(Opds12Bounds {
                    bytes: 65536,
                    entries: 64,
                    depth: 16,
                    text: 4096,
                    links: 32,
                    events: 8192,
                    attributes: 32,
                    namespaces: 256,
                })
                .unwrap(),
            },
            Opds12RunFailureDisposition::Fail,
        )
        .unwrap()
        .unwrap();
    assert!(observed.plan.replayed);
    drop(host);
    http.shutdown().unwrap();
    assert_eq!(producer.count(), 1);
    runtime
        .block_on(
            owner.client().revise_opds12_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.source,
                1,
                Opds12SourceConfigurationInput {
                    document: SourceUri::from_owned(
                        "https://later-source.example.test/private-later".into(),
                    )
                    .unwrap(),
                    limits: Opds12Limits::new(Opds12Bounds {
                        bytes: 65536,
                        entries: 64,
                        depth: 16,
                        text: 4096,
                        links: 32,
                        events: 8192,
                        attributes: 32,
                        namespaces: 256,
                    })
                    .unwrap(),
                },
            ),
        )
        .unwrap();
    runtime.block_on(owner.shutdown()).unwrap();
    let run = f.call("opds12", false, original.id.get());
    assert!(
        run.contains("state completed")
            && run.contains("attempts 1")
            && run.contains("configuration-revision 1")
    );
    let receipt = f.call("opds12", true, original.id.get());
    assert!(
        receipt.contains("generation 1")
            && receipt.contains("status 200")
            && receipt.contains("redirects 0")
            && receipt.contains("configuration-revision 1")
    );
    assert!(
        !receipt.contains("owned-source-run.test")
            && !run.contains("private-interest")
            && !run.contains("private-profile")
    );
    assert_eq!(f.call("opds12", false, original.id.get()), run);
    assert_eq!(f.call("opds12", true, original.id.get()), receipt);
    assert_eq!(producer.count(), 1);
    f.reject_scope_and_grant("opds12", original.id.get());
    assert_eq!(f.call("opds12", true, original.id.get()), receipt);
    assert_eq!(producer.count(), 1);
}
