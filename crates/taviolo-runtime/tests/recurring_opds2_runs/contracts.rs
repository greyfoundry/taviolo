use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{AcquisitionError, Opds2CatalogInput, Opds2ProjectionInput},
    store::RequestError,
};
#[test]
fn opds2_run_owned_cycles_refuse_even_complete_supplied_catalog_projection_before_original_key_access()
 {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let catalog=block_on(f.owner.client().record_supplied_opds2_catalog(f.scope.principal,f.scope.library,true,0,Opds2CatalogInput::new(f.config,SourceUri::from_owned("https://owned.example.test/supplied-catalog.json".into()).unwrap(),br#"{"metadata":{"title":"Owned complete empty root"},"links":[{"rel":"self","href":"catalog.json"}],"publications":[]}"#.to_vec()).unwrap())).unwrap().catalog.reference;
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("retained-owned-config.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let planned = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        assert_eq!(
            c.project_supplied_opds2_catalog(
                f.scope.principal,
                f.scope.library,
                true,
                Opds2ProjectionInput {
                    cycle: planned.trigger.cycle.id,
                    catalog,
                    eligibility: vec![]
                }
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2RunInterface)
        );
        assert!(
            c.inspect_opds2_projection(
                f.scope.principal,
                f.scope.library,
                true,
                planned.trigger.cycle.id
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
                planned.trigger.cycle.id
            )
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
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds2_run_metadata_and_attempts_stay_scoped_when_another_local_library_has_its_own_create_grant()
{
    use taviolo_runtime::persistence::acquisitions::{
        Opds2RunClaimDecision, Opds2RunClaimLimits, Opds2RunFailureDisposition,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    let scope = f.scope;
    let input = f.input(100);
    let (original, lease) = block_on(async {
        let c = f.owner.client();
        let record = c
            .plan_next_recurring_opds2_run(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds2RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_run(
                scope.principal,
                scope.library,
                true,
                record.id,
                Opds2RunClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                    opds: OpdsLimits::new(65536, 64, 16, 4096, 4, 4096).unwrap(),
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
            c.inspect_recurring_opds2_run(other.principal, other.library, true, original.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_opds2_schedule(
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
            c.cancel_recurring_opds2_run(other.principal, other.library, true, original.id)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2RunNotFound)
        );
        assert!(
            c.recover_recurring_opds2_runs(other.principal, other.library, true, NonZeroU8::MIN)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            c.reconcile_recurring_opds2_run(
                other.principal,
                other.library,
                true,
                lease,
                Opds2RunFailureDisposition::Fail
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::StaleAttempt)
        );
        assert_eq!(
            c.inspect_recurring_opds2_run(scope.principal, scope.library, true, original.id)
                .await
                .unwrap()
                .unwrap(),
            original
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds2_invalid_native_planning_and_retirement_domains_are_refused_before_a_closed_owner_queue() {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::acquisitions::{
        DiscoverySourceAliasId, DiscoverySourceAliasRef, IntervalSchedulePosition,
        Opds2RunClaimDecision, Opds2RunClaimLimits, Opds2RunFailureDisposition,
        RecurringOpds2RunId,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let scope = f.scope;
    let c = f.owner.client();
    let lease = block_on(async {
        let record = c
            .plan_next_recurring_opds2_run(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds2RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_run(
                scope.principal,
                scope.library,
                true,
                record.id,
                Opds2RunClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                    opds: OpdsLimits::new(65536, 64, 16, 4096, 4, 4096).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("missing original bounded claim")
        };
        f.owner.shutdown().await.unwrap();
        claim.lease
    });
    assert_eq!(
        RecurringOpds2RunId::from_u64(0).unwrap_err(),
        AcquisitionError::InvalidOpds2Run
    );
    assert_eq!(
        RecurringOpds2RunId::from_u64(u64::MAX).unwrap_err(),
        AcquisitionError::InvalidOpds2Run
    );
    block_on(async {
        let mut bad = input;
        bad.observed_at = -1;
        assert_eq!(
            c.plan_next_recurring_opds2_run(scope.principal, scope.library, true, bad)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Clock)
        );
        let mut cases = Vec::new();
        let mut bad = input;
        bad.interest_revision = 0;
        cases.push(bad);
        let mut bad = input;
        bad.configuration.revision = NonZeroU64::new(u64::MAX).unwrap();
        cases.push(bad);
        let mut bad = input;
        bad.schedule.revision = NonZeroU64::new(u64::MAX).unwrap();
        cases.push(bad);
        let mut bad = input;
        bad.previous = Some(IntervalSchedulePosition {
            reference: input.schedule,
            tick: u64::MAX,
        });
        cases.push(bad);
        let mut bad = input;
        bad.alias = Some(DiscoverySourceAliasRef {
            alias: DiscoverySourceAliasId::from_u64(1).unwrap(),
            revision: NonZeroU64::new(u64::MAX).unwrap(),
        });
        cases.push(bad);
        for bad in cases {
            assert_eq!(
                c.plan_next_recurring_opds2_run(scope.principal, scope.library, true, bad)
                    .await
                    .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidOpds2Run)
            );
        }
        assert_eq!(
            c.reconcile_recurring_opds2_run(
                scope.principal,
                scope.library,
                true,
                lease,
                Opds2RunFailureDisposition::RetryAt { not_before: -1 }
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds2Run)
        );
    });
}
