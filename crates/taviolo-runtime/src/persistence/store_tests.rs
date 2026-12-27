use super::*;
use crate::persistence::{OwnershipError, StateAuthority, prepare_database};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command as ProcessCommand, Stdio};
use std::sync::mpsc as blocking;
use std::task::{Context, Poll, Waker};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use wait_timeout::ChildExt;

const DEADLINE: Duration = Duration::from_secs(20);

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn poll_once<F: Future>(future: std::pin::Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}
fn owner(root: &Path) -> StoreOwner {
    StoreOwner::open(root, NonZeroU16::new(1).unwrap()).unwrap()
}
fn pause(client: &StoreClient, mode: ProbeMode) -> blocking::Sender<()> {
    let (entered, waiting) = blocking::channel();
    let (release, proceed) = blocking::channel();
    client
        .enqueue::<AuthorityError>(Command::NativeProbe(NativeProbe {
            entered,
            release: proceed,
            mode,
        }))
        .unwrap();
    waiting
        .recv_timeout(DEADLINE)
        .expect("native connection checkpoint deadline");
    release
}
fn reacquire_after_cleanup(root: &Path) -> StateAuthority {
    let deadline = Instant::now() + DEADLINE;
    loop {
        match StateAuthority::try_acquire(root) {
            Ok(guard) => return guard,
            Err(OwnershipError::AlreadyOwned) if Instant::now() < deadline => thread::yield_now(),
            Err(other) => panic!("store cleanup did not release ownership: {other}"),
        }
    }
}

#[test]
fn dropped_claim_reply_survives_shutdown_and_reopens_as_held_work() {
    use crate::persistence::acquisitions::{
        AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
    };
    use taviolo_core::jobs::JobState;
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(2).unwrap()).unwrap();
    let client = owner.client();
    let scope =
        block_on(client.provision_local_scope(&ProvisioningKey::parse("lost-claim").unwrap()))
            .unwrap();
    block_on(client.grant_local_action(scope.principal, scope.library, Action::CreateJob)).unwrap();
    let record = block_on(
        client.admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse("lost-claim").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.invalid/lost".into()).unwrap(),
                100,
                3,
            )
            .unwrap(),
            NonZeroU32::new(4).unwrap(),
        ),
    )
    .unwrap()
    .record;
    let capacity = AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap();
    let release = pause(&client, ProbeMode::Close);
    let mut accepted =
        Box::pin(client.claim_http_acquisition(true, capacity, NonZeroU16::new(60).unwrap()));
    assert!(poll_once(accepted.as_mut()).is_pending());
    drop(accepted);
    let mut shutdown = Box::pin(owner.shutdown());
    assert!(poll_once(shutdown.as_mut()).is_pending());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    release.send(()).unwrap();
    block_on(shutdown).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(2).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        let current = client
            .inspect_acquisition(scope.principal, scope.library, true, record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.snapshot.state, JobState::Running);
        assert_eq!(current.snapshot.attempts, 1);
        assert!(
            client
                .claim_http_acquisition(true, capacity, NonZeroU16::new(60).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        let records = client
            .reconcile_acquisition_leases(std::num::NonZeroU8::new(1).unwrap())
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].snapshot.attempts, 1);
        assert_eq!(
            records[0].snapshot.state,
            JobState::Reconciling {
                cancel_requested: false
            }
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn dropped_selection_reply_keeps_its_committed_claim_through_shutdown() {
    use crate::persistence::acquisitions::{
        AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest, HttpClaimWindow,
        SelectionPressure, SourceUri,
    };
    use std::num::NonZeroU8;
    use taviolo_core::jobs::JobState;
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(2).unwrap()).unwrap();
    let client = owner.client();
    let scope =
        block_on(client.provision_local_scope(&ProvisioningKey::parse("lost-selection").unwrap()))
            .unwrap();
    block_on(client.grant_local_action(scope.principal, scope.library, Action::CreateJob)).unwrap();
    let record = block_on(
        client.admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse("one").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.invalid/lost-selection".into()).unwrap(),
                100,
                3,
            )
            .unwrap(),
            NonZeroU32::new(8).unwrap(),
        ),
    )
    .unwrap()
    .record;
    let window = || {
        HttpClaimWindow::new(
            AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
            NonZeroU16::new(600).unwrap(),
            None,
            NonZeroU8::new(8).unwrap(),
            vec![],
        )
        .unwrap()
    };
    let release = pause(&client, ProbeMode::Close);
    let mut accepted = Box::pin(client.select_http_acquisition(true, window()));
    assert!(poll_once(accepted.as_mut()).is_pending());
    drop(accepted);
    let mut shutdown = Box::pin(owner.shutdown());
    assert!(poll_once(shutdown.as_mut()).is_pending());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    release.send(()).unwrap();
    block_on(shutdown).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let client = owner.client();
    let current =
        block_on(client.inspect_acquisition(scope.principal, scope.library, true, record.id))
            .unwrap()
            .unwrap();
    assert_eq!(current.snapshot.state, JobState::Running);
    assert_eq!(current.snapshot.attempts, 1);
    let next = block_on(client.select_http_acquisition(true, window())).unwrap();
    assert_eq!(next.pressure, SelectionPressure::Slots);
    assert!(next.claim.is_none());
    let recovered =
        block_on(client.reconcile_acquisition_leases(NonZeroU8::new(1).unwrap())).unwrap();
    assert_eq!(recovered.len(), 1);
    assert!(matches!(
        recovered[0].snapshot.state,
        JobState::Reconciling { .. }
    ));
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn admitted_acquisition_outlives_a_dropped_caller_and_shutdown_drains_it() {
    use crate::persistence::acquisitions::{AcquisitionKey, HttpAcquisitionRequest, SourceUri};
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(2).unwrap()).unwrap();
    let client = owner.client();
    let scope =
        block_on(client.provision_local_scope(&ProvisioningKey::parse("source-owner").unwrap()))
            .unwrap();
    assert!(
        block_on(client.grant_local_action(scope.principal, scope.library, Action::CreateJob))
            .unwrap()
    );
    let release = pause(&client, ProbeMode::Close);
    let key = AcquisitionKey::parse("abandoned-source").unwrap();
    let source = || {
        HttpAcquisitionRequest::new(
            SourceUri::from_owned("https://fixture.invalid/SYNTHETIC-SOURCE".to_owned()).unwrap(),
            100,
            2,
        )
        .unwrap()
    };
    let mut accepted = Box::pin(client.admit_http_acquisition(
        scope.principal,
        scope.library,
        true,
        &key,
        source(),
        NonZeroU32::new(4).unwrap(),
    ));
    assert!(poll_once(accepted.as_mut()).is_pending());
    drop(accepted);
    let mut shutdown = Box::pin(owner.shutdown());
    assert!(poll_once(shutdown.as_mut()).is_pending());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    release.send(()).unwrap();
    block_on(shutdown).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(2).unwrap()).unwrap();
    let replay = block_on(owner.client().admit_http_acquisition(
        scope.principal,
        scope.library,
        true,
        &key,
        source(),
        NonZeroU32::new(4).unwrap(),
    ))
    .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.record.snapshot.attempts, 0);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn full_queue_drop_drains_abandoned_requests_then_releases() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let mut owner = owner(root.path());
    let client = owner.client();
    let release = pause(&client, ProbeMode::Close);
    let key = ProvisioningKey::parse("admitted-before-shutdown").unwrap();
    let mut accepted = Box::pin(client.provision_local_scope(&key));
    assert!(poll_once(accepted.as_mut()).is_pending());
    let busy_key = ProvisioningKey::parse("never-admitted").unwrap();
    let mut rejected = std::pin::pin!(client.provision_local_scope(&busy_key));
    assert_eq!(
        poll_once(rejected.as_mut()),
        Poll::Ready(Err(RequestError::Busy))
    );
    drop(accepted);
    let completed = owner.completion.take().unwrap();
    drop(owner);
    assert_eq!(
        block_on(client.provision_local_scope(&busy_key)),
        Err(RequestError::Unavailable)
    );
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    release.send(()).unwrap();
    block_on(completed).unwrap().unwrap();
    let scope = super::super::local_authority::provision_local_scope(root.path(), &key).unwrap();
    assert_eq!(scope.principal.0, 1);
    let next =
        super::super::local_authority::provision_local_scope(root.path(), &busy_key).unwrap();
    assert_eq!(next.principal.0, 2);
}

#[test]
fn cancelled_shutdown_waiter_keeps_native_cleanup_running() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = owner(root.path());
    let client = owner.client();
    let release = pause(&client, ProbeMode::Close);
    let mut shutdown = Box::pin(owner.shutdown());
    assert!(poll_once(shutdown.as_mut()).is_pending());
    drop(shutdown);
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    assert_eq!(
        block_on(client.provision_local_scope(&ProvisioningKey::parse("closed").unwrap())),
        Err(RequestError::Unavailable)
    );
    release.send(()).unwrap();
    let _guard = reacquire_after_cleanup(root.path());
}

#[test]
fn unpolled_shutdown_future_still_signals_cleanup() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = owner(root.path());
    let client = owner.client();
    let future = owner.shutdown();
    drop(future);
    assert_eq!(
        block_on(client.provision_local_scope(&ProvisioningKey::parse("closed").unwrap())),
        Err(RequestError::Unavailable)
    );
    let _guard = reacquire_after_cleanup(root.path());
}

#[test]
fn abandoned_startup_receiver_closes_native_inspection_and_releases() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let (_requests, receiver) = mpsc::channel(2);
    let (started, ready) = blocking::channel();
    drop(ready);
    let (completed, completion) = oneshot::channel();
    sqlite::start_store(root.path(), receiver, started, completed).unwrap();
    block_on(completion).unwrap().unwrap();
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn poisoned_admission_rejects_work_and_still_signals_shutdown() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let mut owner = owner(root.path());
    let client = owner.client();
    let admission = Arc::clone(&client.admission);
    assert!(
        thread::spawn(move || {
            let _locked = admission.lock().unwrap();
            panic!("injected admission mutex poison");
        })
        .join()
        .is_err()
    );
    assert_eq!(
        block_on(client.provision_local_scope(&ProvisioningKey::parse("denied").unwrap())),
        Err(RequestError::Unavailable)
    );
    let completed = owner.completion.take().unwrap();
    drop(owner);
    block_on(completed).unwrap().unwrap();
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn native_worker_panic_retains_root_until_process_exit() {
    retained_failure("panic", StoreError::WorkerPanicked);
}

#[test]
fn unconfirmed_native_close_retains_root_until_process_exit() {
    retained_failure("unconfirmed", StoreError::ShutdownUnconfirmed);
}

#[test]
fn failed_native_commit_replaces_connection_before_queued_work() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(2).unwrap()).unwrap();
    let client = owner.client();
    let release = pause(&client, ProbeMode::FailNextCommit);
    let failed_key = ProvisioningKey::parse("failed-commit").unwrap();
    let later_key = ProvisioningKey::parse("after-connection-recovery").unwrap();
    let mut failed = Box::pin(client.provision_local_scope(&failed_key));
    let mut later = Box::pin(client.provision_local_scope(&later_key));
    assert!(poll_once(failed.as_mut()).is_pending());
    assert!(poll_once(later.as_mut()).is_pending());
    release.send(()).unwrap();
    assert_eq!(
        block_on(failed),
        Err(RequestError::Operation(AuthorityError::OutcomeUnknown))
    );
    // A reused connection still has the failing TEMP trigger. Only confirmed
    // close and fresh connection establishment make this queued work succeed.
    assert_eq!(block_on(later).unwrap().principal.0, 1);
    block_on(owner.shutdown()).unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    drop(guard);
    let retry =
        super::super::local_authority::provision_local_scope(root.path(), &failed_key).unwrap();
    assert_eq!(retry.principal.0, 2);
    let later =
        super::super::local_authority::provision_local_scope(root.path(), &later_key).unwrap();
    assert_eq!(later.principal.0, 1);
}

#[test]
#[ignore = "IPC entry point explicitly run by retained live-store failure parents"]
fn failure_child() {
    let root = std::env::var_os("TAVIOLO_STORE_TEST_ROOT").unwrap();
    let mode = std::env::var("TAVIOLO_STORE_TEST_MODE").unwrap();
    let root = Path::new(&root);
    let mut owner = owner(root);
    let client = owner.client();
    let (mode, expected) = match mode.as_str() {
        "panic" => (ProbeMode::Panic, StoreError::WorkerPanicked),
        "unconfirmed" => (ProbeMode::Unconfirmed, StoreError::ShutdownUnconfirmed),
        _ => panic!("unknown fixture mode"),
    };
    let release = pause(&client, mode);
    let request_key = ProvisioningKey::parse("must-not-run-after-failure").unwrap();
    let mut queued = Box::pin(client.provision_local_scope(&request_key));
    assert!(poll_once(queued.as_mut()).is_pending());
    let completed = owner.completion.take().unwrap();
    release.send(()).unwrap();
    assert_eq!(block_on(completed).unwrap(), Err(expected));
    assert_eq!(block_on(queued), Err(RequestError::Unavailable));
    assert_eq!(
        block_on(client.provision_local_scope(&request_key)),
        Err(RequestError::Unavailable)
    );
    assert!(matches!(
        StateAuthority::try_acquire(root),
        Err(OwnershipError::AlreadyOwned)
    ));
    println!("RETAINED_{expected:?}");
    std::io::stdout().flush().unwrap();
    let mut command = [0_u8; 1];
    std::io::stdin().read_exact(&mut command).unwrap();
}

fn retained_failure(mode: &str, expected: StoreError) {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let mut fixture = FailureChild::start(root.path(), mode);
    assert_eq!(
        fixture
            .lines
            .recv_timeout(DEADLINE)
            .expect("retained failure acknowledgement deadline"),
        format!("RETAINED_{expected:?}")
    );
    assert!(fixture.child.try_wait().unwrap().is_none());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    fixture.child.kill().unwrap();
    assert!(
        !fixture
            .child
            .wait_timeout(DEADLINE)
            .unwrap()
            .expect("failed child exit deadline")
            .success()
    );
    fixture.reaped = true;
    fixture.reader.take().unwrap().join().unwrap();
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
}

struct FailureChild {
    child: Child,
    lines: blocking::Receiver<String>,
    reader: Option<JoinHandle<()>>,
    reaped: bool,
}
impl FailureChild {
    fn start(root: &Path, mode: &str) -> Self {
        let child = ProcessCommand::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "persistence::store::tests::failure_child",
                "--ignored",
                "--nocapture",
                "--quiet",
            ])
            .env("TAVIOLO_STORE_TEST_ROOT", root)
            .env("TAVIOLO_STORE_TEST_MODE", mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let (sender, lines) = blocking::channel();
        let mut fixture = Self {
            child,
            lines,
            reader: None,
            reaped: false,
        };
        let stdout = fixture.child.stdout.take().unwrap();
        fixture.reader = Some(thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(line) if line.starts_with("RETAINED_") => {
                        if sender.send(line).is_err() {
                            return;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        }));
        fixture
    }
}
impl Drop for FailureChild {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
