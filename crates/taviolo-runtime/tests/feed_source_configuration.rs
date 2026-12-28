use std::num::{NonZeroU8, NonZeroU16};
use taviolo_core::security::Action;
use taviolo_runtime::{
    adapters::sources::feeds::FeedLimits,
    persistence::{
        acquisitions::{
            DiscoverySourceIdentifier, DiscoverySourceNamespace, FeedSourceConfigurationInput,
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
fn input(version: &str, max_bytes: u32) -> FeedSourceConfigurationInput {
    FeedSourceConfigurationInput {
        document: SourceUri::from_owned(format!(
            "https://feed.example.test/input.xml?owned-private-{version}"
        ))
        .unwrap(),
        limits: FeedLimits::new(max_bytes, 64, 16, 4096, 4).unwrap(),
    }
}

#[test]
fn source_configurations_follow_stable_identity_independently_of_mutable_alias_heads() {
    use taviolo_runtime::persistence::acquisitions::{
        DiscoverySourceAliasInput, DiscoverySourceAliasKey,
    };
    let (_root, scope, owner, first) = fixture();
    block_on(async {
        let c = owner.client();
        // Use the original source namespace; both stable IDs remain distinct even with one input.
        let namespace = c
            .inspect_discovery_source(scope.principal, scope.library, true, first)
            .await
            .unwrap()
            .unwrap()
            .namespace;
        let second = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &DiscoverySourceIdentifier::parse("independent-second-feed").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        assert_ne!(first, second);
        let alias = DiscoverySourceAliasKey::parse("mutable-feed-handle").unwrap();
        let old_alias = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: namespace.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(first),
                    observed_at: 1,
                },
            )
            .await
            .unwrap()
            .alias;
        let original = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                first,
                0,
                input("same-input", 65536),
            )
            .await
            .unwrap();
        let independent = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                second,
                0,
                input("same-input", 65536),
            )
            .await
            .unwrap();
        c.revise_discovery_source_alias(
            scope.principal,
            scope.library,
            true,
            DiscoverySourceAliasInput {
                namespace: namespace.clone(),
                alias: alias.clone(),
                expected_revision: 1,
                target: Some(second),
                observed_at: 2,
            },
        )
        .await
        .unwrap();
        c.revise_feed_source_configuration(
            scope.principal,
            scope.library,
            true,
            first,
            1,
            input("first-future", 131072),
        )
        .await
        .unwrap();
        let historical_alias = c
            .inspect_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                old_alias.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(historical_alias.target, Some(first));
        let current_alias = c
            .resolve_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &alias,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current_alias.target, Some(second));
        let old_input = c
            .resolve_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                original.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        let separate_input = c
            .resolve_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                independent.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert!(!old_input.configuration.current);
        assert!(separate_input.configuration.current);
        assert_eq!(separate_input.configuration, independent.configuration);
        assert_eq!(
            old_input.document.expose_secret(),
            separate_input.document.expose_secret()
        );
        assert_eq!(
            c.inspect_feed_source_configuration_head(scope.principal, scope.library, true, second)
                .await
                .unwrap()
                .unwrap(),
            independent.configuration
        );
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn declared_feed_input_and_all_bounds_recover_original_revisions_after_later_heads_and_reopen_without_jobs()
 {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("feed-config-owned").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let (source, original, latest) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-feed-account").unwrap(),
                &DiscoverySourceIdentifier::parse("stable-feed").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        assert!(
            c.inspect_feed_source_configuration_head(scope.principal, scope.library, true, source)
                .await
                .unwrap()
                .is_none()
        );
        let first = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("first", 65536),
            )
            .await
            .unwrap();
        assert!(!first.replayed);
        let reference = first.configuration.reference;
        assert_eq!(reference.source, source);
        assert_eq!(reference.revision.get(), 1);
        let limits = first.configuration.limits;
        assert_eq!(
            (
                limits.max_bytes(),
                limits.max_entries(),
                limits.max_depth(),
                limits.max_text_bytes(),
                limits.max_representations()
            ),
            (65536, 64, 16, 4096, 4)
        );
        let next = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                1,
                input("second", 131072),
            )
            .await
            .unwrap();
        assert!(!next.replayed);
        assert_eq!(next.configuration.reference.revision.get(), 2);
        let old = c
            .resolve_feed_source_configuration(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert!(!old.configuration.current);
        assert_eq!(
            old.document.expose_secret(),
            "https://feed.example.test/input.xml?owned-private-first"
        );
        assert_eq!(old.configuration.limits, limits);
        assert!(!format!("{old:?}").contains("owned-private-first"));
        let retry = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("first", 65536),
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.configuration.reference, reference);
        assert_eq!(
            retry.configuration.recorded_at,
            first.configuration.recorded_at
        );
        assert!(!retry.configuration.current);
        assert!(
            c.list_http_acquisitions(scope.principal, scope.library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
        (source, reference, next.configuration.reference)
    });
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let head = c
            .inspect_feed_source_configuration_head(scope.principal, scope.library, true, source)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(head.reference, latest);
        assert!(head.current);
        let old = c
            .resolve_feed_source_configuration(scope.principal, scope.library, true, original)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            old.document.expose_secret(),
            "https://feed.example.test/input.xml?owned-private-first"
        );
        assert_eq!(old.configuration.limits.max_bytes(), 65536);
        assert!(!old.configuration.current);
    });
    block_on(owner.shutdown()).unwrap();
}

fn fixture_at(
    root: &std::path::Path,
) -> (
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    StoreOwner,
    taviolo_runtime::persistence::acquisitions::DiscoverySourceId,
) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("feed-config-owned").unwrap()).unwrap();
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
            &DiscoverySourceNamespace::parse("owned-feed-account").unwrap(),
            &DiscoverySourceIdentifier::parse("stable-feed").unwrap(),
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

#[test]
fn exact_private_uri_and_each_bound_are_part_of_original_retry_while_stale_predecessors_cannot_append()
 {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let (_root, scope, owner, source) = fixture();
    block_on(async {
        let c = owner.client();
        let saved = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("first", 65536),
            )
            .await
            .unwrap();
        for axis in 0..6 {
            let mut changed = input("first", 65536);
            match axis {
                0 => changed = input("changed", 65536),
                1 => changed.limits = FeedLimits::new(65537, 64, 16, 4096, 4).unwrap(),
                2 => changed.limits = FeedLimits::new(65536, 65, 16, 4096, 4).unwrap(),
                3 => changed.limits = FeedLimits::new(65536, 64, 17, 4096, 4).unwrap(),
                4 => changed.limits = FeedLimits::new(65536, 64, 16, 4097, 4).unwrap(),
                _ => changed.limits = FeedLimits::new(65536, 64, 16, 4096, 5).unwrap(),
            }
            assert_eq!(
                c.revise_feed_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    changed
                )
                .await,
                Err(RequestError::Operation(
                    AcquisitionError::SourceConfigurationConflict
                )),
                "axis {axis}"
            );
        }
        assert_eq!(
            c.revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                2,
                input("missing-predecessor", 65536)
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::SourceConfigurationConflict
            ))
        );
        assert_eq!(
            c.inspect_feed_source_configuration_head(scope.principal, scope.library, true, source)
                .await
                .unwrap(),
            Some(saved.configuration)
        );
    });
    block_on(owner.shutdown()).unwrap();
}
#[test]
fn original_metadata_remains_scoped_and_available_after_key_loss_while_private_input_requires_original_key()
 {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let (root, scope, owner, source) = fixture();
    let first = block_on(owner.client().revise_feed_source_configuration(
        scope.principal,
        scope.library,
        true,
        source,
        0,
        input("first", 65536),
    ))
    .unwrap();
    let second = block_on(owner.client().revise_feed_source_configuration(
        scope.principal,
        scope.library,
        true,
        source,
        1,
        input("second", 131072),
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
            .inspect_feed_source_configuration(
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
            c.inspect_feed_source_configuration_head(scope.principal, scope.library, true, source)
                .await
                .unwrap(),
            Some(second.configuration)
        );
        assert_eq!(
            c.resolve_feed_source_configuration(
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
            c.revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                input("first", 65536)
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        assert_eq!(
            c.inspect_feed_source_configuration(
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
            c.inspect_feed_source_configuration_head(scope.principal, scope.library, true, source)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
    });
    block_on(owner.shutdown()).unwrap();
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn another_normal_owned_scope_cannot_read_or_revise_an_unrelated_source_configuration() {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let (root, scope, owner, source) = fixture();
    let saved = block_on(owner.client().revise_feed_source_configuration(
        scope.principal,
        scope.library,
        true,
        source,
        0,
        input("first", 65536),
    ))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    let other = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("other-config-scope").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(other.principal, other.library, Action::CreateJob)
            .await
            .unwrap();
        assert!(
            c.inspect_feed_source_configuration(
                other.principal,
                other.library,
                true,
                saved.configuration.reference
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.resolve_feed_source_configuration(
                other.principal,
                other.library,
                true,
                saved.configuration.reference
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.revise_feed_source_configuration(
                other.principal,
                other.library,
                true,
                source,
                0,
                input("other", 65536)
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceConflict)
        );
        let original = c
            .resolve_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                saved.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            original.document.expose_secret(),
            "https://feed.example.test/input.xml?owned-private-first"
        );
    });
    block_on(owner.shutdown()).unwrap();
}
#[test]
fn invalid_native_revision_bounds_fail_before_closed_queue_and_private_key_effects() {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::{
        acquisitions::{AcquisitionError, FeedSourceConfigurationRef},
        store::RequestError,
    };
    let (root, scope, owner, source) = fixture();
    let c = owner.client();
    block_on(owner.shutdown()).unwrap();
    block_on(async {
        for expected in [i64::MAX as u64, u64::MAX] {
            assert_eq!(
                c.revise_feed_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    expected,
                    input("first", 65536)
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidSourceConfiguration)
            );
        }
        let reference = FeedSourceConfigurationRef {
            source,
            revision: NonZeroU64::new(i64::MAX as u64 + 1).unwrap(),
        };
        assert_eq!(
            c.inspect_feed_source_configuration(scope.principal, scope.library, true, reference)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidSourceConfiguration)
        );
        assert_eq!(
            c.resolve_feed_source_configuration(scope.principal, scope.library, true, reference)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidSourceConfiguration)
        );
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn smallest_and_largest_existing_adapter_bounds_are_retained_without_clamping_or_another_limit_family()
 {
    let (_root, scope, owner, source) = fixture();
    block_on(async {
        let c = owner.client();
        let mut smallest = input("smallest", 1);
        smallest.limits = FeedLimits::new(1, 1, 1, 1, 1).unwrap();
        let low = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                smallest,
            )
            .await
            .unwrap();
        let mut largest = input("largest", 4 * 1024 * 1024);
        largest.limits = FeedLimits::new(4 * 1024 * 1024, 256, 64, 64 * 1024, 16).unwrap();
        let high = c
            .revise_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                1,
                largest,
            )
            .await
            .unwrap();
        let low = c
            .resolve_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                low.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        let high = c
            .resolve_feed_source_configuration(
                scope.principal,
                scope.library,
                true,
                high.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            low.configuration.limits,
            FeedLimits::new(1, 1, 1, 1, 1).unwrap()
        );
        assert_eq!(
            high.configuration.limits,
            FeedLimits::new(4 * 1024 * 1024, 256, 64, 64 * 1024, 16).unwrap()
        );
    });
    block_on(owner.shutdown()).unwrap();
}

#[path = "feed_source_configuration/recovery.rs"]
mod recovery;
