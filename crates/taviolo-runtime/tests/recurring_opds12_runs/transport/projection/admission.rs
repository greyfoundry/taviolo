use super::*;
use taviolo_runtime::persistence::acquisitions::{
    AcquisitionError, AcquisitionKey, Opds12ProjectionRecord, Opds12RepresentationRef,
    RecurringAdmissionLimits, RecurringOpds12HttpItem,
};
use taviolo_runtime::persistence::store::RequestError;

pub(super) fn admission_limits() -> RecurringAdmissionLimits {
    RecurringAdmissionLimits {
        max_pending: n(16),
        discovery_bounds: context().discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}

pub(super) fn input(reference: Opds12RepresentationRef) -> RecurringOpds12HttpItem {
    RecurringOpds12HttpItem {
        cycle: reference.observation.page.cycle,
        representation: reference,
        request_key: AcquisitionKey::parse("owned-selected-xml").unwrap(),
        max_bytes: 4096,
        max_attempts: 2,
    }
}
pub(super) fn project(
    bytes: Vec<u8>,
    eligibility: Vec<DiscoveryEligibility>,
) -> (Fixture, Opds12ProjectionRecord) {
    let (f, run) = observed(bytes);
    let record = block_on(f.owner.client().project_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        eligibility,
    ))
    .unwrap()
    .record;
    (f, record)
}

#[test]
fn xml_navigation_interaction_indirect_and_protected_choices_require_resolution_without_partial_jobs()
 {
    for links in [
        r#"<link rel="subsection" href="shelf.xml"/>"#,
        r#"<link rel="http://opds-spec.org/acquisition/borrow" href="borrow"/>"#,
        r#"<link xmlns:opds="http://opds-spec.org/2010/catalog" rel="http://opds-spec.org/acquisition/open-access" href="indirect"><opds:indirectAcquisition type="application/epub+zip"/></link>"#,
        r#"<link rel="http://opds-spec.org/acquisition/open-access" href="protected" type="application/vnd.adobe.adept+xml"/>"#,
    ] {
        let (f, record) = project(
            xml(&entry("urn:owned:selected", "", links)),
            vec![DiscoveryEligibility::Eligible],
        );
        block_on(async {
            let c = f.owner.client();
            let reference = record.items[0].representations[0];
            assert_eq!(
                c.admit_recurring_opds12_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    input(reference),
                    admission_limits(),
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::Opds12ResolutionRequired)
            );
            let after = c
                .inspect_opds12_projection(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    record.page.reference.cycle,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(after, record);
            assert!(
                c.list_http_acquisitions(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    None,
                    NonZeroU8::new(8).unwrap()
                )
                .await
                .unwrap()
                .entries
                .is_empty()
            );
            f.owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn xml_original_charge_replay_rejects_changed_request_key_limits_or_selected_link() {
    let links = r#"<link rel="http://opds-spec.org/acquisition/open-access" href="one.bin"/><link rel="http://opds-spec.org/acquisition/open-access" href="two.bin"/>"#;
    let (f, record) = project(
        xml(&entry("urn:owned:two-choices", "", links)),
        vec![DiscoveryEligibility::Eligible],
    );
    block_on(async {
        let c = f.owner.client();
        let reference = record.items[0].representations[0];
        let first = c
            .admit_recurring_opds12_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                input(reference),
                admission_limits(),
            )
            .await
            .unwrap();
        for change in 0..4 {
            let mut changed = input(reference);
            match change {
                0 => changed.request_key = AcquisitionKey::parse("owned-changed-request").unwrap(),
                1 => changed.max_bytes += 1,
                2 => changed.max_attempts += 1,
                _ => changed.representation = record.items[0].representations[1],
            }
            assert!(
                c.admit_recurring_opds12_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    changed,
                    admission_limits()
                )
                .await
                .is_err(),
                "change {change}"
            );
        }
        let replay = c
            .admit_recurring_opds12_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                input(reference),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, first.admission.charge);
        assert_eq!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(8).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            1
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn xml_admission_requires_current_grants_and_eligibility_and_fresh_hard_bounds() {
    for eligibility in [
        DiscoveryEligibility::Eligible,
        DiscoveryEligibility::Ineligible,
        DiscoveryEligibility::Undetermined,
    ] {
        let (f, record) = project(BODY.to_vec(), vec![eligibility]);
        block_on(async {
            let c = f.owner.client();
            let reference = record.items[0].representations[0];
            assert_eq!(
                c.admit_recurring_opds12_http_item(
                    f.scope.principal,
                    f.scope.library,
                    false,
                    input(reference),
                    admission_limits()
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::Denied)
            );
            let mut bounded = admission_limits();
            bounded.discovery_bounds.max_recurring_items = 1;
            assert_eq!(
                c.admit_recurring_opds12_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    input(reference),
                    bounded
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidRecurringPolicy)
            );
            if eligibility != DiscoveryEligibility::Eligible {
                assert_eq!(
                    c.admit_recurring_opds12_http_item(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        input(reference),
                        admission_limits()
                    )
                    .await
                    .unwrap_err(),
                    RequestError::Operation(AcquisitionError::RecurringCandidateUnavailable)
                );
            }
            c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
                .await
                .unwrap();
            assert_eq!(
                c.admit_recurring_opds12_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    input(reference),
                    admission_limits()
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::Denied)
            );
            c.grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
                .await
                .unwrap();
            assert!(
                c.list_http_acquisitions(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    None,
                    NonZeroU8::new(8).unwrap()
                )
                .await
                .unwrap()
                .entries
                .is_empty()
            );
            assert_eq!(
                c.inspect_opds12_projection(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    record.page.reference.cycle
                )
                .await
                .unwrap()
                .unwrap(),
                record
            );
            f.owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn closed_supplied_xml_cycle_recovers_original_charge_but_never_admits_another_selected_item() {
    let links = r#"<link rel="http://opds-spec.org/acquisition/open-access" href="one.bin" length="9999999"/>"#;
    let (f, projection) = supplied::prepare_supplied(xml(
        &(entry("urn:owned:first", "", links) + &entry("urn:owned:second", "", links))
    ));
    let record = block_on(f.owner.client().project_supplied_opds12_document(
        f.scope.principal,
        f.scope.library,
        true,
        projection,
    ))
    .unwrap()
    .record;
    let scope = f.scope;
    let reference = record.items[0].representations[0];
    let saved = block_on(async {
        let c = f.owner.client();
        let saved = c
            .admit_recurring_opds12_http_item(
                scope.principal,
                scope.library,
                true,
                input(reference),
                admission_limits(),
            )
            .await
            .unwrap();
        c.close_discovery_cycle(
            scope.principal,
            scope.library,
            true,
            record.page.reference.cycle,
        )
        .await
        .unwrap();
        f.owner.shutdown().await.unwrap();
        saved
    });
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let replay = c
            .admit_recurring_opds12_http_item(
                scope.principal,
                scope.library,
                true,
                input(reference),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, saved.admission.charge);
        assert_eq!(
            c.admit_recurring_opds12_http_item(
                scope.principal,
                scope.library,
                true,
                input(record.items[1].representations[0]),
                admission_limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleClosed)
        );
        assert_eq!(
            c.inspect_opds12_projection(
                scope.principal,
                scope.library,
                true,
                record.page.reference.cycle
            )
            .await
            .unwrap()
            .unwrap()
            .page
            .cycle
            .admitted,
            1
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn selected_original_xml_link_joins_the_existing_charge_and_exact_http_intent() {
    let (f, run) = observed(BODY.to_vec());
    block_on(async {
        let c = f.owner.client();
        let projection = c
            .project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap()
            .record;
        let representation = projection.items[0].representations[0];
        let input = || RecurringOpds12HttpItem {
            cycle: projection.page.reference.cycle,
            representation,
            request_key: AcquisitionKey::parse("owned-original-xml-link").unwrap(),
            max_bytes: 4096,
            max_attempts: 2,
        };
        let saved = c
            .admit_recurring_opds12_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                input(),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(!saved.admission.replayed);
        assert_eq!(saved.representation, representation);
        assert_eq!(
            saved.admission.charge.observation,
            representation.observation
        );
        assert_eq!(
            saved.admission.charge.identity,
            projection.page.observations[0].identity
        );
        assert_eq!(
            saved.admission.charge.item,
            projection.page.observations[0].item
        );
        let replay = c
            .admit_recurring_opds12_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                input(),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, saved.admission.charge);
        assert_eq!(replay.admission.record, saved.admission.record);
        let current = c
            .inspect_opds12_projection(f.scope.principal, f.scope.library, true, input().cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.page.cycle.admitted, 1);
        assert_eq!(
            current.page.candidates[0].cycle_admission,
            Some(saved.admission.charge)
        );
        f.owner.shutdown().await.unwrap();
    });
}
