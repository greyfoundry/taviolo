//! Private owner lifecycle; connection acknowledgements are injected by tests.

use super::{OwnershipError, StateAuthority};
use std::path::Path;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

#[derive(Debug)]
enum OwnerError<E> {
    Ownership(OwnershipError),
    HostThread(std::io::Error),
    Operation(E),
    ShutdownUnconfirmed,
    WorkerPanicked,
}

impl<E> std::fmt::Display for OwnerError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ownership(_) => "database ownership could not be established",
            Self::HostThread(_) => "database owner thread could not be started",
            Self::Operation(_) => "database operation failed",
            Self::ShutdownUnconfirmed => "database shutdown is unconfirmed; restart required",
            Self::WorkerPanicked => "database owner panicked; restart may be required",
        })
    }
}

impl<E: std::error::Error + 'static> std::error::Error for OwnerError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ownership(error) => Some(error),
            Self::HostThread(error) => Some(error),
            Self::Operation(error) => Some(error),
            Self::ShutdownUnconfirmed | Self::WorkerPanicked => None,
        }
    }
}

#[derive(Default)]
struct ConnectionLifecycle {
    unconfirmed: usize,
}

impl ConnectionLifecycle {
    fn connection_attempted(&mut self) {
        self.unconfirmed = self.unconfirmed.checked_add(1).expect("connection count");
    }

    fn connection_closed(&mut self) {
        self.unconfirmed = self
            .unconfirmed
            .checked_sub(1)
            .expect("close must acknowledge a connection attempt");
    }
}

struct OwnerTask<T, E> {
    worker: JoinHandle<()>,
    result: mpsc::Receiver<Result<T, OwnerError<E>>>,
}

impl<T, E> OwnerTask<T, E> {
    fn wait(self) -> Result<T, OwnerError<E>> {
        self.worker.join().map_err(|_| OwnerError::WorkerPanicked)?;
        self.result.recv().map_err(|_| OwnerError::WorkerPanicked)?
    }
}

fn start_owner<T, E, F>(root: &Path, operation: F) -> Result<OwnerTask<T, E>, OwnerError<E>>
where
    T: Send + 'static,
    E: Send + 'static,
    F: FnOnce(&Path, &mut ConnectionLifecycle) -> Result<T, E> + Send + 'static,
{
    let authority = StateAuthority::try_acquire(root).map_err(OwnerError::Ownership)?;
    let (send, result) = mpsc::channel();
    let worker = thread::Builder::new()
        .name("taviolo-database".into())
        .spawn(move || {
            let result = run_owned(authority, operation);
            // An abandoned receiver does not cancel the owner or its cleanup.
            let _ = send.send(result);
        })
        .map_err(OwnerError::HostThread)?;
    Ok(OwnerTask { worker, result })
}

fn run_owned<T, E>(
    authority: StateAuthority,
    operation: impl FnOnce(&Path, &mut ConnectionLifecycle) -> Result<T, E>,
) -> Result<T, OwnerError<E>> {
    let mut lifecycle = ConnectionLifecycle::default();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        operation(authority.root(), &mut lifecycle)
    }));
    let closed = lifecycle.unconfirmed == 0;
    if closed {
        drop(authority);
    } else {
        // A worker may still own native resources. Only process exit releases us.
        std::mem::forget(authority);
    }
    match outcome {
        Err(_) => Err(OwnerError::WorkerPanicked),
        Ok(_) if !closed => Err(OwnerError::ShutdownUnconfirmed),
        Ok(result) => result.map_err(OwnerError::Operation),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{OwnershipError, StateAuthority};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
    use wait_timeout::ChildExt;

    const DEADLINE: Duration = Duration::from_secs(20);

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum InjectedError {
        Open,
        Close,
        Settings,
        Migration,
    }

    #[test]
    fn authority_precedes_open() {
        let root = tempfile::tempdir().unwrap();
        let _authority = StateAuthority::try_acquire(root.path()).unwrap();
        let opened = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&opened);
        let result = start_owner(root.path(), move |_, _| {
            observed.store(true, Ordering::SeqCst);
            Ok::<_, InjectedError>(())
        });
        assert!(matches!(
            result,
            Err(OwnerError::Ownership(OwnershipError::AlreadyOwned))
        ));
        assert!(!opened.load(Ordering::SeqCst));
    }

    #[test]
    fn authority_survives_abandoned_waiter() {
        let root = tempfile::tempdir().unwrap();
        let (opened, ready) = mpsc::channel();
        let (close, confirmation) = mpsc::channel();
        let task = start_owner(root.path(), move |_, lifecycle| {
            lifecycle.connection_attempted();
            opened.send(()).unwrap();
            let acknowledged = confirmation.recv_timeout(DEADLINE);
            // Fake resources also close on fixture-channel failure.
            lifecycle.connection_closed();
            acknowledged.map_err(|_| InjectedError::Close)
        })
        .unwrap();
        ready.recv_timeout(DEADLINE).unwrap();
        let OwnerTask { worker, result } = task;
        drop(result);
        let contended = matches!(
            StateAuthority::try_acquire(root.path()),
            Err(OwnershipError::AlreadyOwned)
        );
        close.send(()).unwrap();
        worker.join().unwrap();
        assert!(
            contended,
            "abandoning the caller must not release the owner"
        );
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    fn authority_survives_failed_open_or_close() {
        for mode in ["open_error", "close_error"] {
            assert_retained_in_child(mode, "SHUTDOWN_UNCONFIRMED");
        }
    }

    #[test]
    fn authority_survives_worker_unwind() {
        assert_retained_in_child("panic", "WORKER_PANICKED");
    }

    #[test]
    fn one_close_cannot_acknowledge_two_attempts() {
        assert_retained_in_child("partial_close", "SHUTDOWN_UNCONFIRMED");
    }

    #[test]
    fn unconfirmed_success_is_rejected() {
        assert_retained_in_child("unconfirmed_success", "SHUTDOWN_UNCONFIRMED");
    }

    #[test]
    fn confirmed_error_path_releases() {
        for error in [InjectedError::Settings, InjectedError::Migration] {
            let root = tempfile::tempdir().unwrap();
            let task = start_owner(root.path(), move |_, lifecycle| {
                lifecycle.connection_attempted();
                lifecycle.connection_closed();
                Err::<(), _>(error)
            })
            .unwrap();
            assert!(matches!(
                task.wait(),
                Err(OwnerError::Operation(actual)) if actual == error
            ));
            let _next = StateAuthority::try_acquire(root.path()).unwrap();
        }
    }

    #[test]
    fn confirmed_success_releases_after_all_attempts_close() {
        let root = tempfile::tempdir().unwrap();
        let expected = std::fs::canonicalize(root.path()).unwrap();
        let task = start_owner(root.path(), move |canonical, lifecycle| {
            assert_eq!(canonical, expected);
            lifecycle.connection_attempted();
            lifecycle.connection_attempted();
            lifecycle.connection_closed();
            lifecycle.connection_closed();
            Ok::<_, InjectedError>(7)
        })
        .unwrap();
        assert_eq!(task.wait().unwrap(), 7);
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    fn failure_before_connection_attempt_releases() {
        let root = tempfile::tempdir().unwrap();
        let task = start_owner(root.path(), |_, _| Err::<(), _>(InjectedError::Open)).unwrap();
        assert!(matches!(
            task.wait(),
            Err(OwnerError::Operation(InjectedError::Open))
        ));
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    fn unwind_before_connection_attempt_releases() {
        let root = tempfile::tempdir().unwrap();
        let task = start_owner(root.path(), |_, _| -> Result<(), InjectedError> {
            panic!("injected failure before a connection attempt")
        })
        .unwrap();
        assert!(matches!(task.wait(), Err(OwnerError::WorkerPanicked)));
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    #[ignore = "IPC entry point explicitly executed by owner-lifecycle parent tests"]
    fn owner_lifecycle_child() {
        let root = std::env::var_os("TAVIOLO_OWNER_TEST_ROOT").unwrap();
        let mode = std::env::var("TAVIOLO_OWNER_TEST_MODE").unwrap();
        let task = start_owner(Path::new(&root), move |_, lifecycle| {
            lifecycle.connection_attempted();
            println!("OPEN_READY");
            std::io::stdout().flush().unwrap();
            match mode.as_str() {
                "open_error" => Err(InjectedError::Open),
                "close_error" => Err(InjectedError::Close),
                "panic" => panic!("injected owner worker unwind"),
                "partial_close" => {
                    lifecycle.connection_attempted();
                    lifecycle.connection_closed();
                    Err(InjectedError::Close)
                }
                "unconfirmed_success" => Ok(()),
                _ => panic!("unknown fixture mode"),
            }
        })
        .unwrap();
        match task.wait() {
            Err(OwnerError::ShutdownUnconfirmed) => println!("SHUTDOWN_UNCONFIRMED"),
            Err(OwnerError::WorkerPanicked) => println!("WORKER_PANICKED"),
            other => panic!("unexpected fixture result: {other:?}"),
        }
        std::io::stdout().flush().unwrap();
        let mut command = [0_u8; 1];
        std::io::stdin().read_exact(&mut command).unwrap();
        assert_eq!(command, *b"R");
    }

    fn assert_retained_in_child(mode: &str, failure: &str) {
        let root = tempfile::tempdir().unwrap();
        let mut child = OwnerChild::start(root.path(), mode);
        child.expect("OPEN_READY");
        child.expect(failure);
        assert!(child.child.try_wait().unwrap().is_none());
        assert!(matches!(
            StateAuthority::try_acquire(root.path()),
            Err(OwnershipError::AlreadyOwned)
        ));
        child.kill_and_reap();
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    struct OwnerChild {
        child: Child,
        lines: mpsc::Receiver<String>,
        reader: Option<JoinHandle<()>>,
        reaped: bool,
    }

    impl OwnerChild {
        fn start(root: &Path, mode: &str) -> Self {
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "persistence::sqlite::tests::owner_lifecycle_child",
                    "--ignored",
                    "--nocapture",
                    "--quiet",
                ])
                .env("TAVIOLO_OWNER_TEST_ROOT", root)
                .env("TAVIOLO_OWNER_TEST_MODE", mode)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap();
            let (send, lines) = mpsc::channel();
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
                        Ok(line)
                            if matches!(
                                line.as_str(),
                                "OPEN_READY" | "SHUTDOWN_UNCONFIRMED" | "WORKER_PANICKED"
                            ) =>
                        {
                            if send.send(line).is_err() {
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

        fn expect(&self, message: &str) {
            assert_eq!(
                self.lines
                    .recv_timeout(DEADLINE)
                    .expect("child must acknowledge within the fixture deadline"),
                message
            );
        }

        fn kill_and_reap(&mut self) {
            self.child.kill().unwrap();
            let status = self
                .child
                .wait_timeout(DEADLINE)
                .unwrap()
                .expect("child must exit within the fixture deadline");
            self.reaped = true;
            assert!(!status.success());
            self.reader.take().unwrap().join().unwrap();
        }
    }

    impl Drop for OwnerChild {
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
}
