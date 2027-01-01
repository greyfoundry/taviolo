//! Read-only native catalogue consumers over disposable owned metadata.
use std::{num::NonZeroU16, path::Path};
use taviolo_core::security::Action;
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{
        NativeCatalogueError, NativeContentError, find_catalogue_source_item,
        inspect_catalogue_item, inspect_catalogue_source_identity,
    },
    persistence::{
        acquisitions::{DiscoverySourceId, DiscoverySourceIdentifier, DiscoverySourceNamespace},
        catalogue::{
            CatalogueError, ContentItemId, SourceItemIdentifier, SourceItemIdentityId,
            SourceItemRegistered,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::{RequestError, StoreOwner},
    },
};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}
fn config(root: &Path) -> BootstrapConfig {
    BootstrapConfig::from_json(
        &serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "state_root": root, "max_parallelism": 2
        }))
        .unwrap(),
    )
    .unwrap()
}
struct Fixture {
    root: tempfile::TempDir,
    scope: ProvisionedScope,
    other: ProvisionedScope,
    source: DiscoverySourceId,
    second_source: DiscoverySourceId,
    other_source: DiscoverySourceId,
    identifier: SourceItemIdentifier,
    original: SourceItemRegistered,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("native-catalogue-a").unwrap(),
        )
        .unwrap();
        let other = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("native-catalogue-b").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let identifier = SourceItemIdentifier::parse("owned-provider-item").unwrap();
        let (source, second_source, other_source, original) = runtime().block_on(async {
            let client = owner.client();
            for current in [scope, other] {
                client
                    .grant_local_action(current.principal, current.library, Action::CreateJob)
                    .await
                    .unwrap();
            }
            let namespace = DiscoverySourceNamespace::parse("owned-catalogue-fixture").unwrap();
            let mut sources = Vec::new();
            for (current, name) in [
                (scope, "source-a"),
                (scope, "source-b"),
                (other, "source-c"),
            ] {
                sources.push(
                    client
                        .register_discovery_source(
                            current.principal,
                            current.library,
                            true,
                            &namespace,
                            &DiscoverySourceIdentifier::parse(name).unwrap(),
                        )
                        .await
                        .unwrap()
                        .source
                        .id,
                );
            }
            let original = client
                .register_source_item(
                    scope.principal,
                    scope.library,
                    true,
                    sources[0],
                    &identifier,
                )
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
            (sources[0], sources[1], sources[2], original)
        });
        Self {
            root,
            scope,
            other,
            source,
            second_source,
            other_source,
            identifier,
            original,
        }
    }
    fn config(&self) -> BootstrapConfig {
        config(self.root.path())
    }
    fn acknowledged_close_is_observable(&self) {
        let owner = StoreOwner::open(self.root.path(), NonZeroU16::MIN).unwrap();
        runtime().block_on(owner.shutdown()).unwrap();
    }
    fn set_grant(&self, permitted: bool) {
        let owner = StoreOwner::open(self.root.path(), NonZeroU16::MIN).unwrap();
        runtime().block_on(async {
            let client = owner.client();
            if permitted {
                client
                    .grant_local_action(self.scope.principal, self.scope.library, Action::CreateJob)
                    .await
                    .unwrap();
            } else {
                client
                    .revoke_local_grant(self.scope.principal, self.scope.library, Action::CreateJob)
                    .await
                    .unwrap();
            }
            owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn native_catalogue_reads_preserve_original_ids_and_source_specific_provenance_after_close() {
    let fixture = Fixture::new();
    let config = fixture.config();
    let found =
        find_catalogue_source_item(&config, fixture.scope, fixture.source, &fixture.identifier)
            .unwrap()
            .unwrap();
    assert_eq!(found.item, fixture.original.item);
    assert_eq!(found.identity, fixture.original.identity);
    assert_eq!(found.provenance, Some(fixture.original.provenance.clone()));
    fixture.acknowledged_close_is_observable();

    let elsewhere = find_catalogue_source_item(
        &config,
        fixture.scope,
        fixture.second_source,
        &fixture.identifier,
    )
    .unwrap()
    .unwrap();
    assert_eq!(elsewhere.item, fixture.original.item);
    assert_eq!(elsewhere.identity, fixture.original.identity);
    assert_eq!(elsewhere.provenance, None);
    fixture.acknowledged_close_is_observable();
    assert_eq!(
        inspect_catalogue_item(&config, fixture.scope, fixture.original.item.id).unwrap(),
        Some(fixture.original.item.clone())
    );
    fixture.acknowledged_close_is_observable();
    assert_eq!(
        inspect_catalogue_source_identity(&config, fixture.scope, fixture.original.identity.id)
            .unwrap(),
        Some(fixture.original.identity.clone())
    );
    fixture.acknowledged_close_is_observable();
    assert_eq!(
        inspect_catalogue_item(
            &config,
            fixture.scope,
            ContentItemId::from_u64(i64::MAX as u64).unwrap(),
        )
        .unwrap(),
        None
    );
    assert_eq!(
        inspect_catalogue_source_identity(
            &config,
            fixture.scope,
            SourceItemIdentityId::from_u64(i64::MAX as u64).unwrap(),
        )
        .unwrap(),
        None
    );
    let owner = StoreOwner::open(fixture.root.path(), NonZeroU16::MIN).unwrap();
    runtime().block_on(async {
        let still_unobserved = owner
            .client()
            .find_source_item(
                fixture.scope.principal,
                fixture.scope.library,
                true,
                fixture.second_source,
                &fixture.identifier,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(still_unobserved.provenance, None);
        owner.shutdown().await.unwrap();
    });
    assert!(!fixture.root.path().join("acquisition.key").exists());
}

#[test]
fn native_catalogue_current_scope_and_completed_grant_decisions_remain_explicit() {
    let fixture = Fixture::new();
    let config = fixture.config();
    assert_eq!(
        inspect_catalogue_item(&config, fixture.other, fixture.original.item.id).unwrap(),
        None
    );
    assert_eq!(
        inspect_catalogue_source_identity(&config, fixture.other, fixture.original.identity.id)
            .unwrap(),
        None
    );
    for source in [fixture.source, fixture.other_source] {
        assert_eq!(
            find_catalogue_source_item(&config, fixture.other, source, &fixture.identifier)
                .unwrap(),
            None
        );
    }
    fixture.acknowledged_close_is_observable();
    fixture.set_grant(false);
    fn denied<T>(result: Result<T, NativeCatalogueError>) {
        assert!(matches!(
            result,
            Err(NativeCatalogueError::Request(RequestError::Operation(
                CatalogueError::Denied
            )))
        ));
    }
    denied(find_catalogue_source_item(
        &config,
        fixture.scope,
        fixture.source,
        &fixture.identifier,
    ));
    fixture.acknowledged_close_is_observable();
    denied(inspect_catalogue_item(
        &config,
        fixture.scope,
        fixture.original.item.id,
    ));
    fixture.acknowledged_close_is_observable();
    denied(inspect_catalogue_source_identity(
        &config,
        fixture.scope,
        fixture.original.identity.id,
    ));
    fixture.acknowledged_close_is_observable();
    fixture.set_grant(true);
    assert_eq!(
        inspect_catalogue_item(&config, fixture.scope, fixture.original.item.id).unwrap(),
        Some(fixture.original.item.clone())
    );
    fixture.acknowledged_close_is_observable();
}

#[test]
fn native_catalogue_nested_context_is_refused_before_creating_state() {
    let fixture = Fixture::new();
    let missing = fixture.root.path().join("not-opened");
    let config = config(&missing);
    fn invalid_context<T>(result: Result<T, NativeCatalogueError>) {
        assert!(matches!(
            result,
            Err(NativeCatalogueError::Native(
                NativeContentError::InvalidContext
            ))
        ));
    }
    runtime().block_on(async {
        invalid_context(find_catalogue_source_item(
            &config,
            fixture.scope,
            fixture.source,
            &fixture.identifier,
        ));
        invalid_context(inspect_catalogue_item(
            &config,
            fixture.scope,
            fixture.original.item.id,
        ));
        invalid_context(inspect_catalogue_source_identity(
            &config,
            fixture.scope,
            fixture.original.identity.id,
        ));
    });
    assert!(!missing.exists());
    fixture.acknowledged_close_is_observable();
}

#[test]
fn catalogue_v1_reads_emit_only_current_scope_metadata_after_acknowledged_close() {
    use taviolo_runtime::execution::native::{
        find_catalogue_source_item_json_v1, inspect_catalogue_item_json_v1,
        inspect_catalogue_source_identity_json_v1,
    };
    let fixture = Fixture::new();
    let config = fixture.config();
    let item = serde_json::json!({
        "id":fixture.original.item.id.get().to_string(),
        "registered_at_unix_seconds":fixture.original.item.registered_at.to_string()
    });
    let identity = serde_json::json!({
        "id":fixture.original.identity.id.get().to_string(),
        "item_id":fixture.original.item.id.get().to_string(),
        "registered_at_unix_seconds":fixture.original.identity.registered_at.to_string()
    });
    let observed = inspect_catalogue_item_json_v1(&config, fixture.scope, fixture.original.item.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&observed).unwrap(),
        serde_json::json!({"api_major":1,"item":item})
    );
    fixture.acknowledged_close_is_observable();
    let observed = inspect_catalogue_source_identity_json_v1(
        &config,
        fixture.scope,
        fixture.original.identity.id,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&observed).unwrap(),
        serde_json::json!({"api_major":1,"identity":identity})
    );
    fixture.acknowledged_close_is_observable();
    for (source, provenance) in [
        (
            fixture.source,
            serde_json::json!({
                "source_id":fixture.source.get().to_string(),
                "identity_id":fixture.original.identity.id.get().to_string(),
                "registered_at_unix_seconds":fixture.original.provenance.registered_at.to_string()
            }),
        ),
        (fixture.second_source, serde_json::Value::Null),
    ] {
        let observed =
            find_catalogue_source_item_json_v1(&config, fixture.scope, source, &fixture.identifier)
                .unwrap()
                .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&observed).unwrap(),
            serde_json::json!({"api_major":1,"item":item,"identity":identity,"provenance":provenance})
        );
        fixture.acknowledged_close_is_observable();
    }
    assert!(
        inspect_catalogue_item_json_v1(&config, fixture.other, fixture.original.item.id)
            .unwrap()
            .is_none()
    );
    assert!(
        inspect_catalogue_source_identity_json_v1(
            &config,
            fixture.other,
            fixture.original.identity.id
        )
        .unwrap()
        .is_none()
    );
    assert!(
        find_catalogue_source_item_json_v1(
            &config,
            fixture.other,
            fixture.other_source,
            &fixture.identifier
        )
        .unwrap()
        .is_none()
    );
    fixture.acknowledged_close_is_observable();
    fixture.set_grant(false);
    for result in [
        inspect_catalogue_item_json_v1(&config, fixture.scope, fixture.original.item.id),
        inspect_catalogue_source_identity_json_v1(
            &config,
            fixture.scope,
            fixture.original.identity.id,
        ),
        find_catalogue_source_item_json_v1(
            &config,
            fixture.scope,
            fixture.source,
            &fixture.identifier,
        ),
    ] {
        assert!(matches!(
            result,
            Err(NativeCatalogueError::Request(RequestError::Operation(
                CatalogueError::Denied
            )))
        ));
    }
    fixture.acknowledged_close_is_observable();
    assert!(!fixture.root.path().join("acquisition.key").exists());
}

#[test]
fn catalogue_v1_nested_context_is_refused_before_any_state_is_created() {
    use taviolo_runtime::execution::native::{
        find_catalogue_source_item_json_v1, inspect_catalogue_item_json_v1,
        inspect_catalogue_source_identity_json_v1,
    };
    let fixture = Fixture::new();
    let missing = fixture.root.path().join("wire-not-opened");
    let config = config(&missing);
    runtime().block_on(async {
        for result in [
            inspect_catalogue_item_json_v1(&config, fixture.scope, fixture.original.item.id),
            inspect_catalogue_source_identity_json_v1(
                &config,
                fixture.scope,
                fixture.original.identity.id,
            ),
            find_catalogue_source_item_json_v1(
                &config,
                fixture.scope,
                fixture.source,
                &fixture.identifier,
            ),
        ] {
            assert!(matches!(
                result,
                Err(NativeCatalogueError::Native(
                    NativeContentError::InvalidContext
                ))
            ));
        }
    });
    assert!(!missing.exists());
    fixture.acknowledged_close_is_observable();
}
