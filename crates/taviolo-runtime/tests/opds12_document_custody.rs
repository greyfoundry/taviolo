#[path = "opds12_document_custody/contracts.rs"]
mod contracts;
#[path = "opds12_document_custody/identity.rs"]
mod identity;
#[path = "opds12_document_custody/metadata.rs"]
mod metadata;
#[path = "opds12_document_custody/native.rs"]
mod native;
#[path = "opds12_document_custody/recovery.rs"]
mod recovery;
use std::num::{NonZeroU8, NonZeroU16};
use taviolo_core::security::Action;
use taviolo_runtime::{
    adapters::sources::opds::{
        Opds12Bounds, Opds12DocumentKind, Opds12EntryKind, Opds12Limits, OpdsIdentity,
        OpdsNavigationState, OpdsPublicationState,
    },
    persistence::{
        acquisitions::{
            AcquisitionError, DiscoverySourceIdentifier, DiscoverySourceNamespace,
            Opds12DocumentInput, Opds12DocumentOrigin, Opds12SourceConfigurationInput,
            Opds12SourceConfigurationRef, SourceUri,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
        store::{RequestError, StoreOwner},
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
        bytes: 4194304,
        entries: 256,
        depth: 64,
        text: 65536,
        links: 64,
        events: 65536,
        attributes: 128,
        namespaces: 1024,
    })
    .unwrap()
}
fn document() -> SourceUri {
    SourceUri::from_owned("https://owned.example.test/actual/catalog.xml?private-base".into())
        .unwrap()
}
fn original_bytes() -> Vec<u8> {
    format!(r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom" xmlns:x="urn:owned:extension" xml:base="editions/">
    <link rel="self" href="https://untrusted-self.test/fake.xml"/><link rel="next" href="next.xml?private=next"/>
    <entry xml:base="media/"><id>URN:Owned:one</id><published>2026-12-01</published><x:extension>{}</x:extension>
    <link href="../one.epub" rel="http://opds-spec.org/acquisition/open-access" type="application/epub+zip" length="123"/></entry>
    <entry><title>retained missing identifier</title><link rel="subsection" href="shelf.xml"/></entry>
    <x:private>retained-private-marker</x:private></feed>"#, "x".repeat(40000)).into_bytes()
}
fn empty_bytes() -> Vec<u8> {
    br#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Owned empty observation</title></feed>"#
        .to_vec()
}
fn padded_bytes(size: usize) -> Vec<u8> {
    let mut bytes = empty_bytes();
    assert!(size >= bytes.len());
    let mut remaining = size - bytes.len();
    while remaining >= 7 {
        let content = (remaining - 7).min(60000);
        bytes.extend_from_slice(b"<!--");
        bytes.extend(std::iter::repeat_n(b'x', content));
        bytes.extend_from_slice(b"-->");
        remaining -= content + 7;
    }
    bytes.extend(std::iter::repeat_n(b' ', remaining));
    assert_eq!(bytes.len(), size);
    bytes
}
fn input(configuration: Opds12SourceConfigurationRef, bytes: Vec<u8>) -> Opds12DocumentInput {
    Opds12DocumentInput::new(configuration, document(), bytes).unwrap()
}
fn fixture_at(
    root: &std::path::Path,
) -> (
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    StoreOwner,
    Opds12SourceConfigurationRef,
) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("owned-xml-custody").unwrap()).unwrap();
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
                &DiscoverySourceNamespace::parse("owned-xml-account").unwrap(),
                &DiscoverySourceIdentifier::parse("stable-owned-xml").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        c.revise_opds12_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            0,
            Opds12SourceConfigurationInput {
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
    Opds12SourceConfigurationRef,
) {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, configuration) = fixture_at(root.path());
    (root, scope, owner, configuration)
}
#[test]
fn whole_original_xml_and_ancestor_context_survive_later_heads_and_cold_reopen_without_capture() {
    let (root, scope, owner, configuration) = fixture();
    let bytes = original_bytes();
    assert!(bytes.len() > 32768);
    let (first, later) = block_on(async {
        let c = owner.client();
        let first = c
            .record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                0,
                input(configuration, bytes.clone()),
            )
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.document.reference.revision.get(), 1);
        assert_eq!(first.document.configuration, configuration);
        assert_eq!(first.document.origin, Opds12DocumentOrigin::Supplied);
        assert_eq!(first.document.byte_count as usize, bytes.len());
        assert_eq!(first.document.kind, Opds12DocumentKind::MixedFeed);
        assert_eq!(first.document.entries, 2);
        assert_eq!(first.document.continuation, OpdsNavigationState::Resolved);
        c.revise_opds12_source_configuration(
            scope.principal,
            scope.library,
            true,
            configuration.source,
            1,
            Opds12SourceConfigurationInput {
                document: SourceUri::from_owned("https://owned.example.test/future.xml".into())
                    .unwrap(),
                limits: Opds12Limits::new(Opds12Bounds {
                    bytes: 128,
                    entries: 1,
                    depth: 4,
                    text: 64,
                    links: 1,
                    events: 32,
                    attributes: 4,
                    namespaces: 1,
                })
                .unwrap(),
            },
        )
        .await
        .unwrap();
        let later = c
            .record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                1,
                input(configuration, empty_bytes()),
            )
            .await
            .unwrap();
        let retry = c
            .record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                0,
                input(configuration, bytes.clone()),
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.document.reference, first.document.reference);
        assert_eq!(retry.document.recorded_at, first.document.recorded_at);
        assert!(!retry.document.current);
        owner.shutdown().await.unwrap();
        (first, later)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let retained = c
            .resolve_opds12_document(
                scope.principal,
                scope.library,
                true,
                first.document.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.private_bytes(), bytes);
        assert_eq!(
            retained.document().expose_secret(),
            document().expose_secret()
        );
        assert!(!retained.record.current);
        let observed = retained.observation();
        assert_eq!(observed.private_source(), bytes);
        assert_eq!(observed.kind(), Opds12DocumentKind::MixedFeed);
        assert_eq!(observed.entries().len(), 2);
        assert_eq!(observed.entries()[0].kind(), Opds12EntryKind::Acquisition);
        assert_eq!(observed.entries()[1].identity(), &OpdsIdentity::Missing);
        assert!(matches!(
            observed.entries()[0].identity(),
            OpdsIdentity::Explicit(_)
        ));
        assert!(matches!(
            observed.entries()[0].publication().state(),
            OpdsPublicationState::DateOnly(_)
        ));
        assert_eq!(
            observed.entries()[0].links()[0]
                .address()
                .unwrap()
                .expose_address(),
            "https://owned.example.test/actual/editions/one.epub"
        );
        assert_eq!(
            observed.continuation().unwrap().expose_address(),
            "https://owned.example.test/actual/editions/next.xml?private=next"
        );
        assert!(
            observed.entries()[0]
                .private_record()
                .expose_xml()
                .windows(40000)
                .any(|v| v.iter().all(|b| *b == b'x'))
        );
        let head = c
            .inspect_opds12_document_head(
                scope.principal,
                scope.library,
                true,
                configuration.source,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(head.reference, later.document.reference);
        assert!(head.current);
        let diagnostics = format!("{retained:?} {:?}", input(configuration, bytes.clone()));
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
                NonZeroU8::new(8).unwrap()
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn standalone_navigation_acquisition_mixed_and_empty_documents_keep_distinct_native_metadata() {
    let (_root, scope, owner, configuration) = fixture();
    block_on(async {
        let c = owner.client();
        let cases = [
            (
                include_bytes!("opds12_fixtures/entry.xml").to_vec(),
                Opds12DocumentKind::StandaloneEntry,
                1,
            ),
            (
                include_bytes!("opds12_fixtures/navigation.xml").to_vec(),
                Opds12DocumentKind::NavigationFeed,
                2,
            ),
            (
                include_bytes!("opds12_fixtures/acquisition.xml").to_vec(),
                Opds12DocumentKind::AcquisitionFeed,
                2,
            ),
            (original_bytes(), Opds12DocumentKind::MixedFeed, 2),
            (empty_bytes(), Opds12DocumentKind::UnclassifiedFeed, 0),
        ];
        for (i, (bytes, kind, entries)) in cases.into_iter().enumerate() {
            let saved = c
                .record_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    i as u64,
                    input(configuration, bytes.clone()),
                )
                .await
                .unwrap();
            assert_eq!(
                (saved.document.kind, saved.document.entries),
                (kind, entries)
            );
            let resolved = c
                .resolve_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    saved.document.reference,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resolved.private_bytes(), bytes);
            assert_eq!(resolved.observation().private_source(), bytes);
            assert_eq!(resolved.observation().kind(), kind);
            assert_eq!(
                c.inspect_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    saved.document.reference
                )
                .await
                .unwrap(),
                Some(saved.document)
            );
        }
        owner.shutdown().await.unwrap();
    });
}
