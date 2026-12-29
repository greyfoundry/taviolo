use std::num::NonZeroU16;
use taviolo_core::security::Action;
use taviolo_runtime::{
    adapters::sources::opds::{
        OpdsIdentity, OpdsLimits, OpdsNavigationState, OpdsPublicationState,
    },
    persistence::{
        acquisitions::{
            AcquisitionError, DiscoverySourceIdentifier, DiscoverySourceNamespace,
            Opds2CatalogInput, Opds2CatalogOrigin, Opds2SourceConfigurationInput, SourceUri,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
        store::{RequestError, StoreOwner},
    },
};
#[path = "opds_catalog_custody/contracts.rs"]
mod contracts;
#[path = "opds_catalog_custody/identity.rs"]
mod identity;
#[path = "opds_catalog_custody/metadata.rs"]
mod metadata;
#[path = "opds_catalog_custody/native.rs"]
mod native;
#[path = "opds_catalog_custody/recovery.rs"]
mod recovery;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
fn limits() -> OpdsLimits {
    OpdsLimits::new(4 * 1024 * 1024, 256, 64, 65536, 64, 65536).unwrap()
}
fn document() -> SourceUri {
    SourceUri::from_owned("https://owned.example.test/actual/catalog.json?private-base".into())
        .unwrap()
}
fn original_bytes() -> Vec<u8> {
    let value = serde_json::json!({
        "metadata": {"title": "owned full catalog"},
        "links": [{"rel": "self", "href": "untrusted-self.json"}, {"rel": "next", "href": "{?page}", "templated": true}],
        "publications": [
            {"metadata": {"title": "owned one", "identifier": "urn:owned:one", "published": "2026-12-01", "extension": "x".repeat(40000)},
             "links": [{"href": "../one.epub", "rel": "http://opds-spec.org/acquisition/open-access", "type": "application/epub+zip", "properties": {"numberOfItems": 0}, "size": 123}]},
            {"metadata": {"title": "retained missing identifier"}, "links": []}
        ],
        "groups": [{"metadata": {"title": "separate collection"}, "publications": [
            {"metadata": {"title": "group one", "identifier": "urn:owned:one"}, "links": [{"href": "../interact", "rel": "http://opds-spec.org/acquisition/borrow"}]}
        ], "extension": {"unaltered": [1, null, true]}}],
        "extension": {"full": "retained-private-marker"}
    });
    format!(" \n{}\n\t", serde_json::to_string(&value).unwrap()).into_bytes()
}
fn empty_bytes() -> Vec<u8> {
    br#"{"metadata":{"title":"owned catalog"},"links":[{"rel":"self","href":"ignored-self.json"}],"publications":[]}"#.to_vec()
}
fn padded_bytes(size: usize) -> Vec<u8> {
    let mut bytes = empty_bytes();
    assert!(size >= bytes.len());
    bytes.resize(size, b' ');
    bytes
}
fn input(
    configuration: taviolo_runtime::persistence::acquisitions::Opds2SourceConfigurationRef,
    bytes: Vec<u8>,
) -> Opds2CatalogInput {
    Opds2CatalogInput::new(configuration, document(), bytes).unwrap()
}
fn fixture_at(
    root: &std::path::Path,
) -> (
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    StoreOwner,
    taviolo_runtime::persistence::acquisitions::Opds2SourceConfigurationRef,
) {
    let scope = provision_local_scope(
        root,
        &ProvisioningKey::parse("owned-catalog-custody").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(8).unwrap()).unwrap();
    let configuration = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-opds-account").unwrap(),
                &DiscoverySourceIdentifier::parse("stable-owned-catalog").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        c.revise_opds2_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            0,
            Opds2SourceConfigurationInput {
                document: document(),
                limits: limits(),
            },
        )
        .await
        .unwrap()
        .configuration
        .reference
    });
    (scope, owner, configuration)
}
fn fixture() -> (
    tempfile::TempDir,
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    StoreOwner,
    taviolo_runtime::persistence::acquisitions::Opds2SourceConfigurationRef,
) {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, configuration) = fixture_at(root.path());
    (root, scope, owner, configuration)
}

#[test]
fn complete_supplied_catalog_bytes_groups_and_navigation_survive_later_heads_and_cold_reopen() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-catalog-custody").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let bytes = original_bytes();
    assert!(bytes.len() > 32768);
    let (source, configuration, first, later) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-opds-account").unwrap(),
                &DiscoverySourceIdentifier::parse("stable-owned-catalog").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let configuration = c
            .revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                Opds2SourceConfigurationInput {
                    document: document(),
                    limits: limits(),
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let input = || Opds2CatalogInput::new(configuration, document(), bytes.clone()).unwrap();
        let first = c
            .record_supplied_opds2_catalog(scope.principal, scope.library, true, 0, input())
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.catalog.reference.revision.get(), 1);
        assert_eq!(first.catalog.configuration, configuration);
        assert_eq!(first.catalog.origin, Opds2CatalogOrigin::Supplied);
        assert_eq!(first.catalog.byte_count as usize, bytes.len());
        assert_eq!(
            (
                first.catalog.root_publications,
                first.catalog.publications,
                first.catalog.groups
            ),
            (2, 3, 1)
        );
        assert_eq!(
            first.catalog.continuation,
            OpdsNavigationState::RequiresResolution
        );
        c.revise_opds2_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            1,
            Opds2SourceConfigurationInput {
                document: SourceUri::from_owned("https://owned.example.test/future".into())
                    .unwrap(),
                limits: OpdsLimits::new(128, 1, 4, 64, 1, 32).unwrap(),
            },
        )
        .await
        .unwrap();
        let later = c.record_supplied_opds2_catalog(scope.principal, scope.library, true, 1,
            Opds2CatalogInput::new(configuration, document(), b"{\"metadata\":{\"title\":\"later\"},\"links\":[{\"rel\":\"self\",\"href\":\"later.json\"}],\"publications\":[]}".to_vec()).unwrap()).await.unwrap();
        let retry = c
            .record_supplied_opds2_catalog(scope.principal, scope.library, true, 0, input())
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.catalog.reference, first.catalog.reference);
        assert_eq!(retry.catalog.recorded_at, first.catalog.recorded_at);
        assert!(!retry.catalog.current);
        let mut changed = bytes.clone();
        changed.push(b' ');
        assert!(matches!(
            c.record_supplied_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                0,
                Opds2CatalogInput::new(configuration, document(), changed).unwrap()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::Opds2CatalogConflict
            ))
        ));
        owner.shutdown().await.unwrap();
        (source, configuration, first, later)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let retained = c
            .resolve_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                first.catalog.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.private_bytes(), bytes);
        assert_eq!(
            retained.document().expose_secret(),
            document().expose_secret()
        );
        assert_eq!(retained.record.configuration, configuration);
        assert!(!retained.record.current);
        let catalog = retained.catalog();
        assert_eq!(catalog.publications().len(), 2);
        assert_eq!(catalog.groups().len(), 1);
        assert_eq!(catalog.groups()[0].publications().len(), 1);
        assert!(matches!(
            catalog.publications()[0].identity(),
            OpdsIdentity::Explicit(_)
        ));
        assert_eq!(catalog.publications()[1].identity(), &OpdsIdentity::Missing);
        assert!(matches!(
            catalog.publications()[0].publication().state(),
            OpdsPublicationState::DateOnly(_)
        ));
        assert_eq!(
            catalog.continuation_state(),
            OpdsNavigationState::RequiresResolution
        );
        assert_eq!(
            catalog.private_record()["extension"]["full"],
            "retained-private-marker"
        );
        assert_eq!(
            catalog.publications()[0].links()[0]
                .address()
                .unwrap()
                .expose_address(),
            "https://owned.example.test/one.epub"
        );
        let head = c
            .inspect_opds2_catalog_head(scope.principal, scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(head.reference, later.catalog.reference);
        assert!(head.current);
        let retry = c
            .record_supplied_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                0,
                Opds2CatalogInput::new(configuration, document(), bytes.clone()).unwrap(),
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        let diagnostics = format!(
            "{retained:?} {:?}",
            Opds2CatalogInput::new(configuration, document(), bytes.clone()).unwrap()
        );
        assert!(
            !diagnostics.contains("retained-private-marker")
                && !diagnostics.contains("private-base")
        );
        assert!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                std::num::NonZeroU8::new(8).unwrap()
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        owner.shutdown().await.unwrap();
    });
}
