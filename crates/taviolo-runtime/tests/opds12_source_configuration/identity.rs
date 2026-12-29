use super::*;
use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};

#[test]
fn opds12_normal_other_scope_cannot_inspect_or_change_unrelated_declared_catalogue_input() {
    let (root, scope, owner, source) = fixture();
    let saved = block_on(owner.client().revise_opds12_source_configuration(
        scope.principal,
        scope.library,
        true,
        source,
        0,
        input("original", limits()),
    ))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    let other = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("other-opds-scope").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(other.principal, other.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(
            c.inspect_opds12_source_configuration(
                other.principal,
                other.library,
                true,
                saved.configuration.reference
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.resolve_opds12_source_configuration(
                other.principal,
                other.library,
                true,
                saved.configuration.reference
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.revise_opds12_source_configuration(
                other.principal,
                other.library,
                true,
                source,
                0,
                input("other", limits())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceConflict)
        );
        let own = c
            .resolve_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                saved.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            own.document.expose_secret(),
            input("original", limits()).document.expose_secret()
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds12_source_configurations_follow_stable_identity_independently_of_mutable_alias_heads() {
    use taviolo_runtime::persistence::acquisitions::{
        DiscoverySourceAliasInput, DiscoverySourceAliasKey,
    };
    let (_root, scope, owner, first) = fixture();
    block_on(async {
        let c = owner.client();
        // Use the original source namespace; both stable IDs remain distinct even with one input.
        let namespace = c
            .inspect_discovery_source(scope.principal, scope.library, true, first)
            .await
            .unwrap()
            .unwrap()
            .namespace;
        let second = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &DiscoverySourceIdentifier::parse("independent-second-opds12").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        assert_ne!(first, second);
        let alias = DiscoverySourceAliasKey::parse("mutable-opds12-handle").unwrap();
        let old_alias = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: namespace.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(first),
                    observed_at: 1,
                },
            )
            .await
            .unwrap()
            .alias;
        let original = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                first,
                0,
                configured("same-input", 65536),
            )
            .await
            .unwrap();
        let independent = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                second,
                0,
                configured("same-input", 65536),
            )
            .await
            .unwrap();
        c.revise_discovery_source_alias(
            scope.principal,
            scope.library,
            true,
            DiscoverySourceAliasInput {
                namespace: namespace.clone(),
                alias: alias.clone(),
                expected_revision: 1,
                target: Some(second),
                observed_at: 2,
            },
        )
        .await
        .unwrap();
        c.revise_opds12_source_configuration(
            scope.principal,
            scope.library,
            true,
            first,
            1,
            configured("first-future", 131072),
        )
        .await
        .unwrap();
        let historical_alias = c
            .inspect_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                old_alias.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(historical_alias.target, Some(first));
        let current_alias = c
            .resolve_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &alias,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current_alias.target, Some(second));
        let old_input = c
            .resolve_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                original.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        let separate_input = c
            .resolve_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                independent.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert!(!old_input.configuration.current);
        assert!(separate_input.configuration.current);
        assert_eq!(separate_input.configuration, independent.configuration);
        assert_eq!(
            old_input.document.expose_secret(),
            separate_input.document.expose_secret()
        );
        assert_eq!(
            c.inspect_opds12_source_configuration_head(
                scope.principal,
                scope.library,
                true,
                second
            )
            .await
            .unwrap()
            .unwrap(),
            independent.configuration
        );
        owner.shutdown().await.unwrap();
    });
}
