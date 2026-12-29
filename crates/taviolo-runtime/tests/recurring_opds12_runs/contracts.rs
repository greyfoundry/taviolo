use super::*;
use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
#[test]
fn opds12_generic_interval_planning_cannot_commit_partial_work_for_a_bound_opds12_schedule() {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.plan_next_interval_cycle(
                f.scope.principal,
                f.scope.library,
                true,
                f.schedule.reference,
                None,
                100
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12RunInterface)
        );
        assert!(
            c.inspect_interval_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                f.schedule.reference
            )
            .await
            .unwrap()
            .unwrap()
            .last
            .is_none()
        );
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.record.trigger.occurrence.tick, 0);
        assert_eq!(first.record.trigger.cycle.id.get(), 1);
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds12_generic_page_writes_and_manual_close_refuse_a_run_owned_cycle_before_private_key_access()
{
    use taviolo_runtime::persistence::{
        acquisitions::{
            AcquisitionError, DiscoveryEligibility, DiscoveryPageEnd, DiscoveryPageKey,
            RecurringPageInput, RecurringPageItemInput, RecurringSourcePageInput, SourceAdapterTag,
            SourceItemMaterialInput, SourcePublicationInput,
        },
        catalogue::SourceItemIdentifier,
        store::RequestError,
    };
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
        let run = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let page = RecurringPageInput {
            cycle: run.trigger.cycle.id,
            key: DiscoveryPageKey::parse("owned-page").unwrap(),
            expected_previous: 0,
            observed_at: 100,
            end: DiscoveryPageEnd::Exhausted,
            items: vec![RecurringPageItemInput {
                identifier: SourceItemIdentifier::parse("owned-item").unwrap(),
                eligibility: DiscoveryEligibility::Eligible,
                published_at: None,
            }],
        };
        assert!(matches!(
            c.record_recurring_discovery_page(
                f.scope.principal,
                f.scope.library,
                true,
                page.clone()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::Opds12RunInterface
            ))
        ));
        let source = RecurringSourcePageInput {
            page,
            adapter: SourceAdapterTag::parse("rss-atom-v1").unwrap(),
            document: SourceUri::from_owned("https://owned.example.test/owned-opds12".into())
                .unwrap(),
            continuation: None,
            items: vec![SourceItemMaterialInput {
                publication: SourcePublicationInput {
                    raw: None,
                    unix_seconds: None,
                },
                representations: vec![],
            }],
        };
        assert!(matches!(
            c.record_recurring_source_page(f.scope.principal, f.scope.library, true, source)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::Opds12RunInterface
            ))
        ));
        assert_eq!(
            c.close_discovery_cycle(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12RunInterface)
        );
        let retained = c
            .inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.attempts, 0);
        assert!(!retained.trigger.cycle.closed);
        assert_eq!(retained.trigger.cycle.admitted, 0);
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds12_invalid_native_planning_and_retirement_domains_are_refused_before_a_closed_owner_queue() {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::acquisitions::{
        DiscoverySourceAliasId, DiscoverySourceAliasRef, IntervalSchedulePosition,
        Opds12RunClaimDecision, Opds12RunClaimLimits, Opds12RunFailureDisposition,
        RecurringOpds12RunId,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    let scope = f.scope;
    let c = f.owner.client();
    let lease = block_on(async {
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
            panic!("missing original bounded claim")
        };
        f.owner.shutdown().await.unwrap();
        claim.lease
    });
    assert_eq!(
        RecurringOpds12RunId::from_u64(0).unwrap_err(),
        AcquisitionError::InvalidOpds12Run
    );
    assert_eq!(
        RecurringOpds12RunId::from_u64(u64::MAX).unwrap_err(),
        AcquisitionError::InvalidOpds12Run
    );
    block_on(async {
        let mut bad = input;
        bad.observed_at = -1;
        assert_eq!(
            c.plan_next_recurring_opds12_run(scope.principal, scope.library, true, bad)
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
                c.plan_next_recurring_opds12_run(scope.principal, scope.library, true, bad)
                    .await
                    .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidOpds12Run)
            );
        }
        assert_eq!(
            c.reconcile_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                lease,
                Opds12RunFailureDisposition::RetryAt { not_before: -1 }
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds12Run)
        );
    });
}
