use super::*;

#[test]
fn supplied_document_history_is_scoped_and_independent_for_stable_sources_even_at_the_same_uri() {
    let (root, scope, owner, configuration) = fixture();
    let first = block_on(owner.client().record_supplied_opds12_document(
        scope.principal,
        scope.library,
        true,
        0,
        input(configuration, original_bytes()),
    ))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    let other = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("other-owned-document-scope").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(other.principal, other.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(
            c.inspect_opds12_document(
                other.principal,
                other.library,
                true,
                first.document.reference
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.resolve_opds12_document(
                other.principal,
                other.library,
                true,
                first.document.reference
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_opds12_document_head(
                other.principal,
                other.library,
                true,
                configuration.source
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.record_supplied_opds12_document(
                other.principal,
                other.library,
                true,
                0,
                input(configuration, original_bytes())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceConflict)
        );
        let second = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-opds-account").unwrap(),
                &DiscoverySourceIdentifier::parse("separate-stable-document").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let config2 = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                second,
                0,
                Opds12SourceConfigurationInput {
                    document: document(),
                    limits: limits(),
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let independent = c
            .record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                0,
                input(config2, empty_bytes()),
            )
            .await
            .unwrap();
        assert_ne!(
            independent.document.reference.source,
            first.document.reference.source
        );
        assert_eq!(independent.document.reference.revision.get(), 1);
        assert_eq!(
            c.inspect_opds12_document_head(
                scope.principal,
                scope.library,
                true,
                configuration.source
            )
            .await
            .unwrap(),
            Some(first.document)
        );
        assert_eq!(
            c.resolve_opds12_document(
                scope.principal,
                scope.library,
                true,
                first.document.reference
            )
            .await
            .unwrap()
            .unwrap()
            .private_bytes(),
            original_bytes()
        );
        owner.shutdown().await.unwrap();
    });
}
