//! The existing owner drains an accepted XML charge after its caller drops the reply.
use super::*;
use crate::persistence::{
    acquisitions::{
        AcquisitionKey, DiscoveryCycleId, RecurringAdmissionLimits, RecurringOpds12HttpItem,
    },
    native39_fixture, prepare_database,
};
use std::num::NonZeroU32;
use taviolo_core::{
    policy::discovery::DiscoveryBounds,
    security::{LibraryId, PrincipalId},
};

#[test]
fn accepted_original_xml_charge_survives_an_abandoned_reply_and_cold_reopen_without_another_job() {
    let root = tempfile::tempdir().unwrap();
    let fixture = native39_fixture::restore(root.path());
    prepare_database(root.path()).unwrap();
    let principal = PrincipalId(fixture["principal"].as_u64().unwrap() as u128);
    let library = LibraryId(fixture["library"].as_u64().unwrap() as u128);
    let cycle = DiscoveryCycleId::from_u64(fixture["projected_cycle"].as_u64().unwrap()).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let n = |v| NonZeroU32::new(v).unwrap();
    let limits = RecurringAdmissionLimits {
        max_pending: n(16),
        discovery_bounds: DiscoveryBounds {
            minimum_interval_seconds: n(30),
            max_recurring_items: 16,
            max_backfill_admissions: 4,
            max_recent_selection: 64,
        },
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    };
    let (reference, original) = runtime.block_on(async {
        let c = owner.client();
        let projection = c
            .inspect_opds12_projection(principal, library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        let reference = projection.items[0].representations[0];
        super::opds2_admission_queue_tests::abandon(
            &c,
            c.admit_recurring_opds12_http_item(
                principal,
                library,
                true,
                RecurringOpds12HttpItem {
                    cycle,
                    representation: reference,
                    request_key: AcquisitionKey::parse("accepted-owned-xml-charge").unwrap(),
                    max_bytes: 128,
                    max_attempts: 2,
                },
                limits,
            ),
        )
        .await;
        let candidate = c
            .inspect_recurring_candidate(
                principal,
                library,
                true,
                projection.page.policy.interest.interest.id,
                projection.page.observations[0].item,
            )
            .await
            .unwrap()
            .unwrap();
        let original = candidate.admission.unwrap();
        assert_eq!(original.ordinal.get(), 1);
        assert_eq!(original.observation, reference.observation);
        assert_eq!(
            c.inspect_opds12_projection(principal, library, true, cycle)
                .await
                .unwrap()
                .unwrap()
                .page
                .cycle
                .admitted,
            1
        );
        owner.shutdown().await.unwrap();
        (reference, original)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime.block_on(async {
        let c = owner.client();
        let replay = c
            .admit_recurring_opds12_http_item(
                principal,
                library,
                true,
                RecurringOpds12HttpItem {
                    cycle,
                    representation: reference,
                    request_key: AcquisitionKey::parse("accepted-owned-xml-charge").unwrap(),
                    max_bytes: 128,
                    max_attempts: 2,
                },
                limits,
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, original);
        assert_eq!(replay.admission.record.id, original.job);
        assert_eq!(
            c.list_http_acquisitions(
                principal,
                library,
                true,
                None,
                std::num::NonZeroU8::new(8).unwrap()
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
