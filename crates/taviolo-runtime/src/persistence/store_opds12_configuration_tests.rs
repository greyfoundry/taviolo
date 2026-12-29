//! Accepted normal configuration commands retain their original result after reply loss.
use super::*;
use crate::{
    adapters::sources::opds::{Opds12Bounds, Opds12Limits},
    persistence::{
        acquisitions::{
            DiscoverySourceIdentifier, DiscoverySourceNamespace, Opds12SourceConfigurationInput,
            SourceUri,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
    },
};
use std::{
    future::{Future, poll_fn},
    task::Poll,
    time::Duration,
};

#[test]
fn admitted_opds12_configuration_survives_abandoned_reply_and_recovers_original_before_later_heads()
{
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-xml-reply").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let input = |name: &str| Opds12SourceConfigurationInput {
        document: SourceUri::from_owned(format!("https://owned.example.test/{name}.xml")).unwrap(),
        limits: Opds12Limits::new(Opds12Bounds {
            bytes: 65536,
            entries: 64,
            depth: 16,
            text: 4096,
            links: 32,
            events: 8192,
            attributes: 32,
            namespaces: 256,
        })
        .unwrap(),
    };
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let source = c
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoverySourceNamespace::parse("owned-xml-reply-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("owned-xml-reply-source").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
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
                panic!("owned XML queue fixture did not reach its gate");
            }
            let mut request = Box::pin(c.revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("original"),
            ));
            let readiness = poll_fn(|context| Poll::Ready(request.as_mut().poll(context))).await;
            drop(request);
            release.send(()).unwrap();
            assert!(matches!(readiness, Poll::Pending));
            // The FIFO metadata query follows the accepted command with its receiver dropped.
            let original = c
                .inspect_opds12_source_configuration_head(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(original.reference.revision.get(), 1);
            c.revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                1,
                input("future"),
            )
            .await
            .unwrap();
            let retry = c
                .revise_opds12_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    input("original"),
                )
                .await
                .unwrap();
            assert!(retry.replayed);
            assert_eq!(retry.configuration.reference, original.reference);
            assert_eq!(retry.configuration.recorded_at, original.recorded_at);
            assert!(!retry.configuration.current);
            let resolved = c
                .resolve_opds12_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    original.reference,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                resolved.document.expose_secret(),
                input("original").document.expose_secret()
            );
            owner.shutdown().await.unwrap();
        });
}
