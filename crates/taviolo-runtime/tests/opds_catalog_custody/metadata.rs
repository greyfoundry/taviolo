use super::*;

#[test]
fn custody_metadata_survives_key_loss_but_private_catalog_and_original_retry_require_the_owned_key()
{
    let (root, scope, owner, configuration) = fixture();
    let first = block_on(owner.client().record_supplied_opds2_catalog(
        scope.principal,
        scope.library,
        true,
        0,
        input(configuration, original_bytes()),
    ))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("retained-owned-catalog-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                first.catalog.reference
            )
            .await
            .unwrap(),
            Some(first.catalog)
        );
        assert_eq!(
            c.inspect_opds2_catalog_head(
                scope.principal,
                scope.library,
                true,
                configuration.source
            )
            .await
            .unwrap(),
            Some(first.catalog)
        );
        assert_eq!(
            c.resolve_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                first.catalog.reference
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        assert_eq!(
            c.record_supplied_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                0,
                input(configuration, original_bytes())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        assert_eq!(
            c.inspect_opds2_catalog(
                scope.principal,
                scope.library,
                false,
                first.catalog.reference
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_opds2_catalog_head(
                scope.principal,
                scope.library,
                true,
                configuration.source
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        assert_eq!(
            c.resolve_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                first.catalog.reference
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        assert_eq!(
            c.record_supplied_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                0,
                input(configuration, original_bytes())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
    std::fs::rename(
        root.path().join("retained-owned-catalog-key"),
        root.path().join("acquisition.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let resolved = c
            .resolve_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                first.catalog.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resolved.private_bytes(), original_bytes());
        assert!(
            c.record_supplied_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                0,
                input(configuration, original_bytes())
            )
            .await
            .unwrap()
            .replayed
        );
        owner.shutdown().await.unwrap();
    });
}
