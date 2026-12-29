//! Normal accepted native collection requests survive abandoned output and cold reopen.
use super::*;
use crate::persistence::acquisitions::{
    AcquisitionError, AcquisitionKey, DiscoveryEligibility, Opds2Collection,
    RecurringAdmissionLimits, RecurringOpds2HttpItem, opds_collection_fixture,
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
        panic!("owned collection queue gate deadline");
    }
    let mut pending = Box::pin(future);
    let ready = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
    drop(pending);
    release.send(()).unwrap();
    assert!(matches!(ready, Poll::Pending));
}
#[test]
fn accepted_explicit_collection_selection_and_original_charge_survive_abandoned_replies_without_reprojection_or_duplicate_budget()
 {
    let (root, principal, library, run) = opds_collection_fixture();
    let collection = Opds2Collection::Group(NonZeroU16::MIN);
    let limits = RecurringAdmissionLimits {
        max_pending: std::num::NonZeroU32::new(16).unwrap(),
        discovery_bounds: run.policy.context.discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    };
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (record, charge) = rt.block_on(async {
        let c = owner.client();
        abandon(
            &c,
            c.project_recurring_opds2_collection(
                principal,
                library,
                true,
                run.id,
                collection,
                vec![DiscoveryEligibility::Eligible; 2],
            ),
        )
        .await;
        let record = c
            .inspect_opds2_projection(principal, library, true, run.trigger.cycle.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.collection, collection);
        assert_eq!(record.items.len(), 2);
        abandon(
            &c,
            c.admit_recurring_opds2_http_item(
                principal,
                library,
                true,
                RecurringOpds2HttpItem {
                    cycle: run.trigger.cycle.id,
                    representation: record.items[0].representations[0],
                    request_key: AcquisitionKey::parse("accepted-owned-group-original").unwrap(),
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
                run.policy.interest.interest.id,
                record.page.observations[0].item,
            )
            .await
            .unwrap()
            .unwrap();
        let charge = candidate.admission.unwrap();
        assert_eq!(charge.ordinal.get(), 1);
        let current = c
            .inspect_opds2_projection(principal, library, true, run.trigger.cycle.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.collection, record.collection);
        assert_eq!(current.catalog, record.catalog);
        assert_eq!(current.items, record.items);
        assert_eq!(current.page.observations, record.page.observations);
        assert_eq!(current.page.cycle.admitted, 1);
        owner.shutdown().await.unwrap();
        (current, charge)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        let replay = c
            .project_recurring_opds2_collection(
                principal,
                library,
                true,
                run.id,
                collection,
                vec![DiscoveryEligibility::Eligible; 2],
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, record);
        assert!(
            c.project_recurring_opds2_collection(
                principal,
                library,
                true,
                run.id,
                Opds2Collection::Root,
                vec![]
            )
            .await
            .is_err()
        );
        let original = c
            .admit_recurring_opds2_http_item(
                principal,
                library,
                true,
                RecurringOpds2HttpItem {
                    cycle: run.trigger.cycle.id,
                    representation: record.items[0].representations[0],
                    request_key: AcquisitionKey::parse("accepted-owned-group-original").unwrap(),
                    max_bytes: 128,
                    max_attempts: 2,
                },
                limits,
            )
            .await
            .unwrap();
        assert!(original.admission.replayed);
        assert_eq!(original.admission.charge, charge);
        assert_eq!(
            c.inspect_discovery_cycle(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            1
        );
        assert_eq!(
            c.list_http_acquisitions(
                principal,
                library,
                true,
                None,
                std::num::NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            7
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn accepted_identity_review_survives_abandoned_reply_and_cold_exact_replay_without_an_implicit_projection()
 {
    use crate::persistence::{
        acquisitions::{Opds2IdentityReviewInput, opds_review_fixture},
        catalogue::SourceItemIdentifier,
    };
    let (root, principal, library, run) = opds_review_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (input, record) = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let c = owner.client();
            let known = c
                .register_source_item(
                    principal,
                    library,
                    true,
                    run.configuration.reference.source,
                    &SourceItemIdentifier::parse("urn:owned:accepted-reviewed-identity").unwrap(),
                )
                .await
                .unwrap();
            let input = Opds2IdentityReviewInput {
                run: run.id,
                collection: Opds2Collection::Group(NonZeroU16::MIN),
                publication: NonZeroU16::MIN,
                identity: known.identity.id,
            };
            abandon(
                &c,
                c.review_recurring_opds2_identity(principal, library, true, input),
            )
            .await;
            let recovered = c
                .review_recurring_opds2_identity(principal, library, true, input)
                .await
                .unwrap();
            assert!(recovered.replayed);
            assert!(
                c.inspect_opds2_projection(principal, library, true, run.trigger.cycle.id)
                    .await
                    .unwrap()
                    .is_none()
            );
            owner.shutdown().await.unwrap();
            (input, recovered.record)
        });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let c = owner.client();
            let recovered = c
                .review_recurring_opds2_identity(principal, library, true, input)
                .await
                .unwrap();
            assert!(recovered.replayed);
            assert_eq!(recovered.record, record);
            assert!(
                c.inspect_opds2_projection(principal, library, true, run.trigger.cycle.id)
                    .await
                    .unwrap()
                    .is_none()
            );
            owner.shutdown().await.unwrap();
        });
}
