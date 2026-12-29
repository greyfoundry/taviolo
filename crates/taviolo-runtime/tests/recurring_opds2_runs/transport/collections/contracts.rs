use super::*;

#[test]
fn explicit_root_with_unresolved_other_groups_preserves_strict_legacy_root_semantics_and_creates_no_capture()
 {
    let mut body = body();
    body["groups"] = serde_json::json!([{"metadata":{"title":"retained unresolved"},"publications":[{"metadata":{"title":"missing id"},"links":[]}]}]);
    let (f, run, original) = observed(body);
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.project_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2ResolutionRequired)
        );
        let saved = c
            .project_recurring_opds2_collection(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                Opds2Collection::Root,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert_eq!(saved.record.collection, Opds2Collection::Root);
        assert_eq!(saved.record.catalog, original.catalog);
        assert_eq!(saved.record.items.len(), 1);
        assert!(
            c.project_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .is_err()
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
        f.owner.shutdown().await.unwrap();
    });
}
#[test]
fn unresolved_selected_identities_and_invalid_or_partial_collection_choices_leave_no_native_checkpoint()
 {
    for identity in [
        None,
        Some(serde_json::json!({"owned":"unsupported identifier shape"})),
    ] {
        let mut body = body();
        let mut publication = body["publications"][0].clone();
        if let Some(identity) = identity {
            publication["metadata"]["identifier"] = identity;
        } else {
            publication["metadata"]
                .as_object_mut()
                .unwrap()
                .remove("identifier");
        }
        body["groups"] = serde_json::json!([{"metadata":{"title":"explicit unresolved"},"publications":[publication]}]);
        let (f, run, _) = observed(body);
        for (choice, eligibility, expected) in [
            (
                group(1),
                vec![DiscoveryEligibility::Eligible],
                AcquisitionError::Opds2ResolutionRequired,
            ),
            (group(2), vec![], AcquisitionError::InvalidOpds2Projection),
            (group(65), vec![], AcquisitionError::InvalidOpds2Projection),
            (
                Opds2Collection::Root,
                vec![],
                AcquisitionError::InvalidOpds2Projection,
            ),
        ] {
            assert_eq!(
                block_on(f.owner.client().project_recurring_opds2_collection(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id,
                    choice,
                    eligibility
                ))
                .unwrap_err(),
                RequestError::Operation(expected)
            );
            assert_no_projection(&f, run.trigger.cycle.id);
        }
        let saved = block_on(f.owner.client().project_recurring_opds2_collection(
            f.scope.principal,
            f.scope.library,
            true,
            run.id,
            Opds2Collection::Root,
            vec![DiscoveryEligibility::Ineligible],
        ))
        .unwrap();
        assert_eq!(saved.record.items.len(), 1);
        assert_eq!(
            saved.record.page.observations[0].eligibility,
            DiscoveryEligibility::Ineligible
        );
        block_on(f.owner.shutdown()).unwrap();
    }
}
#[test]
fn an_explicit_empty_collection_is_only_an_empty_native_mapping_and_cannot_be_replayed_as_another_collection()
 {
    let mut body = body();
    body["groups"] = serde_json::json!([{"metadata":{"title":"empty original"},"publications":[]}]);
    let (f, run, _) = observed(body);
    let saved = block_on(f.owner.client().project_recurring_opds2_collection(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        group(1),
        vec![],
    ))
    .unwrap();
    assert!(saved.record.items.is_empty());
    assert!(saved.record.page.observations.is_empty());
    assert_eq!(saved.record.collection, group(1));
    assert!(
        block_on(f.owner.client().project_recurring_opds2_collection(
            f.scope.principal,
            f.scope.library,
            true,
            run.id,
            Opds2Collection::Root,
            vec![DiscoveryEligibility::Eligible]
        ))
        .is_err()
    );
    assert_eq!(native_counts(f.root.path()), [1, 2, 1, 1, 1, 1, 0, 0, 0]);
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn maximum_original_group_location_retains_all_sixty_five_collection_counts_without_implicit_flattening()
 {
    let mut body = body();
    let publication = body["publications"][0].clone();
    body["publications"] = serde_json::json!([]);
    body["groups"]=serde_json::Value::Array((1..=64).map(|i|serde_json::json!({"metadata":{"title":format!("Owned group {i}")},"publications":if i==64 {vec![publication.clone()]}else{vec![]}})).collect());
    let (f, run, _) = observed(body);
    let saved = block_on(f.owner.client().project_recurring_opds2_collection(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        group(64),
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap();
    assert_eq!(saved.record.collection, group(64));
    assert_eq!(saved.record.catalog.groups, 64);
    assert_eq!(saved.record.items.len(), 1);
    assert_eq!(native_counts(f.root.path()), [1, 65, 1, 1, 1, 1, 1, 1, 0]);
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn cold_selected_metadata_and_exact_replay_need_no_private_key_but_original_link_resolution_does() {
    let (f, run, _) = observed(body());
    let principal = f.scope.principal;
    let library = f.scope.library;
    let saved = block_on(f.owner.client().project_recurring_opds2_collection(
        principal,
        library,
        true,
        run.id,
        Opds2Collection::Root,
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap();
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("original-owned.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_opds2_projection(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .unwrap(),
            saved.record
        );
        assert!(
            c.project_recurring_opds2_collection(
                principal,
                library,
                true,
                run.id,
                Opds2Collection::Root,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap()
            .replayed
        );
        assert!(
            c.resolve_opds2_source_representation(
                principal,
                library,
                true,
                saved.record.items[0].representations[0]
            )
            .await
            .is_err()
        );
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn fresh_collection_projection_requires_current_scope_grants_and_enabled_intent_after_actual_observation()
 {
    use taviolo_core::security::Action;
    for revoke in [false, true] {
        let (f, run, _) = observed(body());
        block_on(async {
            let c = f.owner.client();
            assert!(
                c.project_recurring_opds2_collection(
                    f.scope.principal,
                    f.scope.library,
                    false,
                    run.id,
                    Opds2Collection::Root,
                    vec![DiscoveryEligibility::Eligible]
                )
                .await
                .is_err()
            );
            if revoke {
                c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
                    .await
                    .unwrap();
            } else {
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
            }
            assert!(
                c.project_recurring_opds2_collection(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id,
                    Opds2Collection::Root,
                    vec![DiscoveryEligibility::Eligible]
                )
                .await
                .is_err()
            );
            if revoke {
                c.grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
                    .await
                    .unwrap();
            }
        });
        assert_no_projection(&f, run.trigger.cycle.id);
        block_on(f.owner.shutdown()).unwrap();
    }
}
