use std::{
    num::{NonZeroU16, NonZeroU32},
    process::{Command, Stdio},
    time::Duration,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native,
    persistence::{
        acquisitions::{AcquisitionId, AcquisitionKey, HttpAcquisitionRequest, SourceUri},
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use wait_timeout::ChildExt;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
struct Setup {
    directory: tempfile::TempDir,
    scope: ProvisionedScope,
}
impl Setup {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("queue").unwrap()).unwrap();
        std::fs::write(
            directory.path().join("operator.json"),
            serde_json::to_vec(&serde_json::json!({
                "schema_version":1, "state_root":root, "max_parallelism":2
            }))
            .unwrap(),
        )
        .unwrap();
        let setup = Self { directory, scope };
        native::set_download_grant(&setup.config(), scope, true).unwrap();
        setup
    }
    fn config(&self) -> BootstrapConfig {
        BootstrapConfig::from_file(&self.directory.path().join("operator.json")).unwrap()
    }
    fn admit(&self, key: &str) -> AcquisitionId {
        let owner =
            StoreOwner::open(&self.directory.path().join("state"), NonZeroU16::MIN).unwrap();
        block_on(async {
            let record = owner
                .client()
                .admit_http_acquisition(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    &AcquisitionKey::parse(key).unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned(
                            "https://fixture.invalid/queue-private-source".into(),
                        )
                        .unwrap(),
                        256,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(300).unwrap(),
                )
                .await
                .unwrap()
                .record;
            owner.shutdown().await.unwrap();
            record.id
        })
    }
    fn list(&self, after: u64, limit: u8) -> std::process::Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
            .arg("list-http")
            .arg("--config")
            .arg(self.directory.path().join("operator.json"))
            .arg("--principal")
            .arg(self.scope.principal.0.to_string())
            .arg("--library")
            .arg(self.scope.library.0.to_string())
            .arg("--after-job")
            .arg(after.to_string())
            .arg("--limit")
            .arg(limit.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("queue fixture deadline");
        }
        child.wait_with_output().unwrap()
    }
}
fn success(output: std::process::Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(0),
        "queue inspection must succeed"
    );
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

// Missing listing, a claimed job, ignored cursor, or truncated lookahead breaks this test.
#[test]
fn queue_pages_are_bounded_and_continue_after_restart_without_source_access() {
    let setup = Setup::new();
    assert_eq!(
        success(setup.list(0, 2)),
        "HTTP queue: entries 0, next-after-job 0\n"
    );
    let first = setup.admit("one");
    let second = setup.admit("two");
    let third = setup.admit("three");
    std::fs::remove_file(setup.directory.path().join("state/acquisition.key")).unwrap();
    let page = success(setup.list(0, 2));
    assert_eq!(
        page.lines().next().unwrap(),
        format!("HTTP queue: entries 2, next-after-job {}", second.get())
    );
    assert!(page.contains(&format!("HTTP job: {}, state Ready", first.get())));
    assert!(page.contains(&format!("HTTP job: {}, state Ready", second.get())));
    assert_eq!(page.matches("attempts 0, max-bytes 256").count(), 2);
    let last = success(setup.list(second.get(), 2));
    assert!(last.starts_with("HTTP queue: entries 1, next-after-job 0\n"));
    assert!(last.contains(&format!("HTTP job: {}, state Ready", third.get())));
    assert_eq!(
        success(setup.list(third.get(), 2)),
        "HTTP queue: entries 0, next-after-job 0\n"
    );
    assert_eq!(success(setup.list(0, 2)), page);
    assert!(!page.contains("fixture.invalid"));
    assert!(!page.contains("queue-private-source"));
    assert!(
        !setup
            .directory
            .path()
            .join("state/acquisition.key")
            .exists()
    );
    assert!(!setup.directory.path().join("state/content-v1").exists());
}

#[test]
fn queue_listing_requires_the_current_grant_and_exclusive_store_owner() {
    let setup = Setup::new();
    let job = setup.admit("observed");
    native::set_download_grant(&setup.config(), setup.scope, false).unwrap();
    let denied = setup.list(0, 1);
    assert!(!denied.status.success());
    assert!(denied.stdout.is_empty());
    assert_eq!(
        String::from_utf8(denied.stderr).unwrap(),
        "state store operation failed: acquisition permission denied\n"
    );
    native::set_download_grant(&setup.config(), setup.scope, true).unwrap();
    let owner = StoreOwner::open(&setup.directory.path().join("state"), NonZeroU16::MIN).unwrap();
    let busy = setup.list(0, 1);
    assert!(!busy.status.success());
    assert!(busy.stdout.is_empty());
    let error = String::from_utf8(busy.stderr).unwrap();
    assert!(!error.contains(&setup.directory.path().display().to_string()));
    block_on(owner.shutdown()).unwrap();
    let before = success(setup.list(0, 1));
    native::cancel_http(&setup.config(), setup.scope, job).unwrap();
    let after = success(setup.list(0, 1));
    assert!(before.contains("state Ready"));
    assert!(after.contains("state Cancelled"));
    assert!(after.starts_with("HTTP queue: entries 1, next-after-job 0\n"));
    assert_eq!(
        success(setup.list(job.get(), 1)),
        "HTTP queue: entries 0, next-after-job 0\n"
    );
}
