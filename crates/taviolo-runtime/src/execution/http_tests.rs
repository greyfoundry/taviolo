use super::*;
use crate::{
    content::PartialDisposition,
    persistence::{
        acquisitions::{AcquisitionKey, HttpAcquisitionRequest, SourceUri},
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
    sources::http::{HttpDns, HttpLimits, HttpTrust, NetworkPolicy},
};
use std::{
    collections::HashSet,
    num::NonZeroU32,
    sync::{Arc, Condvar, Mutex},
};
use taviolo_core::security::Action;

fn nz(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap()
}
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
fn setup(path: &std::path::Path, count: u16) -> (ProvisionedScope, StoreOwner) {
    let scope =
        provision_local_scope(path, &ProvisioningKey::parse("native-execution").unwrap()).unwrap();
    let owner = StoreOwner::open(path, nz(64)).unwrap();
    block_on(async {
        for action in [Action::CreateJob, Action::ReadCatalogue] {
            owner
                .client()
                .grant_local_action(scope.principal, scope.library, action)
                .await
                .unwrap();
        }
        for index in 0..count {
            owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse(&format!("native-{index}")).unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned(format!("https://host{}.test/file", index % 2))
                            .unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(64).unwrap(),
                )
                .await
                .unwrap();
        }
    });
    (scope, owner)
}
fn source(workers: u16) -> HttpSourceOwner {
    HttpSourceOwner::new(
        NetworkPolicy::new(&[443], vec![]).unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            nz(workers),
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
        nz(workers),
        AcquisitionCapacity::new(nz(workers), u64::from(workers) * 100).unwrap(),
        nz(3),
        NonZeroU8::new(8).unwrap(),
        Duration::from_secs(1),
    )
    .unwrap()
}
struct Stop(HttpExecutionControl);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.stop();
    }
}
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);
impl Gate {
    fn open(&self) {
        let (lock, wake) = &*self.0;
        *lock.lock().unwrap() = true;
        wake.notify_all();
    }
    fn wait(&self) {
        let (lock, wake) = &*self.0;
        let (open, _) = wake
            .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(10), |open| !*open)
            .unwrap();
        assert!(*open, "native release deadline");
    }
}
struct Release(Gate);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.open();
    }
}

#[test]
fn native_contexts_are_reused_and_renewed_while_real_writers_are_held() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path(), 12);
    let content = LocalContent::open(&owner, nz(2), nz(2)).unwrap();
    let control = HttpExecutionControl::new();
    let (output, mut events) = HttpExecutionOutput::channel(nz(1)).unwrap();
    let fill_output = output.0.clone();
    let gate = Gate::default();
    let threads = Mutex::new(HashSet::new());
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let (entered, ready) = handoff::sync_channel(2);
    let acquire = |_: &HttpSourceOwner, content: &LocalContent<'_>, claim: AcquisitionClaim| {
        threads.lock().unwrap().insert(thread::current().id());
        let mut writer = content.begin(claim.lease)?;
        writer.append(0, b"native held bytes")?;
        if calls.fetch_add(1, std::sync::atomic::Ordering::AcqRel) < 2 {
            entered.send((claim.lease, claim.lease_until)).unwrap();
            gate.wait();
        }
        Ok(writer.seal()?.publish()?.commit()?)
    };
    let report = thread::scope(|scope_threads| {
        let _stop = Stop(control.clone());
        let _release = Release(gate.clone());
        let execution = scope_threads.spawn(|| {
            FAULT.with(|slot| slot.set(Some(Fault::RenewBusy)));
            let mut configuration = limits(2);
            configuration.lease_seconds = nz(6);
            run_with(
                &content,
                source(2),
                configuration,
                &control,
                output,
                true,
                &acquire,
            )
        });
        let first = ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = ready.recv_timeout(Duration::from_secs(5)).unwrap();
        fill_output
            .try_send(HttpExecutionEvent::Pressure(SelectionPressure::Slots))
            .unwrap();
        // The queued pressure remains; this auxiliary producer must not hide coordinator exit.
        drop(fill_output);
        // Cross the original6-second lease without letting either native writer finish.
        // The wider retry margin also accommodates persisted whole-second clocks.
        thread::sleep(Duration::from_millis(7200));
        for (lease, original_until) in [first, second] {
            let current = block_on(owner.client().current_http_claim(lease)).unwrap();
            assert!(
                current.lease_until > original_until,
                "native work must not starve renewal"
            );
            assert_eq!(current.record.snapshot.state, JobState::Running);
        }
        gate.open();
        let mut finished = 0;
        while finished < 12 {
            let event = match block_on(async {
                tokio::time::timeout(Duration::from_secs(8), events.recv()).await
            }) {
                Ok(Some(event)) => event,
                outcome => {
                    control.stop();
                    let report = execution.join().unwrap();
                    panic!(
                        "native completion stopped after {finished}/12: {outcome:?}; {report:?}"
                    );
                }
            };
            if let HttpExecutionEvent::Finished { result, .. } = event {
                result.unwrap();
                finished += 1;
            }
        }
        control.stop();
        execution.join().unwrap()
    });
    assert_eq!(
        threads.into_inner().unwrap().len(),
        2,
        "actual OS execution contexts must be reused"
    );
    assert_eq!(calls.load(std::sync::atomic::Ordering::Acquire), 12);
    assert_eq!(report.workers_started, 2);
    assert_eq!(report.claimed, 12);
    assert_eq!(report.stored, 12);
    assert_eq!(report.fault, None);
    let asset = content
        .acquisition_result(
            scope.principal,
            scope.library,
            AcquisitionId::from_u64(1).unwrap(),
            true,
        )
        .unwrap()
        .unwrap();
    content
        .verify_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn partial_startup_failure_joins_created_contexts_before_any_claim() {
    let root = tempfile::tempdir().unwrap();
    let (_, owner) = setup(root.path(), 2);
    let content = LocalContent::open(&owner, nz(2), nz(1)).unwrap();
    let (output, _events) = HttpExecutionOutput::channel(nz(2)).unwrap();
    FAULT.with(|slot| slot.set(Some(Fault::Spawn(1))));
    let report = run_http(
        &content,
        source(2),
        limits(2),
        &HttpExecutionControl::new(),
        output,
        true,
    );
    assert_eq!(report.fault, Some(HttpExecutionError::Startup));
    assert_eq!(report.workers_started, 1);
    assert_eq!(report.claimed, 0);
    assert!(report.uncertain.is_empty());
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn failed_claim_handoff_retains_its_exact_uncertain_lease() {
    let root = tempfile::tempdir().unwrap();
    let (_, owner) = setup(root.path(), 1);
    let content = LocalContent::open(&owner, nz(1), nz(1)).unwrap();
    let (output, _events) = HttpExecutionOutput::channel(nz(2)).unwrap();
    FAULT.with(|slot| slot.set(Some(Fault::Handoff)));
    let report = run_http(
        &content,
        source(1),
        limits(1),
        &HttpExecutionControl::new(),
        output,
        true,
    );
    assert_eq!(report.fault, Some(HttpExecutionError::WorkerFailed));
    assert_eq!(report.claimed, 1);
    assert_eq!(report.uncertain.len(), 1);
    let current = block_on(owner.client().current_http_claim(report.uncertain[0])).unwrap();
    assert_eq!(current.record.snapshot.state, JobState::Running);
    content
        .reconcile_partial(report.uncertain[0], PartialDisposition::Fail)
        .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn panicked_native_worker_is_joined_and_its_partial_is_preserved() {
    let root = tempfile::tempdir().unwrap();
    let (_, owner) = setup(root.path(), 1);
    let content = LocalContent::open(&owner, nz(1), nz(1)).unwrap();
    let (output, _events) = HttpExecutionOutput::channel(nz(2)).unwrap();
    let acquire = |_: &HttpSourceOwner,
                   content: &LocalContent<'_>,
                   claim: AcquisitionClaim|
     -> Result<StoredAsset, HttpAcquisitionError> {
        let mut writer = content.begin(claim.lease)?;
        writer.append(0, b"kept after panic")?;
        panic!("synthetic native worker failure");
    };
    let report = run_with(
        &content,
        source(1),
        limits(1),
        &HttpExecutionControl::new(),
        output,
        true,
        &acquire,
    );
    assert_eq!(report.fault, Some(HttpExecutionError::WorkerFailed));
    assert_eq!(report.uncertain.len(), 1);
    assert_eq!(report.stored, 0);
    content
        .reconcile_partial(report.uncertain[0], PartialDisposition::Fail)
        .unwrap();
    let files = std::fs::read_dir(root.path().join("content-v1/staging"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(files, vec![b"kept after panic".to_vec()]);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn policy_failure_stops_the_joined_run_without_freeing_its_business_lease_or_partial() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path(), 2);
    let later_id = AcquisitionId::from_u64(2).unwrap();
    let before = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        later_id,
    ))
    .unwrap()
    .unwrap()
    .snapshot;
    assert!(matches!(before.state, JobState::Ready { .. }));
    let content = LocalContent::open(&owner, nz(1), nz(1)).unwrap();
    let (output, _events) = HttpExecutionOutput::channel(nz(4)).unwrap();
    let acquire = |_: &HttpSourceOwner,
                   content: &LocalContent<'_>,
                   claim: AcquisitionClaim|
     -> Result<StoredAsset, HttpAcquisitionError> {
        let mut writer = content.begin(claim.lease)?;
        writer.append(0, b"preserved policy-failure bytes")?;
        Err(HttpAcquisitionError::Source(
            HttpError::SourcePolicyUnavailable,
        ))
    };
    let report = run_with(
        &content,
        source(1),
        limits(1),
        &HttpExecutionControl::new(),
        output,
        true,
        &acquire,
    );
    assert_eq!(
        report.fault,
        Some(HttpExecutionError::Source(
            HttpError::SourcePolicyUnavailable
        ))
    );
    assert_eq!(report.claimed, 1);
    assert_eq!(report.failed, 1);
    assert_eq!(report.stored, 0);
    assert_eq!(report.uncertain.len(), 1);
    let first = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        AcquisitionId::from_u64(1).unwrap(),
    ))
    .unwrap()
    .unwrap();
    assert!(matches!(
        first.snapshot.state,
        JobState::Running | JobState::Reconciling { .. }
    ));
    let later = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        AcquisitionId::from_u64(2).unwrap(),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(later.snapshot, before);
    assert_eq!(later.snapshot.attempts, 0);
    assert!(
        block_on(owner.client().claim_http_acquisition(
            true,
            AcquisitionCapacity::new(nz(1), 100).unwrap(),
            nz(60)
        ))
        .unwrap()
        .is_none()
    );
    content
        .reconcile_partial(report.uncertain[0], PartialDisposition::Fail)
        .unwrap();
    let files = std::fs::read_dir(root.path().join("content-v1/staging"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(files, vec![b"preserved policy-failure bytes".to_vec()]);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn duplicate_and_mismatched_native_completion_cannot_free_another_assignment() {
    let root = tempfile::tempdir().unwrap();
    let (_, owner) = setup(root.path(), 2);
    let first = block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(nz(2), 200).unwrap(),
        nz(60),
    ))
    .unwrap()
    .unwrap();
    let second = block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(nz(2), 200).unwrap(),
        nz(60),
    ))
    .unwrap()
    .unwrap();
    let source = source(2);
    let mut pool = Pool {
        source: &source,
        workers: vec![Worker {
            send: None,
            join: None,
            ready: true,
            active: Some(Active {
                lease: first.lease,
                host: SourceHost::from_source(&first.source).unwrap(),
                renewal_failed: false,
                renewal_busy_reported: false,
            }),
        }],
    };
    let mut pending = VecDeque::new();
    let mut report = HttpExecutionReport::default();
    let result = Err(HttpAcquisitionError::Source(HttpError::Cancelled));
    assert_eq!(
        message(
            &mut pool,
            Message::Finished {
                worker: 0,
                lease: second.lease,
                result
            },
            &mut pending,
            &mut report
        ),
        Err(HttpExecutionError::Protocol)
    );
    assert!(pool.workers[0].active.is_some());
    assert_eq!(report.failed, 0);
    message(
        &mut pool,
        Message::Finished {
            worker: 0,
            lease: first.lease,
            result,
        },
        &mut pending,
        &mut report,
    )
    .unwrap();
    assert_eq!(
        message(
            &mut pool,
            Message::Finished {
                worker: 0,
                lease: first.lease,
                result
            },
            &mut pending,
            &mut report
        ),
        Err(HttpExecutionError::Protocol)
    );
    assert_eq!(report.failed, 1);
    assert_eq!(pending.len(), 1);
    drop(pool);
    source.shutdown().unwrap();
    block_on(owner.shutdown()).unwrap();
}

#[test]
#[ignore = "owned coordinator unwind child invoked by bounded parent"]
fn coordinator_unwind_child() {
    assert_eq!(
        std::env::var("TAVIOLO_HTTP_COORDINATOR_CHILD").unwrap(),
        "1"
    );
    let root = tempfile::tempdir().unwrap();
    let (_, owner) = setup(root.path(), 2);
    let content = LocalContent::open(&owner, nz(2), nz(1)).unwrap();
    let (output, _events) = HttpExecutionOutput::channel(nz(1)).unwrap();
    FAULT.with(|slot| slot.set(Some(Fault::Coordinator)));
    publish_http_child_ready();
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_with(
            &content,
            source(2),
            limits(2),
            &HttpExecutionControl::new(),
            output,
            true,
            &|_: &HttpSourceOwner, content: &LocalContent<'_>, claim: AcquisitionClaim| {
                let mut writer = content.begin(claim.lease)?;
                writer.append(0, b"coordinator partial")?;
                Err(HttpAcquisitionError::Source(HttpError::Cancelled))
            },
        )
    }))
    .expect_err("synthetic coordinator failure");
    assert_eq!(
        failure.downcast_ref::<&str>().copied(),
        Some("synthetic HTTP coordinator failure")
    );
    // Root closure cannot succeed until the scoped native lifetimes have ended.
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn coordinator_unwind_stops_and_joins_owned_work_before_root_closure() {
    use wait_timeout::ChildExt;
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let control = tempfile::tempdir().unwrap();
    let ready = control.path().join("ready");
    let mut child = Child(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "execution::http::tests::coordinator_unwind_child",
                "--nocapture",
            ])
            .env("TAVIOLO_HTTP_COORDINATOR_CHILD", "1")
            .env("TAVIOLO_HTTP_CHILD_READY", &ready)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    wait_for_http_child_ready(&mut child.0, &ready);
    let status = child.0.wait_timeout(Duration::from_secs(12)).unwrap();
    assert!(
        status.is_some(),
        "coordinator unwind stranded owned workers"
    );
    assert!(status.unwrap().success());
}

#[test]
#[ignore = "owned completion-close race child invoked by bounded parent"]
fn closed_completion_child() {
    assert_eq!(
        std::env::var("TAVIOLO_COMPLETION_CLOSE_CHILD").unwrap(),
        "1"
    );
    let root = tempfile::tempdir().unwrap();
    let (_, owner) = setup(root.path(), 1);
    let content = LocalContent::open(&owner, nz(1), nz(1)).unwrap();
    let (output, _events) = HttpExecutionOutput::channel(nz(4)).unwrap();
    let mut config = limits(1).one_job(AcquisitionId::from_u64(1).unwrap());
    config.lease_seconds = nz(60);
    FAULT.with(|slot| slot.set(Some(Fault::ClosedCompletion)));
    publish_http_child_ready();
    let report = run_with(
        &content,
        source(1),
        config,
        &HttpExecutionControl::new(),
        output,
        true,
        &|_: &HttpSourceOwner, content: &LocalContent<'_>, claim: AcquisitionClaim| {
            let mut writer = content.begin(claim.lease)?;
            writer.append(0, b"close race")?;
            Ok(writer.seal()?.publish()?.commit()?)
        },
    );
    assert_eq!(report.fault, None);
    assert_eq!(report.stored, 1);
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn completion_channel_close_cannot_wait_for_an_unrelated_renewal_deadline() {
    use wait_timeout::ChildExt;
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let control = tempfile::tempdir().unwrap();
    let ready = control.path().join("ready");
    let mut child = Child(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "execution::http::tests::closed_completion_child",
            ])
            .env("TAVIOLO_COMPLETION_CLOSE_CHILD", "1")
            .env("TAVIOLO_HTTP_CHILD_READY", &ready)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    wait_for_http_child_ready(&mut child.0, &ready);
    let status = child.0.wait_timeout(Duration::from_secs(8)).unwrap();
    assert!(
        status.is_some(),
        "closed completion channel lost its shutdown wakeup"
    );
    assert!(status.unwrap().success());
}

// Native fixture preparation grows with retained migration history. Bound it
// separately so the existing shutdown deadlines measure the operation they test.
fn publish_http_child_ready() {
    let ready = std::path::PathBuf::from(std::env::var_os("TAVIOLO_HTTP_CHILD_READY").unwrap());
    let preparing = ready.with_extension("preparing");
    // Close the complete marker before publication; the parent never sees a partial write.
    std::fs::write(&preparing, b"ready\n").unwrap();
    std::fs::rename(preparing, ready).unwrap();
}

fn wait_for_http_child_ready(child: &mut std::process::Child, ready: &std::path::Path) {
    let started = Instant::now();
    // Windows CI exhausted 20s while preparing this native fixture.
    // The separate 8s/12s shutdown assertions still start only after readiness.
    let deadline = started + Duration::from_secs(if cfg!(windows) { 45 } else { 20 });
    loop {
        assert!(
            Instant::now() < deadline,
            "owned HTTP child fixture readiness deadline"
        );
        match std::fs::read(ready) {
            Ok(bytes) => {
                assert_eq!(bytes, b"ready\n");
                eprintln!(
                    "owned HTTP child fixture ready after {:?}",
                    started.elapsed()
                );
                return;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => panic!("owned HTTP child readiness marker: {error}"),
        }
        assert!(
            child.try_wait().unwrap().is_none(),
            "owned HTTP child exited before fixture readiness"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
