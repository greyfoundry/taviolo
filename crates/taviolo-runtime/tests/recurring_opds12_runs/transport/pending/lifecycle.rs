use super::*;
use taviolo_runtime::{
    execution::opds12_pending::reconcile_pending_opds12_run,
    persistence::{
        acquisitions::{AcquisitionError, Opds12RunDeferReason, PendingOpds12Claim},
        store::RequestError,
    },
};

fn claim(f: &Fixture) -> PendingOpds12Claim {
    block_on(async {
        let c = f.owner.client();
        let planned = c
            .plan_next_recurring_opds12_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                f.input(100),
            )
            .await
            .unwrap()
            .unwrap();
        let PendingOpds12ClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_pending_drain(
                f.scope.principal,
                f.scope.library,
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
            panic!("pending claim missing");
        };
        *claim
    })
}
fn input(
    f: &Fixture,
    claim: &PendingOpds12Claim,
    on_failure: Opds12RunFailureDisposition,
) -> PendingOpds12ExecutionInput {
    PendingOpds12ExecutionInput {
        principal: f.scope.principal,
        library: f.scope.library,
        lease: claim.lease,
        on_failure,
    }
}

#[test]
fn native_xml_pending_retry_retains_original_budget_and_rejects_stale_or_duplicate_dispatch_and_http_reconciliation()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let first = claim(&f);
    block_on(async {
        assert!(
            PendingOpds12Run::begin(
                &f.owner,
                input(&f, &first, Opds12RunFailureDisposition::Fail)
            )
            .is_err()
        );
        let lease = f
            .owner
            .client()
            .inspect_recurring_opds12_run_lease(
                f.scope.principal,
                f.scope.library,
                true,
                first.record.id,
            )
            .await
            .unwrap()
            .unwrap()
            .lease;
        assert!(
            f.owner
                .client()
                .reconcile_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    lease,
                    Opds12RunFailureDisposition::Fail
                )
                .await
                .is_err()
        );
    });
    let mut run = PendingOpds12Run::begin(
        &f.owner,
        input(
            &f,
            &first,
            Opds12RunFailureDisposition::RetryAt { not_before: 0 },
        ),
    )
    .unwrap();
    assert!(
        PendingOpds12Run::begin(
            &f.owner,
            input(&f, &first, Opds12RunFailureDisposition::Fail)
        )
        .is_err()
    );
    run.renew(NonZeroU16::new(700).unwrap()).unwrap();
    assert!(
        reconcile_pending_opds12_run(
            &f.owner,
            f.scope.principal,
            f.scope.library,
            first.lease,
            Opds12RunFailureDisposition::Fail
        )
        .is_err()
    );
    assert_eq!(run.stop().unwrap().state, JobState::Ready { not_before: 0 });
    drop(run);
    let second = block_on(async {
        let PendingOpds12ClaimDecision::Claimed(claim) = f
            .owner
            .client()
            .claim_recurring_opds12_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                first.record.id,
                PendingOpds12ClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("retry claim missing");
        };
        *claim
    });
    assert_eq!(second.record.id, first.record.id);
    assert_eq!(
        second.record.trigger.cycle.id,
        first.record.trigger.cycle.id
    );
    assert_eq!(second.record.max_attempts, first.record.max_attempts);
    assert_eq!(second.lease.attempt().generation.get(), 2);
    assert!(
        PendingOpds12Run::begin(
            &f.owner,
            input(&f, &first, Opds12RunFailureDisposition::Fail)
        )
        .is_err()
    );
    let mut run = PendingOpds12Run::begin(
        &f.owner,
        input(&f, &second, Opds12RunFailureDisposition::Fail),
    )
    .unwrap();
    assert_eq!(
        run.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(run);
    block_on(f.owner.shutdown()).unwrap();
}

#[test]
fn native_xml_pending_cancellation_holds_shared_capacity_until_its_positive_drop_stop() {
    let f = Fixture::new(IntervalCatchUp::All);
    let first = claim(&f);
    let mut run = PendingOpds12Run::begin(
        &f.owner,
        input(&f, &first, Opds12RunFailureDisposition::Fail),
    )
    .unwrap();
    let next = block_on(async {
        let c = f.owner.client();
        let next = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: 0,
                    }),
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let cancelled = c
            .cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, first.record.id)
            .await
            .unwrap();
        assert_eq!(cancelled.state, JobState::Cancelling);
        assert!(matches!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                next.id,
                limits()
            )
            .await
            .unwrap(),
            Opds12RunClaimDecision::Deferred(Opds12RunDeferReason::Capacity)
        ));
        next
    });
    assert!(run.try_finish().is_err());
    drop(run);
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.inspect_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                first.record.id
            )
            .await
            .unwrap()
            .unwrap()
            .state,
            JobState::Cancelled
        );
        assert!(
            c.inspect_recurring_opds12_pending_result(
                f.scope.principal,
                f.scope.library,
                true,
                first.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(f.scope.principal, f.scope.library, true, next.id, limits())
            .await
            .unwrap()
        else {
            panic!("positive pending stop must release shared capacity");
        };
        c.reconcile_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            claim.lease,
            Opds12RunFailureDisposition::Fail,
        )
        .await
        .unwrap();
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn native_xml_pending_grant_loss_blocks_fresh_completion_but_cannot_prevent_a_positive_negative_stop()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let claim = claim(&f);
    let mut run = PendingOpds12Run::begin(
        &f.owner,
        input(&f, &claim, Opds12RunFailureDisposition::Fail),
    )
    .unwrap();
    block_on(f.owner.client().revoke_local_grant(
        f.scope.principal,
        f.scope.library,
        Action::CreateJob,
    ))
    .unwrap();
    assert!(matches!(
        run.try_finish(),
        Err(RequestError::Operation(AcquisitionError::Denied))
    ));
    assert_eq!(run.stop().unwrap().state, JobState::Failed);
    drop(run);
    block_on(async {
        let c = f.owner.client();
        c.grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(
            c.inspect_recurring_opds12_pending_result(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.inspect_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .unwrap()
            .state,
            JobState::Failed
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn native_xml_pending_empty_window_claim_and_completion_do_not_resolve_or_recreate_a_missing_private_source_key()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let scope = f.scope;
    let planned = block_on(f.owner.client().plan_next_recurring_opds12_pending_drain(
        scope.principal,
        scope.library,
        true,
        f.input(100),
    ))
    .unwrap()
    .unwrap();
    block_on(f.owner.shutdown()).unwrap();
    let path = f.root.path().join("acquisition.key");
    let original_key = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let claim = block_on(async {
        let PendingOpds12ClaimDecision::Claimed(claim) = owner
            .client()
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
            panic!("keyless native pending claim missing");
        };
        *claim
    });
    let mut run = PendingOpds12Run::begin(
        &owner,
        PendingOpds12ExecutionInput {
            principal: scope.principal,
            library: scope.library,
            lease: claim.lease,
            on_failure: Opds12RunFailureDisposition::Fail,
        },
    )
    .unwrap();
    assert_eq!(
        run.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(run);
    block_on(async {
        let result = owner
            .client()
            .inspect_recurring_opds12_pending_result(
                scope.principal,
                scope.library,
                true,
                claim.record.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            result.run.configuration.reference,
            planned.record.configuration.reference
        );
        owner.shutdown().await.unwrap();
    });
    assert!(
        !path.exists(),
        "native metadata must not replace missing private custody"
    );
    std::fs::write(&path, original_key).unwrap();
}

#[test]
fn native_xml_pending_ended_owner_requires_explicit_recovery_before_reconciliation_and_reuses_its_original_window()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let first = claim(&f);
    let scope = f.scope;
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    assert!(
        reconcile_pending_opds12_run(
            &owner,
            scope.principal,
            scope.library,
            first.lease,
            Opds12RunFailureDisposition::RetryAt { not_before: 0 }
        )
        .is_err()
    );
    block_on(async {
        let recovered = owner
            .client()
            .recover_recurring_opds12_runs(
                scope.principal,
                scope.library,
                true,
                NonZeroU8::new(8).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].id, first.record.id);
        assert_eq!(
            recovered[0].state,
            JobState::Reconciling {
                cancel_requested: false
            }
        );
    });
    assert_eq!(
        reconcile_pending_opds12_run(
            &owner,
            scope.principal,
            scope.library,
            first.lease,
            Opds12RunFailureDisposition::RetryAt { not_before: 0 }
        )
        .unwrap()
        .state,
        JobState::Ready { not_before: 0 }
    );
    let second = block_on(async {
        let PendingOpds12ClaimDecision::Claimed(claim) = owner
            .client()
            .claim_recurring_opds12_pending_drain(
                scope.principal,
                scope.library,
                true,
                first.record.id,
                PendingOpds12ClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("recovered pending claim missing");
        };
        *claim
    });
    assert_eq!(
        second.record.trigger.cycle.id,
        first.record.trigger.cycle.id
    );
    assert_eq!(second.record.max_attempts, first.record.max_attempts);
    assert_eq!(second.lease.attempt().generation.get(), 2);
    assert!(
        PendingOpds12Run::begin(
            &owner,
            PendingOpds12ExecutionInput {
                principal: scope.principal,
                library: scope.library,
                lease: first.lease,
                on_failure: Opds12RunFailureDisposition::Fail
            }
        )
        .is_err()
    );
    let mut run = PendingOpds12Run::begin(
        &owner,
        PendingOpds12ExecutionInput {
            principal: scope.principal,
            library: scope.library,
            lease: second.lease,
            on_failure: Opds12RunFailureDisposition::Fail,
        },
    )
    .unwrap();
    assert_eq!(
        run.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(run);
    block_on(owner.shutdown()).unwrap();
}
