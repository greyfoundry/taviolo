use super::*;
use std::num::NonZeroU64;
use taviolo_runtime::persistence::acquisitions::{Opds12DocumentRef, Opds12SourceConfigurationRef};

#[test]
fn every_pinned_parser_ceiling_is_enforced_without_defaulting_to_a_later_configuration() {
    let (_root, scope, owner, configuration) = fixture();
    let bytes = original_bytes();
    let ceilings = (0..8)
        .map(|i| {
            let mut b = limits().bounds();
            match i {
                0 => b.bytes = (bytes.len() - 1) as u32,
                1 => b.entries = 1,
                2 => b.depth = 2,
                3 => b.text = 39999,
                4 => b.links = 1,
                5 => b.events = 1,
                6 => b.attributes = 1,
                _ => b.namespaces = 1,
            };
            Opds12Limits::new(b).unwrap()
        })
        .collect::<Vec<_>>();
    block_on(async {
        let c = owner.client();
        for (i, limits) in ceilings.into_iter().enumerate() {
            let tight = c
                .revise_opds12_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    configuration.source,
                    (i + 1) as u64,
                    Opds12SourceConfigurationInput {
                        document: document(),
                        limits,
                    },
                )
                .await
                .unwrap()
                .configuration
                .reference;
            assert_eq!(
                c.record_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    0,
                    input(tight, bytes.clone())
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidOpds12Document),
                "ceiling {i}"
            );
            assert!(
                c.inspect_opds12_document_head(
                    scope.principal,
                    scope.library,
                    true,
                    configuration.source
                )
                .await
                .unwrap()
                .is_none()
            );
        }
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
        assert_eq!(first.document.reference.revision.get(), 1);
        assert_eq!(first.document.configuration, configuration);
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn global_byte_and_native_revision_domains_are_checked_before_a_closed_owner_queue() {
    let (_root, scope, owner, configuration) = fixture();
    let c = owner.client();
    block_on(owner.shutdown()).unwrap();
    for bytes in [Vec::new(), vec![b' '; 4194305]] {
        assert_eq!(
            Opds12DocumentInput::new(configuration, document(), bytes).unwrap_err(),
            AcquisitionError::InvalidOpds12Document
        );
    }
    let invalid = Opds12SourceConfigurationRef {
        source: configuration.source,
        revision: NonZeroU64::new(u64::MAX).unwrap(),
    };
    assert_eq!(
        Opds12DocumentInput::new(invalid, document(), empty_bytes()).unwrap_err(),
        AcquisitionError::InvalidOpds12Document
    );
    block_on(async {
        for revision in [i64::MAX as u64, u64::MAX] {
            assert_eq!(
                c.record_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    revision,
                    input(configuration, empty_bytes())
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidOpds12Document)
            );
        }
        let invalid = Opds12DocumentRef {
            source: configuration.source,
            revision: NonZeroU64::new(u64::MAX).unwrap(),
        };
        assert_eq!(
            c.inspect_opds12_document(scope.principal, scope.library, true, invalid)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds12Document)
        );
        assert_eq!(
            c.resolve_opds12_document(scope.principal, scope.library, true, invalid)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds12Document)
        );
        assert_eq!(
            c.record_supplied_opds12_document(
                scope.principal,
                scope.library,
                false,
                0,
                input(configuration, empty_bytes())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
    });
}
#[test]
fn exact_full_input_retries_refuse_changed_configuration_base_or_last_original_byte() {
    let (_root, scope, owner, configuration) = fixture();
    let bytes = padded_bytes(8193);
    block_on(async {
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
        let future = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                configuration.source,
                1,
                Opds12SourceConfigurationInput {
                    document: document(),
                    limits: limits(),
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let mut changed = bytes.clone();
        *changed.last_mut().unwrap() = b'\n';
        for different in [
            input(configuration, changed),
            input(future, bytes.clone()),
            Opds12DocumentInput::new(
                configuration,
                SourceUri::from_owned("https://owned.example.test/other/base".into()).unwrap(),
                bytes.clone(),
            )
            .unwrap(),
        ] {
            assert_eq!(
                c.record_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    0,
                    different
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::Opds12DocumentConflict)
            );
        }
        assert_eq!(
            c.record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                9,
                input(configuration, bytes.clone())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12DocumentConflict)
        );
        let replay = c
            .record_supplied_opds12_document(
                scope.principal,
                scope.library,
                true,
                0,
                input(configuration, bytes.clone()),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.document, first.document);
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn all_original_bytes_at_part_boundaries_and_the_four_mib_ceiling_survive_native_reconstruction() {
    let (root, scope, owner, configuration) = fixture();
    let mut references = Vec::new();
    block_on(async {
        let c = owner.client();
        for (expected, size) in [4095, 4096, 4097, 4194304].into_iter().enumerate() {
            let bytes = padded_bytes(size);
            let saved = c
                .record_supplied_opds12_document(
                    scope.principal,
                    scope.library,
                    true,
                    expected as u64,
                    input(configuration, bytes.clone()),
                )
                .await
                .unwrap();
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
            assert_eq!(resolved.record.byte_count as usize, size);
            references.push((saved.document.reference, size));
        }
        owner.shutdown().await.unwrap();
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        for (reference, size) in references {
            let resolved = c
                .resolve_opds12_document(scope.principal, scope.library, true, reference)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resolved.private_bytes(), padded_bytes(size));
        }
        owner.shutdown().await.unwrap();
    });
    let snapshot = super::native::counts(root.path());
    assert_eq!(snapshot.0[0..4], [4, 1028, 4, 1]);
    assert_eq!(snapshot.0[4..], [0, 0, 0, 0, 0]);
}
