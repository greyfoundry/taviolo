use super::*;
use crate::persistence::acquisitions::{
    self, AcquisitionError, AcquisitionKey, RecurringAdmissionLimits, RecurringPageInput,
    RecurringPendingFixture, RecurringSourceHttpItem, RecurringSourcePageInput, SourceAdapterTag,
    SourceItemMaterialInput, SourcePublicationInput, SourceRepresentationInput, SourceUri,
};
use std::{
    future::{Future, poll_fn},
    task::Poll,
    time::Duration,
};
fn input(page: RecurringPageInput) -> RecurringSourcePageInput {
    RecurringSourcePageInput {
        items: page
            .items
            .iter()
            .map(|_| SourceItemMaterialInput {
                publication: SourcePublicationInput {
                    raw: None,
                    unix_seconds: None,
                },
                representations: vec![SourceRepresentationInput {
                    source: SourceUri::from_owned("https://owned.example.test/original".into())
                        .unwrap(),
                    media_type: None,
                    declared_length: None,
                }],
            })
            .collect(),
        page,
        adapter: SourceAdapterTag::parse("owned-fixture/v1").unwrap(),
        document: SourceUri::from_owned("https://owned.example.test/feed".into()).unwrap(),
        continuation: None,
    }
}
#[test]
fn accepted_source_page_and_resolved_charge_survive_abandoned_replies_with_complete_original_receipts()
 {
    for admit in [false, true] {
        let RecurringPendingFixture {
            root,
            scope,
            policy,
            page,
        } = acquisitions::recurring_pending_fixture();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let c = owner.client();
                let saved = if admit {
                    Some(
                        c.record_recurring_source_page(
                            scope.principal,
                            scope.library,
                            true,
                            input(page.clone()),
                        )
                        .await
                        .unwrap(),
                    )
                } else {
                    None
                };
                let limits = RecurringAdmissionLimits {
                    max_pending: NonZeroU32::new(16).unwrap(),
                    discovery_bounds: policy.context.discovery_bounds,
                    parallelism_ceiling: NonZeroU16::new(8).unwrap(),
                };
                let request = || RecurringSourceHttpItem {
                    cycle: policy.cycle,
                    representation: saved.as_ref().unwrap().record.items[0].representations[0],
                    request_key: AcquisitionKey::parse("dropped-source-job").unwrap(),
                    max_bytes: 1024,
                    max_attempts: 2,
                };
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
                    panic!("owned source queue gate deadline");
                }
                let readiness = if admit {
                    let mut pending = Box::pin(c.admit_recurring_source_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        request(),
                        limits,
                    ));
                    let result = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
                    drop(pending);
                    matches!(result, Poll::Pending)
                } else {
                    let mut pending = Box::pin(c.record_recurring_source_page(
                        scope.principal,
                        scope.library,
                        true,
                        input(page.clone()),
                    ));
                    let result = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
                    drop(pending);
                    matches!(result, Poll::Pending)
                };
                release.send(()).unwrap();
                assert!(readiness);
                let replay = c
                    .record_recurring_source_page(scope.principal, scope.library, true, input(page))
                    .await
                    .unwrap();
                assert!(replay.replayed);
                assert_eq!(replay.record.items.len(), 2);
                if admit {
                    let accepted = c
                        .admit_recurring_source_http_item(
                            scope.principal,
                            scope.library,
                            true,
                            request(),
                            limits,
                        )
                        .await
                        .unwrap();
                    assert!(accepted.admission.replayed);
                    assert_eq!(accepted.admission.charge.ordinal.get(), 1);
                    assert_eq!(
                        replay.record.page.candidates[0].cycle_admission,
                        Some(accepted.admission.charge)
                    );
                }
                owner.shutdown().await.unwrap();
            });
    }
}
