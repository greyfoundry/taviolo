use super::*;
use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
#[test]
fn opds12_key_loss_does_not_create_a_key_or_block_due_metadata_planning_and_original_recovery() {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("saved-owned.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert!(
            c.plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    observed_at: 99,
                    ..input
                }
            )
            .await
            .unwrap()
            .is_none()
        );
        let run = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(run.record.configuration.reference, input.configuration);
        assert!(
            c.plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
                .await
                .unwrap()
                .unwrap()
                .replayed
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
        owner.shutdown().await.unwrap();
    });
    assert!(!f.root.path().join("acquisition.key").exists());
}

#[test]
fn opds12_disabled_or_revoked_intent_blocks_new_runs_while_original_complete_receipts_keep_their_identity()
 {
    use taviolo_runtime::persistence::{
        acquisitions::{AcquisitionError, IntervalSchedulePosition},
        recurring_interests::RecurringInterestInput,
        store::RequestError,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let input = f.input(100);
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        c.revise_recurring_interest(
            f.scope.principal,
            f.scope.library,
            true,
            &RecurringInterestKey::parse("interest").unwrap(),
            1,
            &RecurringInterestInput {
                source: f.config.source,
                profile: f.interest.profile.clone(),
                enabled: false,
                discovery: DiscoveryPatch::default(),
            },
        )
        .await
        .unwrap();
        let next = RecurringOpds12RunInput {
            previous: Some(IntervalSchedulePosition {
                reference: f.schedule.reference,
                tick: 0,
            }),
            interest_revision: 2,
            ..f.input(160)
        };
        assert_eq!(
            c.plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, next)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        let old = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(old.replayed);
        assert_eq!(old.record.id, first.record.id);
        assert_eq!(old.record.policy.interest.revision, 1);
        c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds12_run_metadata_and_attempts_stay_scoped_when_another_local_library_has_its_own_create_grant()
 {
    use taviolo_runtime::persistence::acquisitions::{
        Opds12RunClaimDecision, Opds12RunClaimLimits, Opds12RunFailureDisposition,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    let scope = f.scope;
    let input = f.input(100);
    let (original, lease) = block_on(async {
        let c = f.owner.client();
        let record = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                record.id,
                Opds12RunClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                    opds: super::configuration("bounds").limits,
                },
            )
            .await
            .unwrap()
        else {
            panic!("missing scoped original claim")
        };
        f.owner.shutdown().await.unwrap();
        (claim.record, claim.lease)
    });
    let other = provision_local_scope(
        f.root.path(),
        &ProvisioningKey::parse("owned-other-opds-library").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(other.principal, other.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(
            c.inspect_recurring_opds12_run(other.principal, other.library, true, original.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_opds12_schedule(
                other.principal,
                other.library,
                true,
                original.policy.interest.interest.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.cancel_recurring_opds12_run(other.principal, other.library, true, original.id)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12RunNotFound)
        );
        assert!(
            c.recover_recurring_opds12_runs(other.principal, other.library, true, NonZeroU8::MIN)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            c.reconcile_recurring_opds12_run(
                other.principal,
                other.library,
                true,
                lease,
                Opds12RunFailureDisposition::Fail
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::StaleAttempt)
        );
        assert_eq!(
            c.inspect_recurring_opds12_run(scope.principal, scope.library, true, original.id)
                .await
                .unwrap()
                .unwrap(),
            original
        );
        owner.shutdown().await.unwrap();
    });
}
