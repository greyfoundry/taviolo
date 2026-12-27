use sqlx::{ConnectOptions, Connection};
use std::io::{BufRead, BufReader, Write};
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;
use taviolo_core::security::Action;
use taviolo_runtime::content::{ContentError, LocalContent};
use taviolo_runtime::persistence::acquisitions::{
    AcquisitionCapacity, AcquisitionClaim, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
};
use taviolo_runtime::persistence::local_authority::{
    ProvisionedScope, ProvisioningKey, provision_local_scope,
};
use taviolo_runtime::persistence::{StateAuthority, store::StoreOwner};
use wait_timeout::ChildExt;

const DEADLINE: Duration = Duration::from_secs(20);

fn content_protocol_line(line: &str) -> Option<&str> {
    // Serial libtest may put its label and the flushed marker on one line.
    // Remove only that known label; preserve the full protocol message so the
    // existing exact readiness assertion still rejects unexpected messages.
    let message = line
        .strip_prefix("test content_recovery_child ... ")
        .unwrap_or(line);
    message.starts_with("CONTENT_").then_some(message)
}

#[test]
fn native_child_protocol_preserves_exact_messages_beside_the_serial_harness_label() {
    for marker in [
        "CONTENT_READY",
        "CONTENT_STOPPED",
        "CONTENT_READY_EXTRA",
        "CONTENT_STOPPED trailing",
    ] {
        assert_eq!(content_protocol_line(marker), Some(marker));
        let labelled = format!("test content_recovery_child ... {marker}");
        assert_eq!(content_protocol_line(&labelled), Some(marker));
    }
    for noise in [
        "",
        "running 1 test",
        "test another_child ... CONTENT_READY",
        "prefix CONTENT_READY",
        "test content_recovery_child ... prefix CONTENT_READY",
    ] {
        assert_eq!(content_protocol_line(noise), None);
    }
}

struct OwnedContentChild {
    child: Child,
    lines: mpsc::Receiver<String>,
    reader: Option<JoinHandle<()>>,
    reaped: bool,
}
impl OwnedContentChild {
    fn start(root: &Path, mode: &str) -> Self {
        Self::start_with_harness(root, mode, false)
    }
    fn start_with_harness(root: &Path, mode: &str, serial_harness: bool) -> Self {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--ignored",
                "--exact",
                "content_recovery_child",
                "--nocapture",
            ])
            .env("TAVIOLO_CONTENT_TEST_ROOT", root)
            .env("TAVIOLO_CONTENT_TEST_MODE", mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if serial_harness {
            command.arg("--test-threads=1");
        }
        let mut child = command.spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, lines) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(message) = content_protocol_line(&line)
                    && sender.send(message.to_owned()).is_err()
                {
                    break;
                }
            }
        });
        let result = Self {
            child,
            lines,
            reader: Some(reader),
            reaped: false,
        };
        assert_eq!(
            result.lines.recv_timeout(DEADLINE).unwrap(),
            "CONTENT_READY"
        );
        result
    }
    fn kill_and_reap(&mut self) {
        self.child.kill().unwrap();
        let status = self
            .child
            .wait_timeout(DEADLINE)
            .unwrap()
            .expect("owned content child exit deadline");
        assert!(!status.success());
        self.reaped = true;
        self.reader.take().unwrap().join().unwrap();
    }
}
impl Drop for OwnedContentChild {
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
#[ignore = "owned IPC fixture, invoked by bounded content process tests"]
fn content_recovery_child() {
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_CONTENT_TEST_ROOT").unwrap());
    let mode = std::env::var("TAVIOLO_CONTENT_TEST_MODE").unwrap();
    let (_, owner, claim) = setup(&root, 100);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut writer = content.begin(claim.lease).unwrap();
    writer.append(0, b"actual killed-process bytes").unwrap();
    fn hold() {
        println!("CONTENT_READY");
        std::io::stdout().flush().unwrap();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
    }
    match mode.as_str() {
        "retired" => {
            drop(writer);
            content
                .reconcile_partial(
                    claim.lease,
                    taviolo_runtime::content::PartialDisposition::RetryAt { not_before: 0 },
                )
                .unwrap();
            hold();
        }
        "streaming" => {
            hold();
            drop(writer);
        }
        "prepared" => {
            let sealed = writer.seal().unwrap();
            hold();
            drop(sealed);
        }
        "published" => {
            let published = writer.seal().unwrap().publish().unwrap();
            hold();
            drop(published);
        }
        _ => panic!("unknown owned content fixture"),
    }
    drop(content);
    block_on(owner.shutdown()).unwrap();
    println!("CONTENT_STOPPED");
}

#[test]
fn process_kill_before_or_after_partial_retirement_preserves_bytes_and_accounting() {
    use taviolo_runtime::content::PartialDisposition;
    for mode in ["streaming", "retired"] {
        let root = tempfile::tempdir().unwrap();
        let mut child = OwnedContentChild::start(root.path(), mode);
        child.kill_and_reap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let recovered = content
            .recover_partials(
                None,
                NonZeroU8::new(1).unwrap(),
                PartialDisposition::RetryAt { not_before: 0 },
            )
            .unwrap();
        assert!(recovered.blocked.is_empty());
        assert_eq!(recovered.reconciled.len(), usize::from(mode == "streaming"));
        assert!(
            block_on(owner.client().claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
                NonZeroU16::new(600).unwrap()
            ))
            .unwrap()
            .is_none()
        );
        let retry = block_on(owner.client().claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 200).unwrap(),
            NonZeroU16::new(600).unwrap(),
        ))
        .unwrap()
        .unwrap();
        assert_eq!(retry.record.snapshot.attempts, 2);
        let partials = std::fs::read_dir(root.path().join("content-v1/staging"))
            .unwrap()
            .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(partials, vec![b"actual killed-process bytes".to_vec()]);
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn actual_process_kill_preserves_partials_and_recovers_only_verified_prepared_work() {
    check_killed_content_recovery(false);
}

#[test]
fn serial_harness_child_preserves_owned_native_recovery_after_real_kill() {
    check_killed_content_recovery(true);
}

fn check_killed_content_recovery(serial_harness: bool) {
    use taviolo_core::security::{LibraryId, PrincipalId};
    for mode in ["streaming", "prepared", "published"] {
        let root = tempfile::tempdir().unwrap();
        let mut child = OwnedContentChild::start_with_harness(root.path(), mode, serial_harness);
        assert!(child.child.try_wait().unwrap().is_none());
        assert!(matches!(
            StateAuthority::try_acquire(root.path()),
            Err(taviolo_runtime::persistence::OwnershipError::AlreadyOwned)
        ));
        child.kill_and_reap();
        assert_eq!(counts(root.path()), (0, 0, 1, 100));
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(
            owner
                .client()
                .reconcile_acquisition_leases(NonZeroU8::new(8).unwrap()),
        )
        .unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let recovery = content
            .recover_prepared(None, NonZeroU8::new(8).unwrap())
            .unwrap();
        assert!(recovery.blocked.is_empty());
        if mode == "streaming" {
            assert!(recovery.completed.is_empty());
            assert_eq!(
                std::fs::read_dir(root.path().join("content-v1/staging"))
                    .unwrap()
                    .count(),
                1
            );
        } else {
            assert_eq!(recovery.completed.len(), 1);
            assert_eq!(
                content
                    .verify_asset(PrincipalId(1), LibraryId(1), recovery.completed[0].id, true)
                    .unwrap()
                    .asset,
                recovery.completed[0]
            );
        }
        drop(content);
        block_on(owner.shutdown()).unwrap();
        if mode == "streaming" {
            assert_eq!(counts(root.path()), (0, 0, 1, 100));
        } else {
            assert_eq!(counts(root.path()), (1, 1, 0, 0));
        }
    }
}

#[test]
fn scoped_native_writer_keeps_root_owned_and_database_responsive_until_join() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), 100);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let (entered, waiting) = mpsc::channel();
    let (release, proceed) = mpsc::channel();
    let asset = std::thread::scope(|threads| {
        let context = &content;
        let worker = threads.spawn(move || {
            let mut writer = context.begin(claim.lease).unwrap();
            writer.append(0, b"scoped physical writer").unwrap();
            entered.send(()).unwrap();
            proceed.recv_timeout(DEADLINE).unwrap();
            writer.seal().unwrap().publish().unwrap().commit().unwrap()
        });
        waiting.recv_timeout(DEADLINE).unwrap();
        assert!(matches!(
            StateAuthority::try_acquire(root.path()),
            Err(taviolo_runtime::persistence::OwnershipError::AlreadyOwned)
        ));
        assert!(
            block_on(owner.client().check_local_authority(
                scope.principal,
                scope.library,
                Action::ReadCatalogue,
                true
            ))
            .unwrap()
        );
        for _ in 0..8 {
            block_on(owner.client().cancel_acquisition(
                scope.principal,
                scope.library,
                true,
                claim.record.id,
            ))
            .unwrap();
        }
        release.send(()).unwrap();
        worker.join().unwrap()
    });
    assert_eq!(
        content
            .verify_asset(scope.principal, scope.library, asset.id, true)
            .unwrap()
            .asset,
        asset
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
    drop(StateAuthority::try_acquire(root.path()).unwrap());
    assert_eq!(counts(root.path()), (1, 1, 0, 0));
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[cfg(any(unix, windows))]
fn valid_foreign_blob_link_is_rejected(link: impl FnOnce(&Path, &Path) -> std::io::Result<()>) {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("installation");
    std::fs::create_dir(&root).unwrap();
    let (scope, owner, claim) = setup(&root, 100);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut stage = content.begin(claim.lease).unwrap();
    stage.append(0, b"valid foreign target").unwrap();
    let asset = stage.seal().unwrap().publish().unwrap().commit().unwrap();
    drop(content);
    let name = root.join("content-v1/objects").join(hex(&asset.sha256));
    let foreign = parent.path().join("foreign-original");
    std::fs::rename(&name, &foreign).unwrap();
    link(&foreign, &name).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    assert!(
        content
            .verify_asset(scope.principal, scope.library, asset.id, true)
            .is_err()
    );
    assert_eq!(std::fs::read(&foreign).unwrap(), b"valid foreign target");
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[cfg(unix)]
#[test]
fn native_content_file_and_directory_symlinks_are_rejected_without_following_targets() {
    valid_foreign_blob_link_is_rejected(|target, name| std::os::unix::fs::symlink(target, name));
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("installation");
    std::fs::create_dir(&root).unwrap();
    let (_, owner, _) = setup(&root, 100);
    drop(
        LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap(),
    );
    let original = root.join("content-v1");
    let foreign = parent.path().join("foreign-directory");
    std::fs::rename(&original, &foreign).unwrap();
    std::os::unix::fs::symlink(&foreign, &original).unwrap();
    assert!(
        LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap()
        )
        .is_err()
    );
    assert!(foreign.join("identity").is_file());
    block_on(owner.shutdown()).unwrap();
}

#[cfg(windows)]
#[test]
#[ignore = "requires file symlink privilege; invoked explicitly by Windows CI"]
fn windows_native_content_symlink_is_rejected() {
    valid_foreign_blob_link_is_rejected(|target, name| {
        std::os::windows::fs::symlink_file(target, name)
    });
}

#[cfg(unix)]
#[test]
#[ignore = "owned FIFO fixture, invoked by bounded native content parent"]
fn native_content_fifo_child() {
    use taviolo_core::security::{LibraryId, PrincipalId};
    use taviolo_runtime::content::StoredAssetId;
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_CONTENT_TEST_ROOT").unwrap());
    let owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    assert!(
        content
            .verify_asset(
                PrincipalId(1),
                LibraryId(1),
                StoredAssetId::from_u64(1).unwrap(),
                true
            )
            .is_err()
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
    println!("CONTENT_FIFO_REJECTED");
}

#[cfg(unix)]
#[test]
fn native_content_fifo_is_rejected_by_an_owned_child_with_a_deadline() {
    let root = tempfile::tempdir().unwrap();
    let (_, owner, claim) = setup(root.path(), 100);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut stage = content.begin(claim.lease).unwrap();
    stage.append(0, b"fifo fixture").unwrap();
    let asset = stage.seal().unwrap().publish().unwrap().commit().unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
    let path = root
        .path()
        .join("content-v1/objects")
        .join(hex(&asset.sha256));
    std::fs::rename(&path, root.path().join("fixture-object-backup")).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "native_content_fifo_child",
            "--nocapture",
        ])
        .env("TAVIOLO_CONTENT_TEST_ROOT", root.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let status = child.wait_timeout(DEADLINE).unwrap();
    if status.is_none() {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("native FIFO fixture exceeded deadline");
    }
    assert!(status.unwrap().success());
    let output = child.wait_with_output().unwrap();
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("CONTENT_FIFO_REJECTED")
    );
}
fn setup(root: &Path, max_bytes: u64) -> (ProvisionedScope, StoreOwner, AcquisitionClaim) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("content-recovery").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    let claim = block_on(async {
        let client = owner.client();
        client
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("recovery").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/recovery".into()).unwrap(),
                    max_bytes,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        client
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(8).unwrap(), max_bytes * 8).unwrap(),
                NonZeroU16::new(600).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
    });
    (scope, owner, claim)
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn fixture(root: &Path, sql: &'static str) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
}
fn counts(root: &Path) -> (i64, i64, i64, i64) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let result=sqlx::query_as("SELECT (SELECT count(*) FROM assets),(SELECT count(*) FROM content_blobs),(SELECT active_attempts FROM acquisition_state WHERE id=1),(SELECT reserved_bytes FROM acquisition_state WHERE id=1)").fetch_one(&mut connection).await.unwrap();
        connection.close().await.unwrap();
        result
    })
}

#[test]
fn native_stage_schema_requires_streaming_entry_before_any_finalization() {
    let root = tempfile::tempdir().unwrap();
    let (_, owner, _) = setup(root.path(), 100);
    drop(
        LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap(),
    );
    block_on(owner.shutdown()).unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        for phase in [1_i64, 2] {
            let inserted = sqlx::query("INSERT INTO acquisition_stages(id,job_id,incarnation,generation,owner,storage_id,phase,sha256,byte_length) SELECT x'11111111111111111111111111111111',j.id,s.execution_incarnation,a.generation,a.owner,r.id,?,zeroblob(32),0 FROM acquisition_jobs j JOIN acquisition_attempts a ON a.job_id=j.id JOIN acquisition_state s ON s.id=j.state_id JOIN storage_roots r ON r.name='native-local'")
                .bind(phase).execute(&mut c).await;
            assert!(
                inserted.is_err(),
                "prepared/completed stages require the prior streaming transition"
            );
        }
        let inserted = sqlx::query("INSERT INTO acquisition_stages(id,job_id,incarnation,generation,owner,storage_id,phase) SELECT x'11111111111111111111111111111111',j.id,s.execution_incarnation,a.generation,a.owner,r.id,0 FROM acquisition_jobs j JOIN acquisition_attempts a ON a.job_id=j.id JOIN acquisition_state s ON s.id=j.state_id JOIN storage_roots r ON r.name='native-local'")
            .execute(&mut c).await.unwrap();
        assert_eq!(inserted.rows_affected(), 1);
        assert!(
            sqlx::query("UPDATE acquisition_stages SET phase=2,sha256=zeroblob(32),byte_length=0")
                .execute(&mut c)
                .await
                .is_err()
        );
        assert!(
            sqlx::query(
                "UPDATE acquisition_stages SET phase=1,sha256=zeroblob(32),byte_length=101"
            )
            .execute(&mut c)
            .await
            .is_err()
        );
        sqlx::query("UPDATE acquisition_stages SET phase=1,sha256=zeroblob(32),byte_length=0")
            .execute(&mut c)
            .await
            .unwrap();
        assert!(
            sqlx::query("UPDATE acquisition_stages SET phase=2")
                .execute(&mut c)
                .await
                .is_err()
        );
        let completed: i64 = sqlx::query_scalar("SELECT count(*) FROM acquisition_results")
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert_eq!(completed, 0);
        c.close().await.unwrap();
    });
}

#[test]
fn blocked_recovery_cursor_allows_later_prepared_work_without_releasing_the_blocked_attempt() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, first) = setup(root.path(), 100);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut writer = content.begin(first.lease).unwrap();
    writer.append(0, b"blocked candidate").unwrap();
    let sealed = writer.seal().unwrap();
    let destination = root
        .path()
        .join("content-v1/objects")
        .join(hex(&sealed.digest()));
    std::fs::write(&destination, b"unrelated original").unwrap();
    drop(sealed);
    let second = block_on(async {
        let client = owner.client();
        client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("later-prepared").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/later".into()).unwrap(),
                    100,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        client
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 200).unwrap(),
                NonZeroU16::new(600).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
    });
    let mut writer = content.begin(second.lease).unwrap();
    writer.append(0, b"later valid content").unwrap();
    drop(writer.seal().unwrap());
    let blocked = content
        .recover_prepared(None, NonZeroU8::new(1).unwrap())
        .unwrap();
    assert!(blocked.completed.is_empty());
    assert_eq!(blocked.blocked.len(), 1);
    assert_eq!(blocked.blocked[0].job, first.record.id);
    assert_eq!(blocked.last_examined, Some(first.record.id));
    let later = content
        .recover_prepared(blocked.last_examined, NonZeroU8::new(1).unwrap())
        .unwrap();
    assert!(later.blocked.is_empty());
    assert_eq!(later.completed.len(), 1);
    assert_eq!(later.last_examined, Some(second.record.id));
    assert_eq!(
        content
            .verify_asset(scope.principal, scope.library, later.completed[0].id, true)
            .unwrap()
            .asset,
        later.completed[0]
    );
    assert!(
        content
            .acquisition_result(scope.principal, scope.library, first.record.id, true)
            .unwrap()
            .is_none()
    );
    assert_eq!(std::fs::read(destination).unwrap(), b"unrelated original");
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(counts(root.path()), (1, 1, 1, 100));
}

#[test]
fn equal_bytes_share_one_blob_but_distinct_jobs_keep_distinct_library_assets() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), 100);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap();
    let mut stage = content.begin(claim.lease).unwrap();
    stage.append(0, b"same bytes").unwrap();
    let first = stage.seal().unwrap().publish().unwrap().commit().unwrap();
    let second = block_on(async {
        let client = owner.client();
        client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("another").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/another".into()).unwrap(),
                    100,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        client
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 200).unwrap(),
                NonZeroU16::new(600).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
    });
    let mut stage = content.begin(second.lease).unwrap();
    stage.append(0, b"same bytes").unwrap();
    let second = stage.seal().unwrap().publish().unwrap().commit().unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(first.sha256, second.sha256);
    assert_eq!(
        std::fs::read_dir(root.path().join("content-v1/objects"))
            .unwrap()
            .count(),
        1
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(counts(root.path()), (2, 1, 0, 0));
}

#[test]
fn existing_wrong_final_bytes_are_preserved_and_never_marked_successful() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), 100);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut stage = content.begin(claim.lease).unwrap();
    stage.append(0, b"new candidate").unwrap();
    let sealed = stage.seal().unwrap();
    let destination = root
        .path()
        .join("content-v1/objects")
        .join(hex(&sealed.digest()));
    std::fs::write(&destination, b"unrelated original").unwrap();
    assert!(sealed.publish().is_err());
    assert_eq!(std::fs::read(&destination).unwrap(), b"unrelated original");
    assert!(
        content
            .acquisition_result(scope.principal, scope.library, claim.record.id, true)
            .unwrap()
            .is_none()
    );
    let recovery = content
        .recover_prepared(None, NonZeroU8::new(1).unwrap())
        .unwrap();
    assert!(recovery.completed.is_empty());
    assert_eq!(recovery.blocked.len(), 1);
    assert_eq!(recovery.last_examined, Some(claim.record.id));
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(counts(root.path()), (0, 0, 1, 100));
}

#[test]
fn prepared_or_published_files_recover_without_source_key_after_actual_reopen() {
    for publish in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner, claim) = setup(root.path(), 100);
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut stage = content.begin(claim.lease).unwrap();
        stage.append(0, b"recoverable native bytes").unwrap();
        let sealed = stage.seal().unwrap();
        if publish {
            drop(sealed.publish().unwrap());
        } else {
            drop(sealed);
        }
        drop(content);
        block_on(owner.shutdown()).unwrap();
        std::fs::rename(
            root.path().join("acquisition.key"),
            root.path().join("fixture-source-key-backup"),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let recovery = content
            .recover_prepared(None, NonZeroU8::new(1).unwrap())
            .unwrap();
        assert!(recovery.blocked.is_empty());
        assert_eq!(recovery.completed.len(), 1);
        let asset = recovery.completed[0];
        assert_eq!(
            content
                .verify_asset(scope.principal, scope.library, asset.id, true)
                .unwrap()
                .asset,
            asset
        );
        assert!(
            content
                .recover_prepared(None, NonZeroU8::new(1).unwrap())
                .unwrap()
                .completed
                .is_empty()
        );
        assert!(!root.path().join("acquisition.key").exists());
        drop(content);
        block_on(owner.shutdown()).unwrap();
        assert_eq!(counts(root.path()), (1, 1, 0, 0));
    }
}

#[test]
fn same_length_corruption_and_truncation_are_observed_in_actual_native_reads() {
    for replacement in [b"CORRUPT!!".as_slice(), b"short".as_slice()] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner, claim) = setup(root.path(), 100);
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut stage = content.begin(claim.lease).unwrap();
        stage.append(0, b"original!").unwrap();
        let asset = stage.seal().unwrap().publish().unwrap().commit().unwrap();
        drop(content);
        let path = root
            .path()
            .join("content-v1/objects")
            .join(hex(&asset.sha256));
        std::fs::write(&path, replacement).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            content.verify_asset(scope.principal, scope.library, asset.id, true),
            Err(ContentError::Integrity)
        ));
        assert_eq!(
            content
                .acquisition_result(scope.principal, scope.library, claim.record.id, true)
                .unwrap(),
            Some(asset)
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn missing_wrong_or_partial_registered_storage_identity_is_never_regenerated() {
    for mode in ["missing", "wrong", "partial"] {
        let root = tempfile::tempdir().unwrap();
        let (_, owner, _) = setup(root.path(), 100);
        drop(
            LocalContent::open(
                &owner,
                NonZeroU16::new(1).unwrap(),
                NonZeroU16::new(1).unwrap(),
            )
            .unwrap(),
        );
        let path = root.path().join("content-v1/identity");
        let original = std::fs::read(&path).unwrap();
        match mode {
            "missing" => {
                std::fs::rename(&path, root.path().join("fixture-identity-backup")).unwrap()
            }
            "wrong" => {
                let mut changed = original.clone();
                *changed.last_mut().unwrap() ^= 1;
                std::fs::write(&path, changed).unwrap();
            }
            _ => std::fs::write(&path, b"partial").unwrap(),
        }
        let before = std::fs::read(&path).ok();
        assert!(
            LocalContent::open(
                &owner,
                NonZeroU16::new(1).unwrap(),
                NonZeroU16::new(1).unwrap()
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&path).ok(), before);
        if mode == "missing" {
            std::fs::rename(root.path().join("fixture-identity-backup"), &path).unwrap();
        } else {
            std::fs::write(&path, &original).unwrap();
        }
        drop(
            LocalContent::open(
                &owner,
                NonZeroU16::new(1).unwrap(),
                NonZeroU16::new(1).unwrap(),
            )
            .unwrap(),
        );
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn ignored_result_and_real_deferred_commit_failure_leave_a_recoverable_single_result() {
    for (sql, expected) in [
        (
            "CREATE TRIGGER fixture_ignore_result BEFORE INSERT ON acquisition_results BEGIN SELECT RAISE(IGNORE); END;",
            ContentError::Integrity,
        ),
        (
            "CREATE TABLE fixture_parent(id INTEGER PRIMARY KEY);CREATE TABLE fixture_child(id INTEGER REFERENCES fixture_parent(id) DEFERRABLE INITIALLY DEFERRED);CREATE TRIGGER fixture_content_commit AFTER INSERT ON acquisition_results BEGIN INSERT INTO fixture_child VALUES(1);END;",
            ContentError::OutcomeUnknown,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner, claim) = setup(root.path(), 100);
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut stage = content.begin(claim.lease).unwrap();
        stage.append(0, b"native transaction fixture").unwrap();
        drop(stage.seal().unwrap());
        drop(content);
        block_on(owner.shutdown()).unwrap();
        fixture(root.path(), sql);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let recovery = content
            .recover_prepared(None, NonZeroU8::new(1).unwrap())
            .unwrap();
        assert!(recovery.completed.is_empty());
        assert_eq!(recovery.blocked[0].error, expected);
        assert!(
            content
                .acquisition_result(scope.principal, scope.library, claim.record.id, true)
                .unwrap()
                .is_none()
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
        assert_eq!(counts(root.path()), (0, 0, 1, 100));
        fixture(
            root.path(),
            "DROP TRIGGER IF EXISTS fixture_ignore_result;DROP TRIGGER IF EXISTS fixture_content_commit;",
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let recovery = content
            .recover_prepared(None, NonZeroU8::new(1).unwrap())
            .unwrap();
        assert_eq!(recovery.completed.len(), 1);
        assert!(recovery.blocked.is_empty());
        drop(content);
        block_on(owner.shutdown()).unwrap();
        assert_eq!(counts(root.path()), (1, 1, 0, 0));
    }
}
