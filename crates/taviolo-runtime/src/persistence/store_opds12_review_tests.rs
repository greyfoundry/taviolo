//! Accepted explicit XML review survives a discarded reply and a cold owner reopen.
use super::*;
use crate::persistence::acquisitions::{self, Opds12OriginalIdentityKind};
use std::num::NonZeroU8;

#[test]
fn accepted_xml_identity_review_survives_abandoned_reply_and_cold_reopen_without_a_page_or_job() {
    let (root, scope, input) = acquisitions::opds12_review_fixture();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let original = runtime.block_on(async {
        let c = owner.client();
        let observed = c
            .inspect_recurring_opds12_run_observation(
                scope.principal,
                scope.library,
                true,
                input.run,
            )
            .await
            .unwrap()
            .unwrap();
        let before = c
            .list_http_acquisitions(scope.principal, scope.library, true, None, NonZeroU8::MAX)
            .await
            .unwrap()
            .entries
            .len();
        assert!(before < 255);
        super::opds2_admission_queue_tests::abandon(
            &c,
            c.review_recurring_opds12_identity(scope.principal, scope.library, true, input),
        )
        .await;
        let saved = c
            .review_recurring_opds12_identity(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(saved.replayed);
        assert_eq!(saved.record.run, input.run);
        assert_eq!(saved.record.entry, input.entry);
        assert_eq!(
            saved.record.original_kind,
            Opds12OriginalIdentityKind::Missing
        );
        assert_eq!(
            c.inspect_recurring_opds12_run_observation(
                scope.principal,
                scope.library,
                true,
                input.run
            )
            .await
            .unwrap()
            .unwrap(),
            observed
        );
        assert!(
            c.inspect_opds12_projection(
                scope.principal,
                scope.library,
                true,
                observed.run.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.list_http_acquisitions(scope.principal, scope.library, true, None, NonZeroU8::MAX)
                .await
                .unwrap()
                .entries
                .len(),
            before
        );
        owner.shutdown().await.unwrap();
        saved.record
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    runtime.block_on(async {
        let saved = owner
            .client()
            .review_recurring_opds12_identity(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(saved.replayed);
        assert_eq!(saved.record, original);
        owner.shutdown().await.unwrap();
    });
}
