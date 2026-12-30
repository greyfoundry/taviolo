use super::*;
use crate::persistence::acquisitions::{
    AcquisitionError, AcquisitionKey, DiscoveryEligibility, Opds2ProjectionInput,
    RecurringOpds2HttpItem, opds_admission_fixture,
};
use std::{
    future::{Future, poll_fn},
    task::Poll,
    time::Duration,
};

pub(super) async fn abandon<F: Future>(c: &StoreClient, future: F) {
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
        panic!("owned OPDS acceptance queue gate deadline");
    }
    let mut pending = Box::pin(future);
    let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
    drop(pending);
    release.send(()).unwrap();
    assert!(matches!(readiness, Poll::Pending));
}

#[test]
fn accepted_opds_projection_and_selected_original_charge_survive_both_abandoned_replies_and_cold_reopen()
 {
    let fixture = opds_admission_fixture();
    let owner = StoreOwner::open(fixture.root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let input = || Opds2ProjectionInput {
        cycle: fixture.cycle,
        catalog: fixture.catalog,
        eligibility: vec![DiscoveryEligibility::Eligible; 2],
    };
    let original = rt.block_on(async {
        let c = owner.client();
        abandon(
            &c,
            c.project_supplied_opds2_catalog(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                input(),
            ),
        )
        .await;
        let projected = c
            .inspect_opds2_projection(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                fixture.cycle,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(projected.items.len(), 2);
        let reference = projected.items[0].representations[0];
        abandon(
            &c,
            c.admit_recurring_opds2_http_item(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                RecurringOpds2HttpItem {
                    cycle: fixture.cycle,
                    representation: reference,
                    request_key: AcquisitionKey::parse("accepted-owned-opds-original").unwrap(),
                    max_bytes: 128,
                    max_attempts: 2,
                },
                fixture.limits,
            ),
        )
        .await;
        let candidate = c
            .inspect_recurring_candidate(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                fixture.interest,
                projected.page.observations[0].item,
            )
            .await
            .unwrap()
            .unwrap();
        let original = candidate.admission.unwrap();
        assert_eq!(original.ordinal.get(), 1);
        c.close_discovery_cycle(
            fixture.scope.principal,
            fixture.scope.library,
            true,
            fixture.cycle,
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        (reference, original)
    });
    let owner = StoreOwner::open(fixture.root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        assert!(
            c.project_supplied_opds2_catalog(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                input()
            )
            .await
            .unwrap()
            .replayed
        );
        let replay = c
            .admit_recurring_opds2_http_item(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                RecurringOpds2HttpItem {
                    cycle: fixture.cycle,
                    representation: original.0,
                    request_key: AcquisitionKey::parse("accepted-owned-opds-original").unwrap(),
                    max_bytes: 128,
                    max_attempts: 2,
                },
                fixture.limits,
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, original.1);
        assert_eq!(replay.admission.record.id, original.1.job);
        assert_eq!(
            c.list_http_acquisitions(
                fixture.scope.principal,
                fixture.scope.library,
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
