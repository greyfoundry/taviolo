use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use taviolo_runtime::persistence::{OwnershipError, StateAuthority};
use wait_timeout::ChildExt;

const DEADLINE: Duration = Duration::from_secs(20);
const LOCK_NAME: &str = "instance.lock";

#[test]
#[ignore = "IPC entry point explicitly executed by the cross-process tests"]
fn state_lock_holder_child() {
    let root = std::env::var_os("TAVIOLO_LOCK_TEST_ROOT").expect("parent sets fixture root");
    let _guard = StateAuthority::try_acquire(Path::new(&root)).unwrap();
    println!("LOCK_READY");
    std::io::stdout().flush().unwrap();
    let mut command = [0_u8; 1];
    std::io::stdin().read_exact(&mut command).unwrap();
    assert_eq!(command, *b"R");
}

struct Holder {
    child: Child,
    reader: Option<JoinHandle<()>>,
    reaped: bool,
}

impl Holder {
    fn start(root: &Path) -> Self {
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "state_lock_holder_child",
                "--ignored",
                "--nocapture",
                "--quiet",
            ])
            .env("TAVIOLO_LOCK_TEST_ROOT", root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut holder = Self {
            child,
            reader: None,
            reaped: false,
        };
        let stdout = holder.child.stdout.take().unwrap();
        let (send, receive) = mpsc::channel();
        holder.reader = Some(thread::spawn(move || {
            let mut acknowledged = false;
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(line) if line == "LOCK_READY" => {
                        if !acknowledged {
                            let _ = send.send(Ok(()));
                            acknowledged = true;
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        let _ = send.send(Err(error));
                        return;
                    }
                }
            }
            if !acknowledged {
                let _ = send.send(Err(std::io::ErrorKind::UnexpectedEof.into()));
            }
        }));
        receive
            .recv_timeout(DEADLINE)
            .expect("holder must acknowledge acquisition within the test deadline")
            .expect("holder exited before acknowledging acquisition");
        holder
    }

    fn finish(&mut self, crash: bool) -> ExitStatus {
        if crash {
            self.child.kill().unwrap();
        } else {
            let input = self.child.stdin.as_mut().unwrap();
            input.write_all(b"R").unwrap();
            input.flush().unwrap();
        }
        let status = self
            .child
            .wait_timeout(DEADLINE)
            .unwrap()
            .expect("holder must exit within the test deadline");
        self.reaped = true;
        if let Some(reader) = self.reader.take() {
            reader.join().unwrap();
        }
        status
    }
}

impl Drop for Holder {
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

#[test]
fn separate_owner_is_rejected_until_guard_drops() {
    let root = tempfile::tempdir().unwrap();
    let first = StateAuthority::try_acquire(root.path()).unwrap();
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    drop(first);
    let _second = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn acknowledged_process_excludes_parent_until_graceful_exit() {
    let root = tempfile::tempdir().unwrap();
    let mut child = Holder::start(root.path());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    assert!(child.finish(false).success());
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn acknowledged_process_kill_and_reap_releases_lock() {
    let root = tempfile::tempdir().unwrap();
    let mut child = Holder::start(root.path());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    assert!(!child.finish(true).success());
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn child_lexical_alias_has_same_authority_and_canonical_root() {
    let root = tempfile::tempdir().unwrap();
    let mut child = Holder::start(&root.path().join("."));
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    assert!(child.finish(false).success());
    let guard = StateAuthority::try_acquire(&root.path().join(".")).unwrap();
    assert_eq!(guard.root(), std::fs::canonicalize(root.path()).unwrap());
}

#[test]
fn independent_directories_are_not_globally_serialised() {
    let first_root = tempfile::tempdir().unwrap();
    let second_root = tempfile::tempdir().unwrap();
    let _first = StateAuthority::try_acquire(first_root.path()).unwrap();
    let mut second = Holder::start(second_root.path());
    assert!(second.finish(false).success());
}

#[test]
fn spawned_child_does_not_keep_parent_authority_alive() {
    let parent_root = tempfile::tempdir().unwrap();
    let child_root = tempfile::tempdir().unwrap();
    let parent_guard = StateAuthority::try_acquire(parent_root.path()).unwrap();
    let mut child = Holder::start(child_root.path());
    drop(parent_guard);
    let _next = StateAuthority::try_acquire(parent_root.path()).unwrap();
    assert!(child.finish(false).success());
}

#[test]
fn lock_file_persists_and_existing_bytes_are_not_interpreted_or_truncated() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(LOCK_NAME);
    std::fs::write(&path, b"old pid text is not authority").unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    drop(guard);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"old pid text is not authority"
    );
    let _next = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn invalid_paths_fail_without_creating_an_alternative_root() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("missing");
    assert!(matches!(
        StateAuthority::try_acquire(&missing),
        Err(OwnershipError::Io(_))
    ));
    assert!(!missing.exists());
    let regular = root.path().join("regular");
    std::fs::write(&regular, b"data").unwrap();
    assert!(StateAuthority::try_acquire(&regular).is_err());
    std::fs::create_dir(root.path().join(LOCK_NAME)).unwrap();
    assert!(StateAuthority::try_acquire(root.path()).is_err());
}

#[test]
fn displayed_error_does_not_include_the_state_path() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("private-state-path-must-not-be-displayed");
    let error: OwnershipError = match StateAuthority::try_acquire(&missing) {
        Err(error) => error,
        Ok(_) => panic!("missing fixture root must be rejected"),
    };
    assert!(!error.to_string().contains("private-state-path"));
    assert!(std::error::Error::source(&error).is_some());
}

#[cfg(any(unix, windows))]
fn assert_file_symlink_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("sentinel");
    std::fs::write(&target, b"untouched").unwrap();
    let link = root.path().join(LOCK_NAME);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(&target, &link).unwrap();
    assert!(StateAuthority::try_acquire(root.path()).is_err());
    assert_eq!(std::fs::read(target).unwrap(), b"untouched");
}

#[cfg(unix)]
#[test]
fn final_file_symlink_is_rejected_without_changing_its_target() {
    assert_file_symlink_is_rejected();
}

#[cfg(windows)]
#[test]
#[ignore = "requires Windows file-symlink creation; mandatory explicit Windows CI gate"]
fn windows_file_symlink_is_rejected() {
    assert_file_symlink_is_rejected();
}

#[cfg(windows)]
fn create_junction(link: &Path, target: &Path) {
    let shell = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let child = Command::new(shell)
        .args([
            "-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
            "New-Item -ItemType Junction -Path $env:TAVIOLO_FIXTURE_LINK -Target $env:TAVIOLO_FIXTURE_TARGET -ErrorAction Stop | Out-Null",
        ])
        .env("TAVIOLO_FIXTURE_LINK", link)
        .env("TAVIOLO_FIXTURE_TARGET", target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut fixture = Holder {
        child,
        reader: None,
        reaped: false,
    };
    let status = fixture.child.wait_timeout(DEADLINE).unwrap().unwrap();
    fixture.reaped = true;
    assert!(status.success());
}

#[cfg(windows)]
#[test]
fn junction_root_alias_in_another_process_shares_authority() {
    let root = tempfile::tempdir().unwrap();
    let aliases = tempfile::tempdir().unwrap();
    let alias = aliases.path().join("state-alias");
    create_junction(&alias, root.path());
    let mut child = Holder::start(&alias);
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    assert!(child.finish(false).success());
}

#[cfg(windows)]
#[test]
fn junction_at_lock_path_is_rejected_without_changing_target() {
    let root = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let sentinel = target.path().join("sentinel");
    std::fs::write(&sentinel, b"untouched").unwrap();
    create_junction(&root.path().join(LOCK_NAME), target.path());
    assert!(StateAuthority::try_acquire(root.path()).is_err());
    assert_eq!(std::fs::read(sentinel).unwrap(), b"untouched");
}

#[cfg(windows)]
#[test]
fn live_lock_cannot_be_deleted_by_another_open() {
    let root = tempfile::tempdir().unwrap();
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
    assert!(std::fs::remove_file(root.path().join(LOCK_NAME)).is_err());
}

#[cfg(unix)]
#[test]
fn new_lock_file_is_private_to_its_owner() {
    use std::os::unix::fs::MetadataExt;
    let root = tempfile::tempdir().unwrap();
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
    assert_eq!(
        (std::fs::metadata(root.path().join(LOCK_NAME))
            .unwrap()
            .mode()
            & 0o777)
            & !0o600,
        0
    );
}
