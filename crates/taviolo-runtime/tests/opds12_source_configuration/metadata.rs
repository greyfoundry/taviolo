use super::*;

#[test]
fn opds12_original_metadata_remains_scoped_and_available_after_key_loss_while_private_input_requires_original_key()
 {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let (root, scope, owner, source) = fixture();
    let first = block_on(owner.client().revise_opds12_source_configuration(
        scope.principal,
        scope.library,
        true,
        source,
        0,
        configured("first", 65536),
    ))
    .unwrap();
    let second = block_on(owner.client().revise_opds12_source_configuration(
        scope.principal,
        scope.library,
        true,
        source,
        1,
        configured("second", 131072),
    ))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("retained-owned-config-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let old = c
            .inspect_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                first.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert!(!old.current);
        assert_eq!(old.recorded_at, first.configuration.recorded_at);
        assert_eq!(
            c.inspect_opds12_source_configuration_head(
                scope.principal,
                scope.library,
                true,
                source
            )
            .await
            .unwrap(),
            Some(second.configuration)
        );
        assert_eq!(
            c.resolve_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                old.reference
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        assert_eq!(
            c.revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                configured("first", 65536)
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        assert_eq!(
            c.inspect_opds12_source_configuration(
                scope.principal,
                scope.library,
                false,
                old.reference
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_opds12_source_configuration_head(
                scope.principal,
                scope.library,
                true,
                source
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
    });
    block_on(owner.shutdown()).unwrap();
    assert!(!root.path().join("acquisition.key").exists());
    std::fs::rename(
        root.path().join("retained-owned-config-key"),
        root.path().join("acquisition.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let restored = c
            .resolve_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                first.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            restored.document.expose_secret(),
            configured("first", 65536).document.expose_secret()
        );
        owner.shutdown().await.unwrap();
    });
}
