use super::admission::*;
use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, DiscoveryCycleKey, Opds12DocumentInput, Opds12ProjectionInput,
        RecurringCyclePolicyInput, RecurringCyclePurpose,
    },
    store::RequestError,
};

#[test]
fn later_xml_identity_head_blocks_new_stale_effects_but_original_charges_replay_after_disable() {
    for charged in [false, true] {
        let links =
            r#"<link rel="http://opds-spec.org/acquisition/open-access" href="original.bin"/>"#;
        let (f, projection) =
            supplied::prepare_supplied(xml(&entry("urn:owned:stable", "", links)));
        block_on(async {
            let c = f.owner.client();
            let scope = f.scope;
            let original = c
                .project_supplied_opds12_document(scope.principal, scope.library, true, projection)
                .await
                .unwrap()
                .record;
            let reference = original.items[0].representations[0];
            let saved = if charged {
                Some(
                    c.admit_recurring_opds12_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        input(reference),
                        admission_limits(),
                    )
                    .await
                    .unwrap(),
                )
            } else {
                None
            };
            let document = c
                .record_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    1,
                    Opds12DocumentInput::new(
                        f.config,
                        SourceUri::from_owned("https://owned.example.test/later.xml".into())
                            .unwrap(),
                        xml(&entry(
                            "urn:owned:stable",
                            "",
                            &links.replace("original.bin", "later.bin"),
                        )),
                    )
                    .unwrap(),
                )
                .await
                .unwrap()
                .document
                .reference;
            let cycle = c
                .open_discovery_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoveryCycleKey::parse("owned-later-xml-head").unwrap(),
                    n(4),
                )
                .await
                .unwrap()
                .cycle
                .id;
            c.bind_recurring_cycle_policy(
                scope.principal,
                scope.library,
                true,
                RecurringCyclePolicyInput {
                    cycle,
                    interest: f.interest.interest.id,
                    revision: 1,
                    alias: None,
                    purpose: RecurringCyclePurpose::Recurring,
                    context: f.context,
                },
            )
            .await
            .unwrap();
            let later = c
                .project_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    Opds12ProjectionInput {
                        cycle,
                        document,
                        eligibility: vec![DiscoveryEligibility::Eligible],
                    },
                )
                .await
                .unwrap()
                .record;
            if let Some(saved) = saved {
                c.revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &RecurringInterestKey::parse("interest").unwrap(),
                    1,
                    &RecurringInterestInput {
                        source: f.config.source,
                        profile: f.interest.profile.clone(),
                        enabled: false,
                        discovery: f.interest.discovery,
                    },
                )
                .await
                .unwrap();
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
                        input(later.items[0].representations[0]),
                        admission_limits()
                    )
                    .await
                    .unwrap_err(),
                    RequestError::Operation(AcquisitionError::CycleConflict)
                );
            } else {
                assert_eq!(
                    c.admit_recurring_opds12_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        input(reference),
                        admission_limits()
                    )
                    .await
                    .unwrap_err(),
                    RequestError::Operation(AcquisitionError::SourceRepresentationStale)
                );
                let fresh = c
                    .admit_recurring_opds12_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        input(later.items[0].representations[0]),
                        admission_limits(),
                    )
                    .await
                    .unwrap();
                assert_eq!(fresh.admission.charge.observation.page.cycle, cycle);
                assert!(!fresh.admission.replayed);
            }
            assert_eq!(
                c.list_http_acquisitions(
                    scope.principal,
                    scope.library,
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
}

#[test]
fn charged_xml_metadata_is_keyless_while_original_request_replay_requires_retained_custody() {
    let (f, record) = project(BODY.to_vec(), vec![DiscoveryEligibility::Eligible]);
    let reference = record.items[0].representations[0];
    let scope = f.scope;
    let saved = block_on(f.owner.client().admit_recurring_opds12_http_item(
        scope.principal,
        scope.library,
        true,
        input(reference),
        admission_limits(),
    ))
    .unwrap();
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("retained-owned-xml-admission-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let metadata = c
            .inspect_opds12_projection(
                scope.principal,
                scope.library,
                true,
                record.page.reference.cycle,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            metadata.page.candidates[0].cycle_admission,
            Some(saved.admission.charge)
        );
        assert_eq!(
            c.inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                saved.admission.charge.interest,
                saved.admission.charge.item
            )
            .await
            .unwrap()
            .unwrap()
            .admission,
            Some(saved.admission.charge)
        );
        assert_eq!(
            c.admit_recurring_opds12_http_item(
                scope.principal,
                scope.library,
                true,
                input(reference),
                admission_limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!f.root.path().join("acquisition.key").exists());
    std::fs::rename(
        f.root.path().join("retained-owned-xml-admission-key"),
        f.root.path().join("acquisition.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let replay = owner
            .client()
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
        owner.shutdown().await.unwrap();
    });
}
