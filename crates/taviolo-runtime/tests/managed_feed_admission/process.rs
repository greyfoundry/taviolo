//! Bounded owned child termination with one committed pending admission and no feed request.
use super::*;
use std::{
    io::Read,
    process::{Child, Command, Stdio},
};
use taviolo_core::security::{LibraryId, PrincipalId};
use taviolo_runtime::{
    execution::recurring::{PendingFeedExecutionInput, PendingFeedRun, reconcile_pending_feed_run},
    persistence::{
        StateAuthority,
        acquisitions::{
            DiscoveryCycleId, DiscoveryPageRef, PendingFeedClaimDecision, PendingFeedClaimLimits,
            RecurringFeedRunId,
        },
    },
};
use wait_timeout::ChildExt;
fn number(name: &str) -> u64 {
    std::env::var(name).unwrap().parse().unwrap()
}
fn claim_limits() -> PendingFeedClaimLimits {
    PendingFeedClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
    }
}
#[test]
#[ignore = "owned native pending child, invoked and killed by bounded normal parent"]
fn pending_admission_child() {
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_PENDING_TEST_ROOT").unwrap());
    let principal = PrincipalId(u128::from(number("TAVIOLO_PENDING_TEST_PRINCIPAL")));
    let library = LibraryId(u128::from(number("TAVIOLO_PENDING_TEST_LIBRARY")));
    let id = RecurringFeedRunId::from_u64(number("TAVIOLO_PENDING_TEST_RUN")).unwrap();
    let page = DiscoveryPageRef {
        cycle: DiscoveryCycleId::from_u64(number("TAVIOLO_PENDING_TEST_PAGE_CYCLE")).unwrap(),
        sequence: std::num::NonZeroU64::MIN,
    };
    let owner = StoreOwner::open(&root, NonZeroU16::new(16).unwrap()).unwrap();
    let (claim, representation) = block_on(async {
        let c = owner.client();
        let PendingFeedClaimDecision::Claimed(claim) = c
            .claim_recurring_feed_pending_drain(principal, library, true, id, claim_limits())
            .await
            .unwrap()
        else {
            panic!("owned pending child lease")
        };
        let page = c
            .inspect_recurring_source_page(principal, library, true, page)
            .await
            .unwrap()
            .unwrap();
        (claim, page.items[0].representations[0])
    });
    let mut work = PendingFeedRun::begin(
        &owner,
        PendingFeedExecutionInput {
            principal,
            library,
            lease: claim.lease,
            on_failure: FeedRunFailureDisposition::Fail,
        },
    )
    .unwrap();
    let admitted = work
        .admit(
            RecurringSourceHttpItem {
                cycle: claim.record.trigger.cycle.id,
                representation,
                request_key: AcquisitionKey::parse("pending-process-original-0").unwrap(),
                max_bytes: 1024,
                max_attempts: 2,
            },
            admission_limits(),
        )
        .unwrap();
    assert_eq!(admitted.admission.charge.ordinal.get(), 1);
    std::fs::write(
        root.join("native-pending-child.ready"),
        b"one acknowledged native admission",
    )
    .unwrap();
    let mut byte = [0];
    let _ = std::io::stdin().read(&mut byte);
    panic!("owned pending child returned before parent termination");
}
struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn killed_pending_owner_preserves_original_admission_until_recovery_and_second_generation() {
    let (f, observed) = super::drain::observe_six();
    let plan = super::drain::next_plan(&f, &observed);
    let run = block_on(f.owner.client().plan_next_recurring_feed_pending_drain(
        f.scope.principal,
        f.scope.library,
        true,
        plan,
    ))
    .unwrap()
    .unwrap()
    .record;
    block_on(f.owner.shutdown()).unwrap();
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "process::pending_admission_child",
                "--nocapture",
            ])
            .env("TAVIOLO_PENDING_TEST_ROOT", f._root.path())
            .env(
                "TAVIOLO_PENDING_TEST_PRINCIPAL",
                f.scope.principal.0.to_string(),
            )
            .env(
                "TAVIOLO_PENDING_TEST_LIBRARY",
                f.scope.library.0.to_string(),
            )
            .env("TAVIOLO_PENDING_TEST_RUN", run.id.get().to_string())
            .env(
                "TAVIOLO_PENDING_TEST_PAGE_CYCLE",
                observed.page.page.reference.cycle.get().to_string(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !f._root.path().join("native-pending-child.ready").exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned pending child exited before acknowledged admission"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "owned pending child readiness deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(StateAuthority::try_acquire(f._root.path()).is_err());
    child.0.kill().unwrap();
    assert!(
        !child
            .0
            .wait_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap()
            .success()
    );
    let owner = StoreOwner::open(f._root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let prior = block_on(owner.client().inspect_recurring_feed_pending_lease(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(prior.record.attempts, 1);
    assert_eq!(prior.record.state, JobState::Running);
    assert_eq!(prior.record.trigger.cycle.admitted, 1);
    assert!(
        reconcile_pending_feed_run(
            &owner,
            f.scope.principal,
            f.scope.library,
            prior.lease,
            FeedRunFailureDisposition::RetryAt { not_before: 0 }
        )
        .is_err()
    );
    let recovered = block_on(owner.client().recover_recurring_feed_runs(
        f.scope.principal,
        f.scope.library,
        true,
        NonZeroU8::MIN,
    ))
    .unwrap();
    assert_eq!(recovered.len(), 1);
    let stopped = reconcile_pending_feed_run(
        &owner,
        f.scope.principal,
        f.scope.library,
        prior.lease,
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    )
    .unwrap();
    assert_eq!(stopped.state, JobState::Ready { not_before: 0 });
    let claim = block_on(async {
        let PendingFeedClaimDecision::Claimed(claim) = owner
            .client()
            .claim_recurring_feed_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                claim_limits(),
            )
            .await
            .unwrap()
        else {
            panic!("reconciled native pending retry")
        };
        claim
    });
    assert_eq!(claim.lease.attempt().generation.get(), 2);
    assert_eq!(
        reconcile_pending_feed_run(
            &owner,
            f.scope.principal,
            f.scope.library,
            prior.lease,
            FeedRunFailureDisposition::RetryAt { not_before: 0 }
        )
        .unwrap(),
        stopped
    );
    let mut work = PendingFeedRun::begin(
        &owner,
        PendingFeedExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: claim.lease,
            on_failure: FeedRunFailureDisposition::Fail,
        },
    )
    .unwrap();
    for index in 0..4 {
        let mut input = item(&observed, index);
        input.cycle = run.trigger.cycle.id;
        input.request_key =
            AcquisitionKey::parse(&format!("pending-process-original-{index}")).unwrap();
        let saved = work.admit(input, admission_limits()).unwrap();
        assert_eq!(saved.admission.replayed, index == 0);
        assert_eq!(saved.admission.charge.ordinal.get(), (index + 1) as u32);
    }
    assert_eq!(
        work.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(work);
    block_on(async {
        let c = owner.client();
        let receipt = c
            .inspect_recurring_feed_pending_result(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(receipt.generation.get(), 2);
        assert_eq!(receipt.run.trigger.cycle.admitted, 4);
        assert!(
            c.inspect_recurring_feed_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                run.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            4
        );
        owner.shutdown().await.unwrap();
    });
    assert!(StateAuthority::try_acquire(f._root.path()).is_ok());
}
