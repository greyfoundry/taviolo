use super::*;
use taviolo_runtime::{
    execution::opds_pending::{PendingOpds2ExecutionInput, PendingOpds2Run},
    persistence::acquisitions::{
        IntervalSchedulePosition, Opds2RunMode, PendingOpds2ClaimDecision, PendingOpds2ClaimLimits,
    },
};

#[test]
fn native_opds2_pending_mode_finishes_its_fixed_empty_window_without_a_document_request_or_fabricated_observation()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let claim = block_on(async {
        let c = f.owner.client();
        let planned = c
            .plan_next_recurring_opds2_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                input,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(planned.record.mode, Opds2RunMode::PendingDrain);
        assert!(
            c.plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
                .await
                .is_err()
        );
        assert!(
            c.claim_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                planned.record.id,
                limits()
            )
            .await
            .is_err()
        );
        let PendingOpds2ClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                planned.record.id,
                PendingOpds2ClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(60).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("native pending claim missing")
        };
        claim
    });
    let mut run = PendingOpds2Run::begin(
        &f.owner,
        PendingOpds2ExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: claim.lease,
            on_failure: Opds2RunFailureDisposition::Fail,
        },
    )
    .unwrap();
    assert_eq!(
        run.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    assert!(run.try_finish().is_err());
    drop(run);
    block_on(async {
        let c = f.owner.client();
        let result = c
            .inspect_recurring_opds2_pending_result(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.run.state, JobState::Completed);
        assert_eq!(result.generation.get(), 1);
        assert!(
            c.inspect_recurring_opds2_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_opds2_catalog_head(f.scope.principal, f.scope.library, true, f.config.source)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::MIN
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        let next = c
            .plan_next_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds2RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: input.schedule,
                        tick: 0,
                    }),
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next.record.mode, Opds2RunMode::Observe);
    });
    block_on(f.owner.shutdown()).unwrap();
}
