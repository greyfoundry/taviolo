use super::*;
use crate::{
    adapters::sources::opds::OpdsLimits,
    persistence::{
        acquisitions::{
            AcquisitionError, DiscoverySourceIdentifier, DiscoverySourceNamespace,
            Opds2SourceConfigurationInput, SourceUri,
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
fn accepted_opds2_configuration_survives_abandoned_reply_and_recovers_original_input_after_later_head_and_reopen()
 {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("opds2-config-reply").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let input = |version: &str| Opds2SourceConfigurationInput {
        document: SourceUri::from_owned(format!("https://owned.example.test/{version}")).unwrap(),
        limits: OpdsLimits::new(65536, 64, 16, 4096, 32, 8192).unwrap(),
    };
    let (source, original) = rt.block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("reply-opds2-account").unwrap(),
                &DiscoverySourceIdentifier::parse("reply-opds2-source").unwrap(),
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
            panic!("owned opds2 configuration queue gate deadline");
        }
        let mut pending = Box::pin(c.revise_opds2_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            0,
            input("original"),
        ));
        let readiness = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
        drop(pending);
        release.send(()).unwrap();
        assert!(matches!(readiness, Poll::Pending));
        let original = c
            .inspect_opds2_source_configuration_head(scope.principal, scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.reference.revision.get(), 1);
        c.revise_opds2_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            1,
            input("later"),
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        (source, original)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    rt.block_on(async {
        let c = owner.client();
        let replay = c
            .revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("original"),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.configuration.reference, original.reference);
        assert_eq!(replay.configuration.recorded_at, original.recorded_at);
        assert!(!replay.configuration.current);
        let resolved = c
            .resolve_opds2_source_configuration(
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
        assert_eq!(resolved.configuration, replay.configuration);
        owner.shutdown().await.unwrap();
    });
}
