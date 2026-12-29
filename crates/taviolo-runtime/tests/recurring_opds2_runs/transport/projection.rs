use super::*;
use taviolo_runtime::persistence::acquisitions::{
    AcquisitionKey, DiscoveryEligibility, Opds2ProjectionInput, RecurringAdmissionLimits,
    RecurringOpds2HttpItem,
};

#[test]
fn owned_opds2_projection_uses_only_its_completed_original_catalog_then_selects_one_exact_original_link()
 {
    let network = HttpFixture::new(|_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            BODY,
        ))
    });
    let origin = format!("http://owned-opds2-project.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalogs/actual.json"),
        Opds2RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let observed = http.observe_opds2_run(&f.owner, input).unwrap();
    block_on(async {
        let c = f.owner.client();
        // Manual byte-custody projection cannot claim ownership of this managed cycle.
        assert!(
            c.project_supplied_opds2_catalog(
                f.scope.principal,
                f.scope.library,
                true,
                Opds2ProjectionInput {
                    cycle: run.trigger.cycle.id,
                    catalog: observed.catalog.reference,
                    eligibility: vec![DiscoveryEligibility::Eligible]
                }
            )
            .await
            .is_err()
        );
        let projected = c
            .project_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert!(!projected.replayed);
        assert_eq!(projected.record.catalog, observed.catalog);
        assert_eq!(projected.record.page.reference.cycle, run.trigger.cycle.id);
        assert_eq!(projected.record.items.len(), 1);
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
        let original = projected.record.items[0].representations[0];
        let resolved = c
            .resolve_opds2_source_representation(f.scope.principal, f.scope.library, true, original)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.source.as_ref().unwrap().expose_secret(),
            format!("{origin}/media/book.bin")
        );
        let request = || RecurringOpds2HttpItem {
            cycle: run.trigger.cycle.id,
            representation: original,
            request_key: AcquisitionKey::parse("owned-opds2-original").unwrap(),
            max_bytes: 128,
            max_attempts: 2,
        };
        let limits = || RecurringAdmissionLimits {
            max_pending: n(16),
            discovery_bounds: f.context.discovery_bounds,
            parallelism_ceiling: NonZeroU16::new(8).unwrap(),
        };
        let first = c
            .admit_recurring_opds2_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                request(),
                limits(),
            )
            .await
            .unwrap();
        assert!(!first.admission.replayed);
        assert_eq!(first.representation, original);
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                request(),
                limits()
            )
            .await
            .unwrap()
            .admission
            .charge,
            first.admission.charge
        );
        assert_eq!(
            c.inspect_discovery_cycle(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap()
            .unwrap()
            .admitted,
            1
        );
        assert_eq!(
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
            .len(),
            1
        );
        assert!(
            c.project_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Ineligible]
            )
            .await
            .is_err()
        );
        assert!(
            c.project_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap()
            .replayed
        );
    });
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
