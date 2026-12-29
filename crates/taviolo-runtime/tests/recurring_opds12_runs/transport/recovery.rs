use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
    time::Instant,
};
use taviolo_core::security::{LibraryId, PrincipalId};
use taviolo_runtime::persistence::acquisitions::{Opds12RunDeferReason, RecurringOpds12RunId};

#[test]
#[ignore = "owned dispatched OPDS 1.2 HTTP child invoked and killed by bounded parent"]
fn dispatched_owned_opds12_http_child() {
    let parent =
        std::path::PathBuf::from(std::env::var_os("TAVIOLO_OWNED_OPDS_HTTP_ROOT").unwrap());
    let origin = std::env::var("TAVIOLO_OWNED_OPDS_HTTP_ORIGIN").unwrap();
    let address: SocketAddr = std::env::var("TAVIOLO_OWNED_OPDS_HTTP_ADDRESS")
        .unwrap()
        .parse()
        .unwrap();
    let f = Fixture::at_root(tempfile::tempdir_in(&parent).unwrap(), IntervalCatchUp::All);
    let (run, input) = block_on(async {
        let c = f.owner.client();
        let config = c
            .revise_opds12_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                1,
                Opds12SourceConfigurationInput {
                    document: SourceUri::from_owned(format!("{origin}/catalog")).unwrap(),
                    limits: limits().opds,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let run = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    configuration: config,
                    ..f.input(100)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("owned child original claim missing")
        };
        (
            run,
            Opds12RunExecutionInput {
                principal: f.scope.principal,
                library: f.scope.library,
                lease: claim.lease,
                limits: limits(),
                on_failure: Opds12RunFailureDisposition::Fail,
            },
        )
    });
    let mut marker = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(parent.join("http.pending"))
        .unwrap();
    marker
        .write_all(
            &serde_json::to_vec(&(
                f.root.path(),
                f.scope.principal.0,
                f.scope.library.0,
                run.id.get(),
            ))
            .unwrap(),
        )
        .unwrap();
    marker.sync_all().unwrap();
    drop(marker);
    std::fs::rename(parent.join("http.pending"), parent.join("http.ready")).unwrap();
    let http = source(&origin, address);
    let _ = http.observe_opds12_run(&f.owner, input);
    panic!("owned held child must be killed before an observation completes");
}

#[test]
fn killed_and_reaped_dispatched_opds12_owner_retains_uncertain_original_capacity_until_bounded_keyless_recovery_without_redispatch()
 {
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let (_release, gate) = tokio::sync::watch::channel(false);
    let network = HttpFixture::new(move |_| {
        Reply::Hold {
        prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 10000\r\n\r\n<feed xmlns=\"http://www.w3.org/2005/Atom\">".to_vec(),
        suffix: vec![],
        gate: gate.clone(),
    }
    });
    let origin = format!(
        "http://owned-opds12-process.test:{}",
        network.address.port()
    );
    let parent = tempfile::tempdir().unwrap();
    let mut child = Child(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "transport::recovery::dispatched_owned_opds12_http_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAVIOLO_OWNED_OPDS_HTTP_ROOT", parent.path())
            .env("TAVIOLO_OWNED_OPDS_HTTP_ORIGIN", &origin)
            .env(
                "TAVIOLO_OWNED_OPDS_HTTP_ADDRESS",
                network.address.to_string(),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let marker = parent.path().join("http.ready");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !marker.exists() || network.requests().is_empty() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned OPDS 1.2 child exited before actual held-read readiness"
        );
        assert!(
            Instant::now() < deadline,
            "owned OPDS 1.2 child 20-second actual HTTP readiness deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    assert_eq!(network.requests().len(), 1);
    network.close();
    let bytes = std::fs::read(marker).unwrap();
    assert!(bytes.len() <= 2048);
    let (root, p, l, id): (std::path::PathBuf, u128, u128, u64) =
        serde_json::from_slice(&bytes).unwrap();
    assert_eq!(root.parent(), Some(parent.path()));
    let key = std::fs::read(root.join("acquisition.key")).unwrap();
    std::fs::rename(
        root.join("acquisition.key"),
        root.join("retained-original-http.key"),
    )
    .unwrap();
    let (principal, library, id) = (
        PrincipalId(p),
        LibraryId(l),
        RecurringOpds12RunId::from_u64(id).unwrap(),
    );
    let owner = StoreOwner::open(&root, NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let held = c
            .inspect_recurring_opds12_run_lease(principal, library, true, id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(held.record.state, JobState::Running);
        assert_eq!(held.record.attempts, 1);
        assert!(
            c.inspect_recurring_opds12_run_observation(principal, library, true, id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_opds12_document_head(
                principal,
                library,
                true,
                held.record.configuration.reference.source
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(matches!(
            c.claim_recurring_opds12_run(principal, library, true, id, limits())
                .await
                .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::AlreadyHeld)
        ));
        assert!(
            c.reconcile_recurring_opds12_run(
                principal,
                library,
                true,
                held.lease,
                Opds12RunFailureDisposition::Fail
            )
            .await
            .is_err()
        );
        let recovered = c
            .recover_recurring_opds12_runs(principal, library, true, NonZeroU8::MIN)
            .await
            .unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(
            recovered[0].state,
            JobState::Reconciling {
                cancel_requested: false
            }
        );
        assert!(
            c.inspect_recurring_opds12_run_lease(principal, library, true, id)
                .await
                .unwrap()
                .is_some()
        );
        let retired = c
            .reconcile_recurring_opds12_run(
                principal,
                library,
                true,
                held.lease,
                Opds12RunFailureDisposition::Fail,
            )
            .await
            .unwrap();
        assert_eq!(retired.state, JobState::Failed);
        assert_eq!(retired.attempts, 1);
        assert!(
            c.inspect_recurring_opds12_run_lease(principal, library, true, id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.list_http_acquisitions(principal, library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.join("acquisition.key").exists());
    assert_eq!(
        std::fs::read(root.join("retained-original-http.key")).unwrap(),
        key
    );
}
