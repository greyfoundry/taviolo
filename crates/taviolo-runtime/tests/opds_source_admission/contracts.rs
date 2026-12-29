use super::*;
use taviolo_runtime::persistence::acquisitions::{
    DiscoveryPageEnd, DiscoveryPageKey, HttpAcquisitionRequest, RecurringHttpItem,
    RecurringPageInput,
};

#[test]
fn explicit_eligibility_is_part_of_the_original_projection_and_changed_or_partial_decisions_do_not_rewrite_it()
 {
    let setup = Setup::new();
    block_on(async {
        let c = setup.owner.client();
        let mut partial = projection(&setup);
        partial.eligibility.pop();
        assert_eq!(
            c.project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                partial
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds2Projection)
        );
        assert!(
            c.inspect_opds2_projection(
                setup.scope.principal,
                setup.scope.library,
                true,
                setup.cycle
            )
            .await
            .unwrap()
            .is_none()
        );
        let original = c
            .project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                projection(&setup),
            )
            .await
            .unwrap();
        let mut changed = projection(&setup);
        changed.eligibility[0] = DiscoveryEligibility::Ineligible;
        assert_eq!(
            c.project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                changed
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2ProjectionConflict)
        );
        let retry = c
            .project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                projection(&setup),
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.record.page.reference, original.record.page.reference);
        let different_cycle =
            next_cycle(&c, setup.scope, setup.interest, "same-master-new-cycle").await;
        let mut input = projection(&setup);
        input.cycle = different_cycle;
        assert_eq!(
            c.project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                input
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2ProjectionConflict)
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                setup.scope.principal,
                setup.scope.library,
                true,
                different_cycle
            )
            .await
            .unwrap()
            .is_none()
        );
        setup.owner.shutdown().await.unwrap();
    });
}
#[test]
fn grouped_missing_and_unsupported_identity_catalogs_remain_in_custody_without_partial_canonical_progress()
 {
    for case in ["groups", "missing", "unsupported"] {
        let mut body: serde_json::Value = serde_json::from_slice(&catalog_bytes()).unwrap();
        match case {
            "groups" => {
                body["groups"] = serde_json::json!([{"metadata":{"title":"owned separate group"},"publications":[]}])
            }
            "missing" => {
                body["publications"][0]["metadata"]
                    .as_object_mut()
                    .unwrap()
                    .remove("identifier");
            }
            _ => {
                body["publications"][0]["metadata"]["identifier"] =
                    serde_json::Value::String("x".repeat(2048))
            }
        }
        let bytes = serde_json::to_vec(&body).unwrap();
        let setup = Setup::with_bytes(bytes.clone());
        block_on(async {
            let c = setup.owner.client();
            assert_eq!(
                c.project_supplied_opds2_catalog(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    projection(&setup)
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::Opds2ResolutionRequired),
                "{case}"
            );
            assert!(
                c.inspect_opds2_projection(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    setup.cycle
                )
                .await
                .unwrap()
                .is_none()
            );
            assert!(
                c.inspect_recurring_discovery_page_head(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    setup.cycle
                )
                .await
                .unwrap()
                .is_none()
            );
            assert!(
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
                .is_empty()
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
            assert_eq!(
                c.resolve_opds2_catalog(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    setup.catalog
                )
                .await
                .unwrap()
                .unwrap()
                .private_bytes(),
                bytes
            );
            setup.owner.shutdown().await.unwrap();
        });
    }
}
#[test]
fn source_interaction_indirect_protection_and_templates_never_authorize_a_http_job() {
    for (case, kind) in [
        ("borrow", OpdsLinkKind::InteractionRequired),
        ("indirect", OpdsLinkKind::Indirect),
        ("protected", OpdsLinkKind::Protected),
        ("template", OpdsLinkKind::Template),
    ] {
        let mut body: serde_json::Value = serde_json::from_slice(&catalog_bytes()).unwrap();
        let link = &mut body["publications"][0]["links"][63];
        match case {
            "borrow" => link["rel"] = "http://opds-spec.org/acquisition/borrow".into(),
            "indirect" => {
                link["properties"] =
                    serde_json::json!({"indirectAcquisition":[{"type":"application/epub+zip"}]})
            }
            "protected" => {
                link["properties"] = serde_json::json!({"encrypted":{"scheme":"owned-fixture"}})
            }
            _ => {
                link["templated"] = true.into();
                link["href"] = "{?resource}".into();
            }
        }
        let setup = Setup::with_bytes(serde_json::to_vec(&body).unwrap());
        block_on(async {
            let c = setup.owner.client();
            let projected = c
                .project_supplied_opds2_catalog(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    projection(&setup),
                )
                .await
                .unwrap();
            let representation = projected.record.items[0].representations[63];
            let resolved = c
                .resolve_opds2_source_representation(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    representation,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resolved.kind, kind);
            assert_eq!(
                c.admit_recurring_opds2_http_item(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    capture(setup.cycle, representation, "owned-needs-resolution"),
                    limits()
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::Opds2ResolutionRequired)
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
            setup.owner.shutdown().await.unwrap();
        });
    }
}
#[test]
fn legacy_partial_page_and_arbitrary_canonical_request_interfaces_cannot_replace_original_opds_link_provenance()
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
        assert_eq!(
            c.record_recurring_discovery_page(
                setup.scope.principal,
                setup.scope.library,
                true,
                RecurringPageInput {
                    cycle: setup.cycle,
                    key: DiscoveryPageKey::parse("ordinary-legacy-page").unwrap(),
                    expected_previous: 1,
                    observed_at: 1,
                    end: DiscoveryPageEnd::More,
                    items: vec![]
                }
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceMaterialInterface)
        );
        for cycle in [
            setup.cycle,
            next_cycle(&c, setup.scope, setup.interest, "ordinary-new-cycle").await,
        ] {
            let row = &record.page.observations[0];
            let result = c
                .admit_recurring_http_item(
                    setup.scope.principal,
                    setup.scope.library,
                    true,
                    RecurringHttpItem {
                        cycle,
                        item: row.item,
                        identity: row.identity,
                        request_key: AcquisitionKey::parse("ordinary-generic-input").unwrap(),
                        request: HttpAcquisitionRequest::new(
                            SourceUri::from_owned(
                                "https://owned.example.test/ordinary-explicit-input".into(),
                            )
                            .unwrap(),
                            128,
                            2,
                        )
                        .unwrap(),
                    },
                    limits(),
                )
                .await;
            assert_eq!(
                result.unwrap_err(),
                RequestError::Operation(AcquisitionError::SourceMaterialInterface)
            );
            assert_eq!(
                c.inspect_discovery_cycle(setup.scope.principal, setup.scope.library, true, cycle)
                    .await
                    .unwrap()
                    .unwrap()
                    .admitted,
                0
            );
        }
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
        let valid = c
            .admit_recurring_opds2_http_item(
                setup.scope.principal,
                setup.scope.library,
                true,
                capture(
                    setup.cycle,
                    record.items[0].representations[63],
                    "owned-exact-choice",
                ),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(valid.admission.record.id.get(), 1);
        setup.owner.shutdown().await.unwrap();
    });
}
