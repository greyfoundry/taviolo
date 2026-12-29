use super::*;
use taviolo_runtime::persistence::acquisitions::{
    AcquisitionError, Opds12RunClaimDecision, Opds12RunClaimLimits, Opds12RunDeferReason,
    Opds12RunFailureDisposition,
};
use taviolo_runtime::persistence::store::RequestError;
fn limits() -> Opds12RunClaimLimits {
    Opds12RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: super::configuration("bounds").limits,
    }
}
#[test]
#[ignore = "owned committed OPDS 1.2 claim invoked and killed by bounded parent"]
fn committed_opds12_claim_child() {
    use std::io::Write;
    let parent = std::path::PathBuf::from(std::env::var_os("TAVIOLO_OWNED_OPDS_RUN_ROOT").unwrap());
    let f = Fixture::at_root(tempfile::tempdir_in(&parent).unwrap(), IntervalCatchUp::All);
    let run = block_on(async {
        let c = f.owner.client();
        let run = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Claimed(_)
        ));
        run
    });
    let mut marker = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(parent.join("claim.pending"))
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
    std::fs::rename(parent.join("claim.pending"), parent.join("claim.ready")).unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
#[test]
fn opds12_killed_and_reaped_owner_recovers_the_original_unstopped_claim_without_key_rotation_or_redispatch()
 {
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_core::security::{LibraryId, PrincipalId};
    use taviolo_runtime::persistence::acquisitions::RecurringOpds12RunId;
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let parent = tempfile::tempdir().unwrap();
    let mut child = Child(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recovery::committed_opds12_claim_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAVIOLO_OWNED_OPDS_RUN_ROOT", parent.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let marker = parent.path().join("claim.ready");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !marker.exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned OPDS claim child exited before checkpoint"
        );
        assert!(
            Instant::now() < deadline,
            "owned OPDS claim checkpoint deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let bytes = std::fs::read(marker).unwrap();
    assert!(bytes.len() <= 2048);
    let (root, p, l, id): (std::path::PathBuf, u128, u128, u64) =
        serde_json::from_slice(&bytes).unwrap();
    assert_eq!(root.parent(), Some(parent.path()));
    let (principal, library) = (PrincipalId(p), LibraryId(l));
    let id = RecurringOpds12RunId::from_u64(id).unwrap();
    std::fs::rename(
        root.join("acquisition.key"),
        root.join("retained-owned-claim.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(&root, NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let original = c
            .inspect_recurring_opds12_run(principal, library, true, id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.state, JobState::Running);
        assert_eq!(original.attempts, 1);
        assert_eq!(original.trigger.cycle.admitted, 0);
        let lease = c
            .inspect_recurring_opds12_run_lease(principal, library, true, id)
            .await
            .unwrap()
            .unwrap()
            .lease;
        assert_eq!(lease.attempt().generation.get(), 1);
        assert_eq!(
            c.renew_recurring_opds12_run(principal, library, true, lease, NonZeroU16::MIN)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::StaleAttempt)
        );
        assert_eq!(
            c.reconcile_recurring_opds12_run(
                principal,
                library,
                true,
                lease,
                Opds12RunFailureDisposition::Fail
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::StaleAttempt)
        );
        assert!(matches!(
            c.claim_recurring_opds12_run(principal, library, true, id, limits())
                .await
                .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::AlreadyHeld)
        ));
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
        assert_eq!(recovered[0].attempts, 1);
        let retired = c
            .reconcile_recurring_opds12_run(
                principal,
                library,
                true,
                lease,
                Opds12RunFailureDisposition::Fail,
            )
            .await
            .unwrap();
        assert_eq!(retired.state, JobState::Failed);
        assert_eq!(retired.attempts, 1);
        assert_eq!(
            c.reconcile_recurring_opds12_run(
                principal,
                library,
                true,
                lease,
                Opds12RunFailureDisposition::Fail
            )
            .await
            .unwrap(),
            retired
        );
        let input = RecurringOpds12RunInput {
            schedule: original.trigger.occurrence.reference,
            previous: original.trigger.previous,
            observed_at: original.trigger.observed_at,
            interest_revision: original.policy.interest.revision,
            configuration: original.configuration.reference,
            alias: original.policy.binding.alias,
            context: original.policy.context,
            adapter: original.adapter,
            max_attempts: original.max_attempts,
        };
        let replay = c
            .plan_next_recurring_opds12_run(principal, library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, id);
        assert_eq!(replay.record.attempts, 1);
        assert_eq!(replay.record.trigger.cycle, original.trigger.cycle);
        assert!(
            c.list_http_acquisitions(principal, library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                principal,
                library,
                true,
                original.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(!root.join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}
