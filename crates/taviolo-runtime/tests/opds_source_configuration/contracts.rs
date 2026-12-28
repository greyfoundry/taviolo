use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{AcquisitionError, Opds2SourceConfigurationRef},
    store::RequestError,
};

#[test]
fn changing_any_of_six_bounds_or_original_uri_conflicts_without_replacing_history() {
    let (_root, scope, owner, source) = fixture();
    block_on(async {
        let c = owner.client();
        let first = c
            .revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("same", limits()),
            )
            .await
            .unwrap();
        for changed in [
            OpdsLimits::new(65537, 64, 16, 4096, 32, 8192).unwrap(),
            OpdsLimits::new(65536, 65, 16, 4096, 32, 8192).unwrap(),
            OpdsLimits::new(65536, 64, 17, 4096, 32, 8192).unwrap(),
            OpdsLimits::new(65536, 64, 16, 4097, 32, 8192).unwrap(),
            OpdsLimits::new(65536, 64, 16, 4096, 33, 8192).unwrap(),
            OpdsLimits::new(65536, 64, 16, 4096, 32, 8193).unwrap(),
        ] {
            assert_eq!(
                c.revise_opds2_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    input("same", changed)
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::SourceConfigurationConflict)
            );
        }
        assert_eq!(
            c.revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("different", limits())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceConfigurationConflict)
        );
        assert_eq!(
            c.revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                2,
                input("skipped", limits())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceConfigurationConflict)
        );
        let head = c
            .inspect_opds2_source_configuration_head(scope.principal, scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(head, first.configuration);
        let retry = c
            .revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("same", limits()),
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.configuration, first.configuration);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn smallest_and_largest_parser_bounds_round_trip_without_clamping_to_feed_limits() {
    let (_root, scope, owner, source) = fixture();
    block_on(async {
        let c = owner.client();
        for (expected, limits) in [
            (0, OpdsLimits::new(1, 1, 1, 1, 1, 1).unwrap()),
            (
                1,
                OpdsLimits::new(4194304, 256, 64, 65536, 64, 65536).unwrap(),
            ),
        ] {
            let saved = c
                .revise_opds2_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    expected,
                    input("bounds", limits),
                )
                .await
                .unwrap();
            let resolved = c
                .resolve_opds2_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    saved.configuration.reference,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resolved.configuration.limits, limits);
            assert_eq!(
                resolved.document.expose_secret(),
                input("bounds", limits).document.expose_secret()
            );
        }
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn typed_opds2_and_feed_heads_coexist_without_silently_retargeting_each_other() {
    use taviolo_runtime::{
        adapters::sources::feeds::FeedLimits,
        persistence::acquisitions::FeedSourceConfigurationInput,
    };
    let (_root, scope, owner, source) = fixture();
    block_on(async {
        let c = owner.client();
        let feed = || FeedSourceConfigurationInput {
            document: SourceUri::from_owned("https://feed.example.test/original.xml".into())
                .unwrap(),
            limits: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
        };
        let original_feed = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                feed(),
            )
            .await
            .unwrap();
        let original_opds = c
            .revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("original", limits()),
            )
            .await
            .unwrap();
        c.revise_opds2_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            1,
            input("future", limits()),
        )
        .await
        .unwrap();
        let feed_head = c
            .inspect_feed_source_configuration_head(scope.principal, scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(feed_head, original_feed.configuration);
        let resolved = c
            .resolve_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                original_feed.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.document.expose_secret(),
            feed().document.expose_secret()
        );
        let opds = c
            .resolve_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                original_opds.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            opds.document.expose_secret(),
            input("original", limits()).document.expose_secret()
        );
        assert!(!opds.configuration.current);
        assert!(
            c.revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                feed()
            )
            .await
            .unwrap()
            .replayed
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn invalid_native_revisions_and_current_operator_denial_fail_before_a_closed_queue() {
    use std::num::NonZeroU64;
    let (_root, scope, owner, source) = fixture();
    let c = owner.client();
    block_on(owner.shutdown()).unwrap();
    block_on(async {
        for revision in [i64::MAX as u64, u64::MAX] {
            assert_eq!(
                c.revise_opds2_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    revision,
                    input("invalid", limits())
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidSourceConfiguration)
            );
        }
        let invalid = Opds2SourceConfigurationRef {
            source,
            revision: NonZeroU64::new(u64::MAX).unwrap(),
        };
        assert_eq!(
            c.inspect_opds2_source_configuration(scope.principal, scope.library, true, invalid)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidSourceConfiguration)
        );
        assert_eq!(
            c.resolve_opds2_source_configuration(scope.principal, scope.library, true, invalid)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidSourceConfiguration)
        );
        assert_eq!(
            c.revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                false,
                source,
                0,
                input("denied", limits())
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
    });
}
