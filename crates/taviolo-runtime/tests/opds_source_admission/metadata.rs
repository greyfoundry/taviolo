use super::*;

#[test]
fn keyless_projection_metadata_and_reference_replay_remain_available_while_private_links_and_http_intent_require_original_key()
 {
    let setup = Setup::new();
    let scope = setup.scope;
    let input = projection(&setup);
    let record = block_on(setup.owner.client().project_supplied_opds2_catalog(
        scope.principal,
        scope.library,
        true,
        input.clone(),
    ))
    .unwrap()
    .record;
    let representation = record.items[0].representations[63];
    let first = block_on(setup.owner.client().admit_recurring_opds2_http_item(
        scope.principal,
        scope.library,
        true,
        capture(setup.cycle, representation, "owned-key-original"),
        limits(),
    ))
    .unwrap();
    block_on(setup.owner.shutdown()).unwrap();
    std::fs::rename(
        setup.root.path().join("acquisition.key"),
        setup.root.path().join("retained-owned-opds-admission-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let metadata = c
            .inspect_opds2_projection(scope.principal, scope.library, true, setup.cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(metadata.items[0].representations.len(), 64);
        assert_eq!(metadata.catalog.reference, setup.catalog);
        assert_eq!(
            metadata.page.candidates[0].cycle_admission.unwrap(),
            first.admission.charge
        );
        assert!(
            c.project_supplied_opds2_catalog(scope.principal, scope.library, true, input.clone())
                .await
                .unwrap()
                .replayed
        );
        assert_eq!(
            c.resolve_opds2_source_representation(
                scope.principal,
                scope.library,
                true,
                representation
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(setup.cycle, representation, "owned-key-original"),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_opds2_projection(scope.principal, scope.library, true, setup.cycle)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        assert_eq!(
            c.project_supplied_opds2_catalog(scope.principal, scope.library, true, input.clone())
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!setup.root.path().join("acquisition.key").exists());
    std::fs::rename(
        setup.root.path().join("retained-owned-opds-admission-key"),
        setup.root.path().join("acquisition.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let restored = c
            .resolve_opds2_source_representation(
                scope.principal,
                scope.library,
                true,
                representation,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            restored.source.unwrap().expose_secret(),
            "https://owned.example.test/actual/media/book-1-64.bin"
        );
        assert!(
            c.admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(setup.cycle, representation, "owned-key-original"),
                limits()
            )
            .await
            .unwrap()
            .admission
            .replayed
        );
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn current_disable_stops_new_effects_without_refunding_or_retargeting_original_receipts() {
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
        let first = c
            .admit_recurring_opds2_http_item(
                setup.scope.principal,
                setup.scope.library,
                true,
                capture(
                    setup.cycle,
                    record.items[0].representations[63],
                    "owned-disable-original",
                ),
                limits(),
            )
            .await
            .unwrap();
        let key = RecurringInterestKey::parse("owned-opds-interest").unwrap();
        let change = |enabled| RecurringInterestInput {
            source: setup.catalog.source,
            profile: ProfileParent {
                key: ProfileKey::parse("owned-opds-policy").unwrap(),
                revision: 1,
            },
            enabled,
            discovery: DiscoveryPatch::default(),
        };
        c.revise_recurring_interest(
            setup.scope.principal,
            setup.scope.library,
            true,
            &key,
            1,
            &change(false),
        )
        .await
        .unwrap();
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                setup.scope.principal,
                setup.scope.library,
                true,
                capture(
                    setup.cycle,
                    record.items[1].representations[0],
                    "owned-disabled-second"
                ),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        let replay = c
            .admit_recurring_opds2_http_item(
                setup.scope.principal,
                setup.scope.library,
                true,
                capture(
                    setup.cycle,
                    record.items[0].representations[63],
                    "owned-disable-original",
                ),
                limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, first.admission.charge);
        c.revise_recurring_interest(
            setup.scope.principal,
            setup.scope.library,
            true,
            &key,
            2,
            &change(true),
        )
        .await
        .unwrap();
        let second = c
            .admit_recurring_opds2_http_item(
                setup.scope.principal,
                setup.scope.library,
                true,
                capture(
                    setup.cycle,
                    record.items[1].representations[0],
                    "owned-disabled-second",
                ),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(second.admission.charge.ordinal.get(), 2);
        assert_eq!(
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
            .len(),
            2
        );
        setup.owner.shutdown().await.unwrap();
    });
}

#[test]
fn complete_root_accepts_256_original_publications_and_preserves_all_publication_statuses_without_jobs()
 {
    use taviolo_runtime::persistence::acquisitions::Opds2PublicationStatus;
    let dates = [
        None,
        Some("not-a-date"),
        Some("2026-12-01T10:00:00Z"),
        Some("1960-01-01T00:00:00Z"),
        Some("2026-12-01"),
    ];
    let publications=(0..256).map(|i| {
        let mut metadata=serde_json::json!({"title":format!("Owned publication {i}"),"identifier":format!("urn:owned:bound:{i}")});
        if let Some(date)=dates[i%5] {metadata["published"]=date.into();}
        serde_json::json!({"metadata":metadata,"links":[]})
    }).collect::<Vec<_>>();
    let setup=Setup::with_bytes(serde_json::to_vec(&serde_json::json!({"metadata":{"title":"Owned full root"},"links":[{"rel":"self","href":"catalog.json"}],"publications":publications})).unwrap());
    block_on(async {
        let c = setup.owner.client();
        let input = Opds2ProjectionInput {
            cycle: setup.cycle,
            catalog: setup.catalog,
            eligibility: vec![DiscoveryEligibility::Eligible; 256],
        };
        let projected = c
            .project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                input.clone(),
            )
            .await
            .unwrap();
        assert!(!projected.replayed);
        assert_eq!(projected.record.items.len(), 256);
        assert_eq!(projected.record.page.observations.len(), 256);
        let statuses = [
            Opds2PublicationStatus::Missing,
            Opds2PublicationStatus::Unrecognized,
            Opds2PublicationStatus::KnownNative,
            Opds2PublicationStatus::KnownOutsideNative,
            Opds2PublicationStatus::DateOnly,
        ];
        for (i, item) in projected.record.items.iter().enumerate() {
            assert_eq!(item.publication, statuses[i % 5]);
            assert!(item.representations.is_empty());
            assert_eq!(item.observation.ordinal.get(), (i + 1) as u16);
            assert_eq!(
                projected.record.page.observations[i].published_at.is_some(),
                i % 5 == 2
            );
        }
        assert!(
            c.project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                input
            )
            .await
            .unwrap()
            .replayed
        );
        assert!(
            c.list_http_acquisitions(
                setup.scope.principal,
                setup.scope.library,
                true,
                None,
                NonZeroU8::MIN
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        setup.owner.shutdown().await.unwrap();
    });
}

#[test]
fn projection_and_selected_original_link_remain_scoped_and_retries_compare_the_complete_http_intent()
 {
    let setup = Setup::new();
    let scope = setup.scope;
    let input = projection(&setup);
    let projected = block_on(setup.owner.client().project_supplied_opds2_catalog(
        scope.principal,
        scope.library,
        true,
        input.clone(),
    ))
    .unwrap();
    let reference = projected.record.items[0].representations[63];
    let original = block_on(setup.owner.client().admit_recurring_opds2_http_item(
        scope.principal,
        scope.library,
        true,
        capture(setup.cycle, reference, "owned-full-original-intent"),
        limits(),
    ))
    .unwrap();
    block_on(setup.owner.shutdown()).unwrap();
    let other = provision_local_scope(
        setup.root.path(),
        &ProvisioningKey::parse("owned-separate-projection-scope").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(other.principal, other.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_opds2_projection(other.principal, other.library, true, setup.cycle)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyNotFound)
        );
        assert_eq!(
            c.project_supplied_opds2_catalog(other.principal, other.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyNotFound)
        );
        assert_eq!(
            c.resolve_opds2_source_representation(other.principal, other.library, true, reference)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyNotFound)
        );
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                other.principal,
                other.library,
                true,
                capture(setup.cycle, reference, "owned-full-original-intent"),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyNotFound)
        );
        c.close_discovery_cycle(scope.principal, scope.library, true, setup.cycle)
            .await
            .unwrap();
        for (bytes, attempts) in [(129, 2), (128, 3)] {
            let mut changed = capture(setup.cycle, reference, "owned-full-original-intent");
            changed.max_bytes = bytes;
            changed.max_attempts = attempts;
            assert_eq!(
                c.admit_recurring_opds2_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    changed,
                    limits()
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::Conflict)
            );
        }
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(setup.cycle, reference, "owned-different-intent-key"),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleConflict)
        );
        let replay = c
            .admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(setup.cycle, reference, "owned-full-original-intent"),
                limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, original.admission.charge);
        assert!(
            c.list_http_acquisitions(other.principal, other.library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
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
        owner.shutdown().await.unwrap();
    });
}
