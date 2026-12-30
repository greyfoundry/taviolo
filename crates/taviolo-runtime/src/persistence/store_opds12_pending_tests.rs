//! Committed native pending completion is recoverable after output is abandoned.
use super::*;
use crate::persistence::acquisitions::{
    self, Opds12RunFailureDisposition, PendingOpds12ClaimDecision, PendingOpds12ClaimLimits,
    PendingOpds12Command, PendingOpds12Reply,
};

#[test]
fn accepted_xml_pending_completion_survives_abandoned_reply_and_cold_reopen_without_an_observation_or_job()
 {
    let (root, scope, input) = acquisitions::opds12_run_37_fixture();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let original = runtime.block_on(async {
        let c = owner.client();
        let planned = c
            .plan_next_recurring_opds12_pending_drain(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        let PendingOpds12ClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_pending_drain(
                scope.principal,
                scope.library,
                true,
                planned.record.id,
                PendingOpds12ClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("native pending claim missing");
        };
        assert!(matches!(
            c.pending_opds12_for_test(
                scope.principal,
                scope.library,
                PendingOpds12Command::Begin {
                    lease: claim.lease,
                    on_failure: Opds12RunFailureDisposition::Fail
                }
            )
            .await
            .unwrap(),
            PendingOpds12Reply::Begun
        ));
        super::opds2_admission_queue_tests::abandon(
            &c,
            c.pending_opds12_for_test(
                scope.principal,
                scope.library,
                PendingOpds12Command::Finish { lease: claim.lease },
            ),
        )
        .await;
        let result = c
            .inspect_recurring_opds12_pending_result(
                scope.principal,
                scope.library,
                true,
                claim.record.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.run.state, taviolo_core::jobs::JobState::Completed);
        assert_eq!(result.generation.get(), 1);
        assert!(
            c.inspect_recurring_opds12_run_observation(
                scope.principal,
                scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                std::num::NonZeroU8::MAX
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        owner.shutdown().await.unwrap();
        result
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime.block_on(async {
        assert_eq!(
            owner
                .client()
                .inspect_recurring_opds12_pending_result(
                    scope.principal,
                    scope.library,
                    true,
                    original.run.id
                )
                .await
                .unwrap()
                .unwrap(),
            original
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn accepted_xml_pending_admission_survives_abandoned_reply_once_and_recovers_its_exact_original_charge_after_completion()
 {
    let (root, scope, input, reference) = acquisitions::opds12_pending_item_fixture();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let (charge, cycle) = runtime.block_on(async {
        let c = owner.client();
        let planned = c.plan_next_recurring_opds12_pending_drain(scope.principal, scope.library, true, input).await.unwrap().unwrap();
        let PendingOpds12ClaimDecision::Claimed(claim) = c.claim_recurring_opds12_pending_drain(scope.principal,
            scope.library, true, planned.record.id, PendingOpds12ClaimLimits { max_active: NonZeroU16::MIN,
                lease_seconds: NonZeroU16::new(600).unwrap() }).await.unwrap() else { panic!("pending claim missing"); };
        let cycle = claim.record.trigger.cycle.id;
        let limits = acquisitions::RecurringAdmissionLimits { max_pending: std::num::NonZeroU32::new(16).unwrap(),
            discovery_bounds: input.context.discovery_bounds, parallelism_ceiling: NonZeroU16::new(8).unwrap() };
        let request = || acquisitions::RecurringOpds12HttpItem { cycle, representation: reference,
            request_key: acquisitions::AcquisitionKey::parse("abandoned-native-pending-xml").unwrap(), max_bytes: 4096, max_attempts: 2 };
        assert!(matches!(c.pending_opds12_for_test(scope.principal, scope.library,
            PendingOpds12Command::Begin { lease: claim.lease, on_failure: Opds12RunFailureDisposition::Fail }).await.unwrap(), PendingOpds12Reply::Begun));
        super::opds2_admission_queue_tests::abandon(&c, c.pending_opds12_for_test(scope.principal, scope.library,
            PendingOpds12Command::Admit { lease: claim.lease, input: Box::new(request()), limits })).await;
        let PendingOpds12Reply::Admitted(saved) = c.pending_opds12_for_test(scope.principal, scope.library,
            PendingOpds12Command::Admit { lease: claim.lease, input: Box::new(request()), limits }).await.unwrap()
            else { panic!("original native pending charge missing"); };
        assert!(saved.admission.replayed);
        assert_eq!(saved.admission.charge.observation, reference.observation);
        assert_eq!(saved.admission.charge.cycle, cycle);
        assert_ne!(cycle, reference.observation.page.cycle);
        assert_eq!(c.list_http_acquisitions(scope.principal, scope.library, true, None, std::num::NonZeroU8::MAX).await.unwrap().entries.len(), 1);
        assert!(matches!(c.pending_opds12_for_test(scope.principal, scope.library,
            PendingOpds12Command::Finish { lease: claim.lease }).await.unwrap(), PendingOpds12Reply::Finished(Some(v)) if v.state == taviolo_core::jobs::JobState::Completed));
        owner.shutdown().await.unwrap();
        (saved.admission.charge, cycle)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime.block_on(async {
        let c = owner.client();
        let saved = c
            .admit_recurring_opds12_http_item(
                scope.principal,
                scope.library,
                true,
                acquisitions::RecurringOpds12HttpItem {
                    cycle,
                    representation: reference,
                    request_key: acquisitions::AcquisitionKey::parse(
                        "abandoned-native-pending-xml",
                    )
                    .unwrap(),
                    max_bytes: 4096,
                    max_attempts: 2,
                },
                acquisitions::RecurringAdmissionLimits {
                    max_pending: std::num::NonZeroU32::new(16).unwrap(),
                    discovery_bounds: input.context.discovery_bounds,
                    parallelism_ceiling: NonZeroU16::new(8).unwrap(),
                },
            )
            .await
            .unwrap();
        assert!(saved.admission.replayed);
        assert_eq!(saved.admission.charge, charge);
        assert_eq!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                std::num::NonZeroU8::MAX
            )
            .await
            .unwrap()
            .entries
            .len(),
            1
        );
        owner.shutdown().await.unwrap();
    });
}
