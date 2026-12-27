use std::{
    ffi::OsString,
    num::{NonZeroU16, NonZeroU32},
    process::{Command, Output, Stdio},
    time::Duration,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    content::{LocalContent, PartialDisposition},
    execution::native,
    persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionId, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use wait_timeout::ChildExt;

struct Setup {
    _directory: tempfile::TempDir,
    root: std::path::PathBuf,
    config_path: std::path::PathBuf,
    scope: ProvisionedScope,
}
impl Setup {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let config_path = directory.path().join("operator.json");
        std::fs::write(
            &config_path,
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1, "state_root": root, "max_parallelism": 2,
            }))
            .unwrap(),
        )
        .unwrap();
        let scope =
            provision_local_scope(&root, &ProvisioningKey::parse("cancellation").unwrap()).unwrap();
        let setup = Self {
            _directory: directory,
            root,
            config_path,
            scope,
        };
        native::set_download_grant(&setup.config(), setup.scope, true).unwrap();
        setup
    }
    fn config(&self) -> BootstrapConfig {
        BootstrapConfig::from_file(&self.config_path).unwrap()
    }
    fn admit(&self, key: &str) -> AcquisitionId {
        let owner = StoreOwner::open(&self.root, NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let job = owner
                .client()
                .admit_http_acquisition(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    &AcquisitionKey::parse(key).unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/cancellation".into())
                            .unwrap(),
                        256,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(32).unwrap(),
                )
                .await
                .unwrap()
                .record
                .id;
            owner.shutdown().await.unwrap();
            job
        })
    }
    fn call(&self, command: &str, job: AcquisitionId) -> Output {
        self.call_as(self.scope, command, job)
    }
    fn call_as(&self, scope: ProvisionedScope, command: &str, job: AcquisitionId) -> Output {
        let args: Vec<OsString> = vec![
            command.into(),
            "--config".into(),
            self.config_path.as_os_str().to_owned(),
            "--principal".into(),
            scope.principal.0.to_string().into(),
            "--library".into(),
            scope.library.0.to_string().into(),
            "--job".into(),
            job.get().to_string().into(),
        ];
        let mut child = Command::new(env!("CARGO_BIN_EXE_taviolo"))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if !matches!(child.wait_timeout(Duration::from_secs(20)), Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("cancellation fixture deadline");
        }
        child.wait_with_output().unwrap()
    }
}
fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn success(output: Output) -> String {
    assert_eq!(output.status.code(), Some(0), "command must succeed");
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn cancellation_targets_one_pending_job_and_replays_without_source_access() {
    let setup = Setup::new();
    let first = setup.admit("cancel-this");
    let second = setup.admit("keep-this");
    std::fs::remove_file(setup.root.join("acquisition.key")).unwrap();
    let result = success(setup.call("cancel-http", first));
    assert!(result.contains(&format!("job {}", first.get())));
    assert!(result.contains("state Cancelled, attempts 0"));
    assert_eq!(success(setup.call("cancel-http", first)), result);
    let other = success(setup.call("inspect-http", second));
    assert!(other.contains("state Ready {"));
    assert!(other.contains("attempts 0"));
    assert!(!setup.root.join("acquisition.key").exists());
    assert!(!setup.root.join("content-v1").exists());
    assert!(!result.contains("fixture.invalid"));
    assert!(!result.contains(&setup.root.display().to_string()));
}

#[test]
fn cancellation_requires_the_current_job_scope_and_download_grant() {
    let setup = Setup::new();
    let job = setup.admit("scoped-job");
    let other = provision_local_scope(
        &setup.root,
        &ProvisioningKey::parse("other-library").unwrap(),
    )
    .unwrap();
    native::set_download_grant(&setup.config(), other, true).unwrap();
    for (scope, id) in [
        (other, job),
        (setup.scope, AcquisitionId::from_u64(999).unwrap()),
    ] {
        let output = setup.call_as(scope, "cancel-http", id);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(output.stderr, b"native content record unavailable\n");
    }
    native::set_download_grant(&setup.config(), setup.scope, false).unwrap();
    let output = setup.call("cancel-http", job);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        output.stderr,
        b"state store operation failed: acquisition permission denied\n"
    );
    native::set_download_grant(&setup.config(), setup.scope, true).unwrap();
    let record = native::inspect_http(&setup.config(), setup.scope, job)
        .unwrap()
        .unwrap();
    assert_eq!(record.snapshot.attempts, 0);
    assert!(format!("{:?}", record.snapshot.state).starts_with("Ready {"));
}

#[test]
fn cancellation_preserves_completed_assets_and_failed_retained_partials() {
    for complete in [true, false] {
        let setup = Setup::new();
        let job = setup.admit("terminal-job");
        let owner = StoreOwner::open(&setup.root, NonZeroU16::new(8).unwrap()).unwrap();
        let claim = block_on(owner.client().claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::MIN, 256).unwrap(),
            NonZeroU16::new(600).unwrap(),
        ))
        .unwrap()
        .unwrap();
        let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        writer.append(0, b"terminal fixture bytes").unwrap();
        let asset = if complete {
            Some(writer.seal().unwrap().publish().unwrap().commit().unwrap())
        } else {
            drop(writer);
            content
                .reconcile_partial(claim.lease, PartialDisposition::Fail)
                .unwrap();
            None
        };
        drop(content);
        block_on(owner.shutdown()).unwrap();
        let output = success(setup.call("cancel-http", job));
        let state = if complete { "Completed" } else { "Failed" };
        assert!(output.contains(&format!("state {state}, attempts 1")));
        assert_eq!(success(setup.call("cancel-http", job)), output);
        if let Some(asset) = asset {
            assert_eq!(
                native::verify_asset(&setup.config(), setup.scope, asset.id).unwrap(),
                asset
            );
        } else {
            let batch =
                native::list_retained_partials(&setup.config(), None, std::num::NonZeroU8::MIN)
                    .unwrap();
            assert_eq!(batch.entries.len(), 1);
            assert_eq!(batch.entries[0].job, job);
            assert_eq!(batch.entries[0].retained_reservation_bytes, 256);
        }
    }
}

#[test]
fn cancellation_keeps_unknown_attempt_slots_bytes_and_partial_content() {
    let setup = Setup::new();
    let job = setup.admit("active-job");
    let _next = setup.admit("next-job");
    let owner = StoreOwner::open(&setup.root, NonZeroU16::new(8).unwrap()).unwrap();
    let claim = block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(NonZeroU16::MIN, 1024).unwrap(),
        NonZeroU16::new(600).unwrap(),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(claim.record.id, job);
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let mut writer = content.begin(claim.lease).unwrap();
    writer.append(0, b"retained cancellation bytes").unwrap();
    drop(writer);
    drop(content);
    block_on(owner.shutdown()).unwrap();

    let output = success(setup.call("cancel-http", job));
    assert!(output.contains("state Cancelling, attempts 1"));
    assert!(output.contains("physical stop not confirmed"));
    let owner = StoreOwner::open(&setup.root, NonZeroU16::new(8).unwrap()).unwrap();
    for (slots, bytes) in [(1, 1024), (8, 256)] {
        assert!(
            block_on(owner.client().claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(slots).unwrap(), bytes).unwrap(),
                NonZeroU16::new(600).unwrap(),
            ))
            .unwrap()
            .is_none()
        );
    }
    let record = block_on(owner.client().inspect_acquisition(
        setup.scope.principal,
        setup.scope.library,
        true,
        job,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(record.snapshot.attempts, 1);
    assert_eq!(format!("{:?}", record.snapshot.state), "Cancelling");
    block_on(owner.shutdown()).unwrap();
    let partials = std::fs::read_dir(setup.root.join("content-v1/staging"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(partials, vec![b"retained cancellation bytes".to_vec()]);
}

#[test]
fn cancellation_does_not_bypass_an_existing_store_owner() {
    let setup = Setup::new();
    let job = setup.admit("owned-job");
    let owner = StoreOwner::open(&setup.root, NonZeroU16::new(8).unwrap()).unwrap();
    let output = setup.call("cancel-http", job);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains(&setup.root.display().to_string()));
    let record = block_on(owner.client().inspect_acquisition(
        setup.scope.principal,
        setup.scope.library,
        true,
        job,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(record.snapshot.attempts, 0);
    assert!(format!("{:?}", record.snapshot.state).starts_with("Ready {"));
    block_on(owner.shutdown()).unwrap();
}
