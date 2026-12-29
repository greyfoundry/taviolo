use super::*;

#[test]
fn later_unresolved_catalog_custody_does_not_withdraw_retained_candidates_or_fabricate_a_drain_page()
 {
    let setup = Setup::new();
    block_on(async {
        let c = setup.owner.client();
        let first = c
            .project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                projection(&setup),
            )
            .await
            .unwrap()
            .record;
        let configuration = c
            .inspect_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                setup.catalog,
            )
            .await
            .unwrap()
            .unwrap()
            .configuration;
        let mut body: serde_json::Value = serde_json::from_slice(&catalog_bytes()).unwrap();
        body["groups"] = serde_json::json!([{"metadata":{"title":"unresolved next collection"},"publications":[]}]);
        let later = c
            .record_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                1,
                Opds2CatalogInput::new(
                    configuration,
                    document(),
                    serde_json::to_vec(&body).unwrap(),
                )
                .unwrap(),
            )
            .await
            .unwrap()
            .catalog
            .reference;
        let cycle = next_cycle(&c, setup.scope, setup.interest, "owned-opds-retained-only").await;
        let input = Opds2ProjectionInput {
            cycle,
            catalog: later,
            eligibility: vec![DiscoveryEligibility::Eligible; 6],
        };
        assert_eq!(
            c.project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                input
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2ResolutionRequired)
        );
        assert_eq!(
            c.inspect_recurring_pending(
                setup.scope.principal,
                setup.scope.library,
                true,
                setup.interest,
                None,
                NonZeroU16::new(8).unwrap()
            )
            .await
            .unwrap()
            .items
            .len(),
            6
        );
        let retained = c
            .admit_recurring_opds2_http_item(
                setup.scope.principal,
                setup.scope.library,
                true,
                capture(
                    cycle,
                    first.items[0].representations[63],
                    "owned-retained-first",
                ),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(
            retained.admission.charge.observation,
            first.items[0].observation
        );
        assert_eq!(retained.admission.charge.cycle, cycle);
        assert!(
            c.inspect_opds2_projection(setup.scope.principal, setup.scope.library, true, cycle)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                setup.scope.principal,
                setup.scope.library,
                true,
                cycle
            )
            .await
            .unwrap()
            .is_none()
        );
        let original = c
            .inspect_opds2_projection(
                setup.scope.principal,
                setup.scope.library,
                true,
                setup.cycle,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.catalog.reference, setup.catalog);
        assert!(!original.catalog.current);
        assert_eq!(
            c.inspect_recurring_pending(
                setup.scope.principal,
                setup.scope.library,
                true,
                setup.interest,
                None,
                NonZeroU16::new(8).unwrap()
            )
            .await
            .unwrap()
            .items
            .len(),
            5
        );
        setup.owner.shutdown().await.unwrap();
    });
}
#[test]
fn current_hard_bounds_refuse_fresh_effects_without_changing_original_budget_or_creating_a_charge()
{
    let setup = Setup::new();
    block_on(async {
        let c = setup.owner.client();
        let record = c
            .project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                projection(&setup),
            )
            .await
            .unwrap()
            .record;
        let representation = record.items[0].representations[63];
        let mut item_ceiling = limits();
        item_ceiling.discovery_bounds.max_recurring_items = 3;
        let mut parallelism_ceiling = limits();
        parallelism_ceiling.parallelism_ceiling = NonZeroU16::MIN;
        for current in [item_ceiling, parallelism_ceiling] {
            assert_eq!(
                c.admit_recurring_opds2_http_item(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    capture(setup.cycle, representation, "owned-current-bounds"),
                    current
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidRecurringPolicy)
            );
            assert_eq!(
                c.inspect_discovery_cycle(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    setup.cycle
                )
                .await
                .unwrap()
                .unwrap()
                .admitted,
                0
            );
            assert!(
                c.list_http_acquisitions(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    None,
                    NonZeroU8::new(8).unwrap()
                )
                .await
                .unwrap()
                .entries
                .is_empty()
            );
        }
        let accepted = c
            .admit_recurring_opds2_http_item(
                setup.scope.principal,
                setup.scope.library,
                true,
                capture(setup.cycle, representation, "owned-current-bounds"),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(accepted.admission.charge.ordinal.get(), 1);
        assert_eq!(accepted.admission.record.id.get(), 1);
        let replay = c
            .admit_recurring_opds2_http_item(
                setup.scope.principal,
                setup.scope.library,
                true,
                capture(setup.cycle, representation, "owned-current-bounds"),
                item_ceiling,
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, accepted.admission.charge);
        setup.owner.shutdown().await.unwrap();
    });
}
#[test]
fn invalid_native_reference_and_http_intent_domains_are_rejected_before_a_closed_owner_queue() {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::acquisitions::{
        DiscoveryPageRef, Opds2RepresentationRef, RecurringObservationRef,
    };
    let setup = Setup::new();
    let c = setup.owner.client();
    let cycle = setup.cycle;
    let scope = setup.scope;
    let catalog = setup.catalog;
    block_on(setup.owner.shutdown()).unwrap();
    block_on(async {
        let mut input = Opds2ProjectionInput {
            cycle,
            catalog,
            eligibility: vec![DiscoveryEligibility::Eligible; 257],
        };
        assert_eq!(
            c.project_supplied_opds2_catalog(scope.principal, scope.library, true, input.clone())
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds2Projection)
        );
        input.eligibility.truncate(6);
        input.catalog.revision = NonZeroU64::new(u64::MAX).unwrap();
        assert_eq!(
            c.project_supplied_opds2_catalog(scope.principal, scope.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds2Projection)
        );
        let observation = RecurringObservationRef {
            page: DiscoveryPageRef {
                cycle,
                sequence: NonZeroU64::new(1).unwrap(),
            },
            ordinal: NonZeroU16::new(1).unwrap(),
        };
        let bad = Opds2RepresentationRef {
            observation,
            ordinal: NonZeroU8::new(65).unwrap(),
        };
        assert_eq!(
            c.resolve_opds2_source_representation(scope.principal, scope.library, true, bad)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds2Projection)
        );
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(cycle, bad, "owned-bad-position"),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds2Projection)
        );
        let good = Opds2RepresentationRef {
            observation,
            ordinal: NonZeroU8::MIN,
        };
        for (bytes, attempts) in [(0, 2), (128, 0), (i64::MAX as u64 + 1, 2), (128, 65536)] {
            let mut item = capture(cycle, good, "owned-bad-domain");
            item.max_bytes = bytes;
            item.max_attempts = attempts;
            assert_eq!(
                c.admit_recurring_opds2_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    item,
                    limits()
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidLimits)
            );
        }
    });
}
