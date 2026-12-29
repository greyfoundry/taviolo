#[path = "opds12_source_configuration/contracts.rs"]
mod contracts;
#[path = "opds12_source_configuration/identity.rs"]
mod identity;
#[path = "opds12_source_configuration/metadata.rs"]
mod metadata;
#[path = "opds12_source_configuration/native.rs"]
mod native;
#[path = "opds12_source_configuration/recovery.rs"]
mod recovery;
use std::num::NonZeroU16;
use taviolo_core::security::Action;
use taviolo_runtime::{
    adapters::sources::opds::{Opds12Bounds, Opds12Limits},
    persistence::{
        acquisitions::{
            DiscoverySourceIdentifier, DiscoverySourceNamespace, Opds12SourceConfigurationInput,
            SourceUri,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn limits() -> Opds12Limits {
    Opds12Limits::new(Opds12Bounds {
        bytes: 65536,
        entries: 64,
        depth: 16,
        text: 4096,
        links: 32,
        events: 8192,
        attributes: 32,
        namespaces: 256,
    })
    .unwrap()
}
fn input(name: &str, limits: Opds12Limits) -> Opds12SourceConfigurationInput {
    Opds12SourceConfigurationInput {
        document: SourceUri::from_owned(format!(
            "https://catalogue.example.test/owned.json?private-{name}"
        ))
        .unwrap(),
        limits,
    }
}

#[test]
fn original_opds12_input_and_all_eight_bounds_survive_later_heads_and_cold_reopen() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-opds-input").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let (source, first, second) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-catalogue-account").unwrap(),
                &DiscoverySourceIdentifier::parse("stable-catalogue").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let first = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("original", limits()),
            )
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.configuration.reference.revision.get(), 1);
        let future = Opds12Limits::new(Opds12Bounds {
            bytes: 131072,
            entries: 128,
            depth: 32,
            text: 8192,
            links: 64,
            events: 16384,
            attributes: 32,
            namespaces: 256,
        })
        .unwrap();
        let second = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                1,
                input("future", future),
            )
            .await
            .unwrap();
        assert_eq!(second.configuration.reference.revision.get(), 2);
        assert_eq!(second.configuration.limits, future);
        let retry = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("original", limits()),
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.configuration.reference, first.configuration.reference);
        assert!(!retry.configuration.current);
        owner.shutdown().await.unwrap();
        (source, first, second)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let old = c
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
            old.document.expose_secret(),
            "https://catalogue.example.test/owned.json?private-original"
        );
        assert_eq!(old.configuration.limits, limits());
        assert!(!old.configuration.current);
        let head = c
            .inspect_opds12_source_configuration_head(scope.principal, scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(head.reference, second.configuration.reference);
        assert_eq!(
            head.limits,
            Opds12Limits::new(Opds12Bounds {
                bytes: 131072,
                entries: 128,
                depth: 32,
                text: 8192,
                links: 64,
                events: 16384,
                attributes: 32,
                namespaces: 256
            })
            .unwrap()
        );
        assert!(head.current);
        let diagnostic = format!("{old:?} {:?}", input("original", limits()));
        assert!(
            !diagnostic.contains("private-original")
                && !diagnostic.contains("catalogue.example.test")
        );
        owner.shutdown().await.unwrap();
    });
}

fn fixture_at(
    root: &std::path::Path,
) -> (
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    StoreOwner,
    taviolo_runtime::persistence::acquisitions::DiscoverySourceId,
) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("owned-opds-config").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(8).unwrap()).unwrap();
    let source = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        c.register_discovery_source(
            scope.principal,
            scope.library,
            true,
            &DiscoverySourceNamespace::parse("owned-catalogue-account").unwrap(),
            &DiscoverySourceIdentifier::parse("stable-native-catalogue").unwrap(),
        )
        .await
        .unwrap()
        .source
        .id
    });
    (scope, owner, source)
}
fn fixture() -> (
    tempfile::TempDir,
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    StoreOwner,
    taviolo_runtime::persistence::acquisitions::DiscoverySourceId,
) {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, source) = fixture_at(root.path());
    (root, scope, owner, source)
}

fn configured(name: &str, bytes: u32) -> Opds12SourceConfigurationInput {
    input(
        name,
        Opds12Limits::new(Opds12Bounds {
            bytes,
            entries: 64,
            depth: 16,
            text: 4096,
            links: 32,
            events: 8192,
            attributes: 32,
            namespaces: 256,
        })
        .unwrap(),
    )
}
