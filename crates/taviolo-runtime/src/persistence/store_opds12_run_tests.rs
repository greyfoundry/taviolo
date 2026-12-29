use super::*;
use crate::persistence::acquisitions::{
    AcquisitionError, Opds12RunClaimDecision, Opds12RunClaimLimits, Opds12RunDeferReason,
    Opds12RunFailureDisposition, opds12_run_37_fixture,
};
use std::{
    future::{Future, poll_fn},
    task::Poll,
    time::Duration,
};
async fn abandon<F: Future>(c: &StoreClient, future: F) {
    let (entered, entry) = std::sync::mpsc::channel();
    let (release, resume) = std::sync::mpsc::channel();
    c.enqueue::<AcquisitionError>(Command::NativeProbe(NativeProbe {
        entered,
        release: resume,
        mode: ProbeMode::Close,
    }))
    .unwrap();
    if entry.recv_timeout(Duration::from_secs(20)).is_err() {
        let _ = release.send(());
        panic!("owned OPDS run queue gate deadline");
    }
    let mut pending = Box::pin(future);
    let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
    drop(pending);
    release.send(()).unwrap();
    assert!(matches!(readiness, Poll::Pending));
}
#[test]
fn opds12_accepted_plan_and_claim_survive_both_abandoned_replies_then_cold_recovery_retires_the_original_attempt_once()
 {
    let (root, scope, input) = opds12_run_37_fixture();
    let before_key = std::fs::read(root.path().join("acquisition.key")).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let limits = Opds12RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: crate::adapters::sources::opds::Opds12Limits::new(
            crate::adapters::sources::opds::Opds12Bounds {
                bytes: 65536,
                entries: 64,
                depth: 16,
                text: 4096,
                links: 4,
                events: 4096,
                attributes: 32,
                namespaces: 128,
            },
        )
        .unwrap(),
    };
    let original = rt.block_on(async {
        let c = owner.client();
        abandon(
            &c,
            c.plan_next_recurring_opds12_run(scope.principal, scope.library, true, input),
        )
        .await;
        let planned = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(planned.replayed);
        assert_eq!(planned.record.attempts, 0);
        abandon(
            &c,
            c.claim_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                planned.record.id,
                limits,
            ),
        )
        .await;
        let status = c
            .inspect_recurring_opds12_run_lease(
                scope.principal,
                scope.library,
                true,
                planned.record.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status.record.attempts, 1);
        assert_eq!(status.lease.attempt().generation.get(), 1);
        assert!(matches!(
            c.claim_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                planned.record.id,
                limits
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::AlreadyHeld)
        ));
        owner.shutdown().await.unwrap();
        status
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_opds12_run_lease(
                scope.principal,
                scope.library,
                true,
                original.record.id
            )
            .await
            .unwrap()
            .unwrap(),
            original
        );
        assert_eq!(
            c.renew_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                original.lease,
                NonZeroU16::MIN
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::StaleAttempt)
        );
        let recovered = c
            .recover_recurring_opds12_runs(
                scope.principal,
                scope.library,
                true,
                std::num::NonZeroU8::MIN,
            )
            .await
            .unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].attempts, 1);
        let retired = c
            .reconcile_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                original.lease,
                Opds12RunFailureDisposition::Fail,
            )
            .await
            .unwrap();
        assert_eq!(retired.attempts, 1);
        assert_eq!(retired.state, taviolo_core::jobs::JobState::Failed);
        assert_eq!(
            c.reconcile_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                original.lease,
                Opds12RunFailureDisposition::Fail
            )
            .await
            .unwrap(),
            retired
        );
        let replay = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, original.record.id);
        assert_eq!(replay.record.attempts, 1);
        assert!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                std::num::NonZeroU8::MIN
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                scope.principal,
                scope.library,
                true,
                original.record.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(
        std::fs::read(root.path().join("acquisition.key")).unwrap(),
        before_key
    );
}
