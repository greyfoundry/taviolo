use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use std::time::Duration;
use taviolo_core::security::Action;
use taviolo_runtime::{
    content::LocalContent,
    execution::http::{
        HttpExecutionControl, HttpExecutionEvent, HttpExecutionLimits, HttpExecutionOutput,
        run_http,
    },
    persistence::{
        acquisitions::{AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest, SourceUri},
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
    sources::http::{HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy, PinnedOrigin},
};

#[path = "support/http_source.rs"]
#[allow(dead_code)]
mod support;
use support::{Fixture, Reply, response};

fn number(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap()
}
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
fn setup(root: &std::path::Path) -> (ProvisionedScope, StoreOwner) {
    let scope = provision_local_scope(root, &ProvisioningKey::parse("execution").unwrap()).unwrap();
    let owner = StoreOwner::open(root, number(128)).unwrap();
    block_on(async {
        for action in [Action::CreateJob, Action::ReadCatalogue] {
            owner
                .client()
                .grant_local_action(scope.principal, scope.library, action)
                .await
                .unwrap();
        }
    });
    (scope, owner)
}
fn source(fixture: &Fixture, hosts: &[&str], workers: u16) -> HttpSourceOwner {
    let pins = hosts
        .iter()
        .map(|host| {
            PinnedOrigin::new(
                &format!("http://{host}:{}", fixture.address.port()),
                &[fixture.address.ip()],
            )
            .unwrap()
        })
        .collect();
    HttpSourceOwner::new(
        NetworkPolicy::new(&[fixture.address.port()], pins).unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            number(workers),
            Duration::from_secs(2),
            Duration::from_secs(5),
            Duration::from_secs(30),
            0,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap()
}
fn limits(workers: u16) -> HttpExecutionLimits {
    HttpExecutionLimits::new(
        number(workers),
        AcquisitionCapacity::new(number(workers), u64::from(workers) * 100).unwrap(),
        number(6),
        NonZeroU8::new(8).unwrap(),
        Duration::from_secs(1),
    )
    .unwrap()
}
fn admit(
    owner: &StoreOwner,
    scope: &ProvisionedScope,
    key: &str,
    uri: String,
    bytes: u64,
) -> taviolo_runtime::persistence::acquisitions::AcquisitionId {
    block_on(owner.client().admit_http_acquisition(
        scope.principal,
        scope.library,
        true,
        &AcquisitionKey::parse(key).unwrap(),
        HttpAcquisitionRequest::new(SourceUri::from_owned(uri).unwrap(), bytes, 3).unwrap(),
        NonZeroU32::new(64).unwrap(),
    ))
    .unwrap()
    .record
    .id
}
fn wait_for(mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while !ready() {
        assert!(std::time::Instant::now() < deadline, "fixture deadline");
        std::thread::sleep(Duration::from_millis(5));
    }
}
struct StopOnDrop(HttpExecutionControl);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

#[test]
fn joined_workers_reuse_bounded_contexts_and_store_real_offline_assets() {
    let fixture = Fixture::new(|_| Reply::Raw(response(200, "", b"joined worker bytes")));
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let mut jobs = Vec::new();
    for index in 0..12 {
        let host = if index % 2 == 0 {
            "first.test"
        } else {
            "second.test"
        };
        jobs.push(
            block_on(
                owner.client().admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse(&format!("file-{index}")).unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned(format!(
                            "http://{host}:{}/file-{index}",
                            fixture.address.port()
                        ))
                        .unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(32).unwrap(),
                ),
            )
            .unwrap()
            .record
            .id,
        );
    }
    let content = LocalContent::open(&owner, number(2), number(2)).unwrap();
    let source = source(&fixture, &["first.test", "second.test"], 2);
    let control = HttpExecutionControl::new();
    let (output, mut events) = HttpExecutionOutput::channel(number(4)).unwrap();
    let (report, assets) = std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let execution =
            threads.spawn(|| run_http(&content, source, limits(2), &control, output, true));
        let mut assets = Vec::new();
        let mut leases = Vec::new();
        while assets.len() < jobs.len() {
            let event = block_on(async {
                tokio::time::timeout(Duration::from_secs(10), events.recv()).await
            })
            .unwrap()
            .unwrap();
            if let HttpExecutionEvent::Finished { lease, result } = event {
                assert!(!leases.contains(&lease), "duplicate completion");
                leases.push(lease);
                let job = taviolo_runtime::persistence::acquisitions::AcquisitionId::from_u64(
                    lease.attempt().job.get() as u64,
                )
                .unwrap();
                assert!(jobs.contains(&job));
                assets.push((job, result.unwrap()));
            }
        }
        control.stop();
        (execution.join().unwrap(), assets)
    });
    assert_eq!(report.fault, None);
    assert_eq!(report.workers_started, 2);
    assert_eq!(report.claimed, 12);
    assert_eq!(report.stored, 12);
    assert_eq!(report.failed, 0);
    assert!(report.undelivered.is_empty());
    assert!(report.uncertain.is_empty());
    assert_eq!(fixture.requests().len(), 12);
    drop(fixture);
    for (job, asset) in assets {
        assert_eq!(
            content
                .acquisition_result(scope.principal, scope.library, job, true)
                .unwrap()
                .unwrap()
                .sha256,
            asset.sha256
        );
        let mut read = content
            .open_asset(scope.principal, scope.library, asset.id, true)
            .unwrap();
        let mut bytes = Vec::new();
        while let Some(chunk) = read.next_chunk().unwrap() {
            bytes.extend_from_slice(chunk.bytes());
        }
        assert_eq!(bytes, b"joined worker bytes");
        drop(read);
        assert_eq!(
            content
                .verify_asset(scope.principal, scope.library, asset.id, true)
                .unwrap()
                .asset
                .sha256,
            asset.sha256
        );
    }
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn full_observation_queue_pauses_new_claims_and_stop_does_not_wait_for_its_consumer() {
    let fixture = Fixture::new(|_| Reply::Raw(response(200, "", b"bounded")));
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let mut jobs = Vec::new();
    for index in 0..8 {
        jobs.push(
            block_on(
                owner.client().admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse(&format!("backpressure-{index}")).unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned(format!(
                            "http://first.test:{}/{index}",
                            fixture.address.port()
                        ))
                        .unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(32).unwrap(),
                ),
            )
            .unwrap()
            .record
            .id,
        );
    }
    let content = LocalContent::open(&owner, number(1), number(1)).unwrap();
    let source = source(&fixture, &["first.test"], 1);
    let control = HttpExecutionControl::new();
    let (output, events) = HttpExecutionOutput::channel(number(1)).unwrap();
    std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let execution =
            threads.spawn(|| run_http(&content, source, limits(1), &control, output, true));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while events.is_empty() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        // Leave the receiver alive and full across another configured scan deadline.
        std::thread::sleep(Duration::from_millis(1200));
        let attempts: u32 = jobs
            .iter()
            .map(|job| {
                block_on(owner.client().inspect_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    *job,
                ))
                .unwrap()
                .unwrap()
                .snapshot
                .attempts
            })
            .sum();
        assert_eq!(
            attempts, 1,
            "a full observer queue must pause new admission"
        );
        control.stop();
        let report = execution.join().unwrap();
        assert_eq!(report.fault, None);
        assert_eq!(report.claimed, 1);
        assert_eq!(report.stored, 1);
    });
    assert_eq!(fixture.requests().len(), 1);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn held_host_does_not_hoard_claims_and_stopped_partials_remain_charged_across_runs() {
    use taviolo_runtime::{
        content::PartialDisposition, persistence::acquisitions::SelectionPressure,
    };
    let (_gate, held) = tokio::sync::watch::channel(false);
    let fixture = Fixture::new(move |request| {
        if request.starts_with(b"GET /fast ") {
            Reply::Raw(response(200, "", b"fast"))
        } else {
            Reply::Hold {
                prefix: b"HTTP/1.1 200 Fixture\r\nContent-Length: 15\r\n\r\npartial".to_vec(),
                suffix: b"-content".to_vec(),
                gate: held.clone(),
            }
        }
    });
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let first = admit(
        &owner,
        &scope,
        "held",
        format!("http://first.test:{}/held", fixture.address.port()),
        100,
    );
    let deferred = admit(
        &owner,
        &scope,
        "deferred",
        format!("http://first.test:{}/later", fixture.address.port()),
        100,
    );
    let fast = admit(
        &owner,
        &scope,
        "fast",
        format!("http://second.test:{}/fast", fixture.address.port()),
        100,
    );
    let content = LocalContent::open(&owner, number(2), number(2)).unwrap();
    let control = HttpExecutionControl::new();
    let (output, mut events) = HttpExecutionOutput::channel(number(4)).unwrap();
    let report = std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let source = source(&fixture, &["first.test", "second.test"], 2);
        let execution =
            threads.spawn(|| run_http(&content, source, limits(2), &control, output, true));
        loop {
            let event = block_on(async {
                tokio::time::timeout(Duration::from_secs(8), events.recv()).await
            })
            .unwrap()
            .unwrap();
            if let HttpExecutionEvent::Finished { lease, result } = event {
                assert_eq!(lease.attempt().job.get() as u64, fast.get());
                result.unwrap();
                break;
            }
        }
        wait_for(|| {
            std::fs::read_dir(root.path().join("content-v1/staging"))
                .unwrap()
                .any(|entry| std::fs::read(entry.unwrap().path()).unwrap().len() == 7)
        });
        assert_eq!(
            block_on(owner.client().inspect_acquisition(
                scope.principal,
                scope.library,
                true,
                deferred
            ))
            .unwrap()
            .unwrap()
            .snapshot
            .attempts,
            0
        );
        for _ in 0..32 {
            control.stop();
        }
        execution.join().unwrap()
    });
    assert_eq!(report.fault, None);
    assert_eq!((report.claimed, report.stored, report.failed), (2, 1, 1));
    let (lease, error) = match events.try_recv().unwrap() {
        HttpExecutionEvent::Finished { lease, result } => (lease, result.unwrap_err()),
        other => panic!("unexpected fixed event: {other:?}"),
    };
    assert_eq!(lease.attempt().job.get() as u64, first.get());
    assert!(matches!(
        error,
        taviolo_runtime::sources::http::HttpAcquisitionError::Source(
            taviolo_runtime::sources::http::HttpError::Cancelled
                | taviolo_runtime::sources::http::HttpError::Unavailable
        )
    ));
    assert_eq!(
        block_on(
            owner
                .client()
                .inspect_acquisition(scope.principal, scope.library, true, first)
        )
        .unwrap()
        .unwrap()
        .snapshot
        .state,
        taviolo_core::jobs::JobState::Running
    );
    content
        .reconcile_partial(lease, PartialDisposition::Fail)
        .unwrap();
    let partials = || {
        std::fs::read_dir(root.path().join("content-v1/staging"))
            .unwrap()
            .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(partials(), vec![b"partial".to_vec()]);
    let control = HttpExecutionControl::new();
    let (output, mut events) = HttpExecutionOutput::channel(number(2)).unwrap();
    let cap = HttpExecutionLimits::new(
        number(1),
        AcquisitionCapacity::new(number(1), 100).unwrap(),
        number(6),
        NonZeroU8::new(8).unwrap(),
        Duration::from_secs(1),
    )
    .unwrap();
    let report = std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let source = source(&fixture, &["first.test", "second.test"], 1);
        let execution = threads.spawn(|| run_http(&content, source, cap, &control, output, true));
        let event =
            block_on(async { tokio::time::timeout(Duration::from_secs(8), events.recv()).await })
                .unwrap()
                .unwrap();
        assert_eq!(
            event,
            HttpExecutionEvent::Pressure(SelectionPressure::Bytes)
        );
        control.stop();
        execution.join().unwrap()
    });
    assert_eq!(report.claimed, 0);
    assert_eq!(report.fault, None);
    assert_eq!(partials(), vec![b"partial".to_vec()]);
    assert_eq!(fixture.requests().len(), 2);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn one_source_failure_preserves_its_attempt_without_stopping_other_hosts() {
    use taviolo_runtime::sources::http::{HttpAcquisitionError, HttpError};
    let fixture = Fixture::new(|_| Reply::Raw(response(200, "", b"other source")));
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let denied = admit(
        &owner,
        &scope,
        "denied",
        format!("http://127.0.0.1:{}/untrusted", fixture.address.port()),
        100,
    );
    let allowed = admit(
        &owner,
        &scope,
        "allowed",
        format!("http://first.test:{}/allowed", fixture.address.port()),
        100,
    );
    let content = LocalContent::open(&owner, number(2), number(2)).unwrap();
    let control = HttpExecutionControl::new();
    let (output, mut events) = HttpExecutionOutput::channel(number(4)).unwrap();
    let report = std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let source = source(&fixture, &["first.test"], 2);
        let execution =
            threads.spawn(|| run_http(&content, source, limits(2), &control, output, true));
        let mut finished = 0;
        while finished < 2 {
            if let HttpExecutionEvent::Finished { lease, result } = block_on(async {
                tokio::time::timeout(Duration::from_secs(8), events.recv()).await
            })
            .unwrap()
            .unwrap()
            {
                if lease.attempt().job.get() as u64 == denied.get() {
                    assert_eq!(
                        result,
                        Err(HttpAcquisitionError::Source(HttpError::PolicyDenied))
                    );
                } else {
                    assert_eq!(lease.attempt().job.get() as u64, allowed.get());
                    result.unwrap();
                }
                finished += 1;
            }
        }
        control.stop();
        execution.join().unwrap()
    });
    assert_eq!(report.fault, None);
    assert_eq!((report.claimed, report.stored, report.failed), (2, 1, 1));
    assert_eq!(fixture.requests().len(), 1);
    assert!(
        content
            .acquisition_result(scope.principal, scope.library, denied, true)
            .unwrap()
            .is_none()
    );
    assert!(
        content
            .acquisition_result(scope.principal, scope.library, allowed, true)
            .unwrap()
            .is_some()
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn stopped_denied_closed_output_and_incompatible_contexts_admit_nothing() {
    use taviolo_runtime::execution::http::HttpExecutionError;
    let fixture = Fixture::new(|_| Reply::Raw(response(200, "", b"unused")));
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let job = admit(
        &owner,
        &scope,
        "never-claimed",
        format!("http://first.test:{}/file", fixture.address.port()),
        100,
    );
    let content = LocalContent::open(&owner, number(1), number(1)).unwrap();
    for case in 0..5 {
        let control = HttpExecutionControl::new();
        let (output, events) = HttpExecutionOutput::channel(number(1)).unwrap();
        if case == 0 {
            control.stop();
        }
        if case == 2 {
            drop(events);
        }
        let source = source(&fixture, &["first.test"], if case == 3 { 2 } else { 1 });
        let run_limits = limits(if case == 3 { 2 } else { 1 });
        let report = if case == 4 {
            block_on(async { run_http(&content, source, run_limits, &control, output, true) })
        } else {
            run_http(&content, source, run_limits, &control, output, case != 1)
        };
        assert_eq!(
            report.fault,
            match case {
                0 => None,
                1 => Some(HttpExecutionError::Denied),
                2 => Some(HttpExecutionError::OutputClosed),
                3 => Some(HttpExecutionError::InvalidLimits),
                _ => Some(HttpExecutionError::InvalidContext),
            }
        );
        assert_eq!(report.claimed, 0);
        assert_eq!(report.workers_started, 0);
    }
    assert_eq!(
        block_on(
            owner
                .client()
                .inspect_acquisition(scope.principal, scope.library, true, job)
        )
        .unwrap()
        .unwrap()
        .snapshot
        .attempts,
        0
    );
    assert!(fixture.requests().is_empty());
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
#[ignore = "owned active execution process invoked by recovery parent"]
fn active_execution_child() {
    let path = std::path::PathBuf::from(std::env::var_os("TAVIOLO_ACTIVE_EXECUTION_ROOT").unwrap());
    let (_gate, held) = tokio::sync::watch::channel(false);
    let fixture = Fixture::new(move |_| Reply::Hold {
        prefix: b"HTTP/1.1 200 Fixture\r\nContent-Length: 15\r\n\r\npartial".to_vec(),
        suffix: b"-content".to_vec(),
        gate: held.clone(),
    });
    let (scope, owner) = setup(&path);
    admit(
        &owner,
        &scope,
        "active-child",
        format!("http://first.test:{}/held", fixture.address.port()),
        100,
    );
    let content = LocalContent::open(&owner, number(1), number(1)).unwrap();
    let control = HttpExecutionControl::new();
    let (output, _events) = HttpExecutionOutput::channel(number(1)).unwrap();
    let source = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[fixture.address.port()],
            vec![
                PinnedOrigin::new(
                    &format!("http://first.test:{}", fixture.address.port()),
                    &[fixture.address.ip()],
                )
                .unwrap(),
            ],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            number(1),
            Duration::from_secs(2),
            Duration::from_secs(60),
            Duration::from_secs(120),
            0,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap();
    std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let execution =
            threads.spawn(|| run_http(&content, source, limits(1), &control, output, true));
        wait_for(|| {
            fixture.active() > 0
                && std::fs::read_dir(path.join("content-v1/staging"))
                    .unwrap()
                    .any(|entry| std::fs::read(entry.unwrap().path()).unwrap().len() == 7)
        });
        assert!(!execution.is_finished());
        std::fs::write(path.join("execution-ready"), b"native-active").unwrap();
        loop {
            std::thread::park_timeout(Duration::from_secs(1));
        }
    });
}

#[test]
fn actual_execution_process_kill_retains_native_bytes_until_explicit_recovery() {
    use taviolo_runtime::content::PartialDisposition;
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let mut child = Child(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "active_execution_child",
                "--nocapture",
            ])
            .env("TAVIOLO_ACTIVE_EXECUTION_ROOT", root.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    wait_for(|| {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "execution child exited before checkpoint"
        );
        std::fs::read(root.path().join("execution-ready"))
            .is_ok_and(|bytes| bytes == b"native-active")
    });
    child.0.kill().unwrap();
    assert!(!child.0.wait().unwrap().success());
    let (scope, owner) = setup(root.path());
    let content = LocalContent::open(&owner, number(1), number(1)).unwrap();
    let recovered = content
        .recover_partials(None, NonZeroU8::new(4).unwrap(), PartialDisposition::Fail)
        .unwrap();
    assert_eq!(recovered.reconciled.len(), 1);
    assert!(recovered.blocked.is_empty());
    let partials = std::fs::read_dir(root.path().join("content-v1/staging"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(partials, vec![b"partial".to_vec()]);
    let next = admit(
        &owner,
        &scope,
        "after-kill",
        "http://first.test/unavailable".into(),
        100,
    );
    let selected = block_on(
        owner.client().select_http_acquisition(
            true,
            taviolo_runtime::persistence::acquisitions::HttpClaimWindow::new(
                AcquisitionCapacity::new(number(1), 100).unwrap(),
                number(6),
                None,
                NonZeroU8::new(4).unwrap(),
                vec![],
            )
            .unwrap(),
        ),
    )
    .unwrap();
    assert!(selected.claim.is_none());
    assert_eq!(
        selected.pressure,
        taviolo_runtime::persistence::acquisitions::SelectionPressure::Bytes
    );
    assert_eq!(
        block_on(
            owner
                .client()
                .inspect_acquisition(scope.principal, scope.library, true, next)
        )
        .unwrap()
        .unwrap()
        .snapshot
        .attempts,
        0
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn revoked_candidate_is_reported_without_blocking_another_library() {
    let fixture = Fixture::new(|_| Reply::Raw(response(200, "", b"permitted library")));
    let root = tempfile::tempdir().unwrap();
    let (revoked, owner) = setup(root.path());
    let denied = admit(
        &owner,
        &revoked,
        "revoked",
        format!("http://first.test:{}/revoked", fixture.address.port()),
        100,
    );
    let permitted = block_on(
        owner
            .client()
            .provision_local_scope(&ProvisioningKey::parse("second-library").unwrap()),
    )
    .unwrap();
    for action in [Action::CreateJob, Action::ReadCatalogue] {
        block_on(
            owner
                .client()
                .grant_local_action(permitted.principal, permitted.library, action),
        )
        .unwrap();
    }
    let good = admit(
        &owner,
        &permitted,
        "permitted",
        format!("http://first.test:{}/good", fixture.address.port()),
        100,
    );
    assert!(
        block_on(owner.client().revoke_local_grant(
            revoked.principal,
            revoked.library,
            Action::CreateJob
        ))
        .unwrap()
    );
    let content = LocalContent::open(&owner, number(1), number(1)).unwrap();
    let control = HttpExecutionControl::new();
    let (output, mut events) = HttpExecutionOutput::channel(number(4)).unwrap();
    let report = std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let source = source(&fixture, &["first.test"], 1);
        let execution =
            threads.spawn(|| run_http(&content, source, limits(1), &control, output, true));
        let mut saw_block = false;
        let mut saw_asset = false;
        while !saw_block || !saw_asset {
            match block_on(async {
                tokio::time::timeout(Duration::from_secs(8), events.recv()).await
            })
            .unwrap_or_else(|_| {
                panic!(
                    "owned execution event deadline: saw_block={saw_block}, saw_asset={saw_asset}"
                )
            })
            .unwrap()
            {
                HttpExecutionEvent::AdmissionBlocked { job, error } => {
                    assert_eq!(job, denied);
                    assert_eq!(
                        error,
                        taviolo_runtime::persistence::acquisitions::AcquisitionError::Denied
                    );
                    saw_block = true;
                }
                HttpExecutionEvent::Finished { lease, result } => {
                    assert_eq!(lease.attempt().job.get() as u64, good.get());
                    result.unwrap();
                    saw_asset = true;
                }
                other => panic!("unexpected fixed event: {other:?}"),
            }
        }
        control.stop();
        execution.join().unwrap()
    });
    assert_eq!(report.fault, None);
    assert_eq!((report.claimed, report.stored), (1, 1));
    assert_eq!(fixture.requests().len(), 1);
    block_on(owner.client().grant_local_action(
        revoked.principal,
        revoked.library,
        Action::CreateJob,
    ))
    .unwrap();
    assert_eq!(
        block_on(owner.client().inspect_acquisition(
            revoked.principal,
            revoked.library,
            true,
            denied
        ))
        .unwrap()
        .unwrap()
        .snapshot
        .attempts,
        0
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn lost_observer_stops_active_networking_and_returns_unreported_stopped_work() {
    let (_gate, held) = tokio::sync::watch::channel(false);
    let fixture = Fixture::new(move |_| Reply::Hold {
        prefix: b"HTTP/1.1 200 Fixture\r\nContent-Length: 15\r\n\r\npartial".to_vec(),
        suffix: b"-content".to_vec(),
        gate: held.clone(),
    });
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let job = admit(
        &owner,
        &scope,
        "abandoned",
        format!("http://first.test:{}/held", fixture.address.port()),
        100,
    );
    let content = LocalContent::open(&owner, number(1), number(1)).unwrap();
    let control = HttpExecutionControl::new();
    let (output, events) = HttpExecutionOutput::channel(number(1)).unwrap();
    let report = std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let source = source(&fixture, &["first.test"], 1);
        let execution =
            threads.spawn(|| run_http(&content, source, limits(1), &control, output, true));
        wait_for(|| {
            std::fs::read_dir(root.path().join("content-v1/staging"))
                .unwrap()
                .any(|entry| std::fs::read(entry.unwrap().path()).unwrap().len() == 7)
        });
        drop(events);
        execution.join().unwrap()
    });
    assert_eq!(
        report.fault,
        Some(taviolo_runtime::execution::http::HttpExecutionError::OutputClosed)
    );
    assert_eq!((report.claimed, report.failed), (1, 1));
    assert!(report.uncertain.is_empty());
    let lease = match report.undelivered.as_slice() {
        [HttpExecutionEvent::Finished { lease, result }] => {
            assert!(result.is_err());
            *lease
        }
        other => panic!("unexpected fixed observations: {other:?}"),
    };
    assert_eq!(lease.attempt().job.get() as u64, job.get());
    assert!(!format!("{report:?}").contains("first.test"));
    assert!(!format!("{report:?}").contains(&root.path().display().to_string()));
    content
        .reconcile_partial(lease, taviolo_runtime::content::PartialDisposition::Fail)
        .unwrap();
    wait_for(|| fixture.active() == 0);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}
