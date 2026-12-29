use super::*;
use crate::{
    adapters::sources::opds::Opds12Limits,
    persistence::{
        acquisitions::{
            AcquisitionError, DiscoverySourceIdentifier, DiscoverySourceNamespace,
            Opds12DocumentInput, Opds12SourceConfigurationInput, SourceUri,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
    },
};
use std::{
    future::{Future, poll_fn},
    task::Poll,
    time::Duration,
};
use taviolo_core::security::Action;

#[test]
fn accepted_complete_document_survives_abandoned_reply_and_original_retry_after_later_head_and_reopen()
 {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("document-lost-reply").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let bytes =
        br#"<feed xmlns="http://www.w3.org/2005/Atom"><title>owned original</title></feed>"#
            .to_vec();
    let input = |configuration, version: u8| {
        let mut bytes = bytes.clone();
        bytes.resize(8193 + usize::from(version), b' ');
        Opds12DocumentInput::new(
            configuration,
            SourceUri::from_owned("https://owned.example.test/document.xml".into()).unwrap(),
            bytes,
        )
        .unwrap()
    };
    let (configuration, original) = rt.block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("lost-reply-document").unwrap(),
                &DiscoverySourceIdentifier::parse("owned-original").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let configuration = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                Opds12SourceConfigurationInput {
                    document: SourceUri::from_owned(
                        "https://owned.example.test/document.xml".into(),
                    )
                    .unwrap(),
                    limits: Opds12Limits::new(crate::adapters::sources::opds::Opds12Bounds {
                        bytes: 65536,
                        entries: 64,
                        depth: 16,
                        text: 16384,
                        links: 32,
                        events: 8192,
                        attributes: 32,
                        namespaces: 256,
                    })
                    .unwrap(),
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let (entered, entry) = std::sync::mpsc::channel();
        let (release, resume) = std::sync::mpsc::channel();
        c.enqueue::<AcquisitionError>(Command::NativeProbe(NativeProbe {
            entered,
            release: resume,
            mode: ProbeMode::Close,
        }))
        .unwrap();
        if entry.recv_timeout(Duration::from_secs(20)).is_err() {
            let _ = release.send(());
            panic!("owned document queue gate deadline");
        }
        let mut pending = Box::pin(c.record_supplied_opds12_document(
            scope.principal,
            scope.library,
            true,
            0,
            input(configuration, 0),
        ));
        let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
        drop(pending);
        release.send(()).unwrap();
        assert!(matches!(readiness, Poll::Pending));
        let original = c
            .inspect_opds12_document_head(scope.principal, scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.reference.revision.get(), 1);
        c.record_supplied_opds12_document(
            scope.principal,
            scope.library,
            true,
            1,
            input(configuration, 1),
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        (configuration, original)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        let replay = c
            .record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                0,
                input(configuration, 0),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert!(!replay.document.current);
        assert_eq!(replay.document.reference, original.reference);
        assert_eq!(replay.document.recorded_at, original.recorded_at);
        let retained = c
            .resolve_opds12_document(scope.principal, scope.library, true, original.reference)
            .await
            .unwrap()
            .unwrap();
        let mut expected = bytes.clone();
        expected.resize(8193, b' ');
        assert_eq!(retained.private_bytes(), expected);
        owner.shutdown().await.unwrap();
    });
}
