use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        InitialBackfill,
    },
    security::Action,
    subscriptions::intervals::IntervalCatchUp,
};
use taviolo_runtime::persistence::{
    acquisitions::{DiscoverySourceIdentifier, DiscoverySourceNamespace},
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{
        DiscoveryProfileInput, DiscoveryProfileValueSource, ProfileKey, ProfileParent,
        ProfileResolutionContext,
    },
    recurring_interests::{
        RecurringInterestContext, RecurringInterestError, RecurringInterestInput,
        RecurringInterestKey,
    },
    store::{RequestError, StoreOwner},
};
fn n(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn context() -> RecurringInterestContext {
    RecurringInterestContext {
        parallelism: ProfileResolutionContext {
            default_parallelism: 2,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: 8,
        },
        default_discovery: DiscoveryPolicy {
            cadence: DiscoveryCadence {
                interval_seconds: n(300),
                catch_up: IntervalCatchUp::All,
            },
            recurring_item_limit: n(8),
            initial_backfill: InitialBackfill::AllDiscovered {
                admission_limit: n(2),
            },
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPatch::default(),
        operation_discovery: DiscoveryPatch::default(),
        discovery_bounds: DiscoveryBounds {
            minimum_interval_seconds: n(30),
            max_recurring_items: 16,
            max_backfill_admissions: 4,
            max_recent_selection: 64,
        },
    }
}
#[test]
fn independent_interests_keep_exact_source_profile_policy_revisions_and_historical_replay_after_later_heads()
 {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("interest-owner").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("interest-account").unwrap(),
                &DiscoverySourceIdentifier::parse("channel-one").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let profile_key = ProfileKey::parse("interest-base").unwrap();
        let named = DiscoveryProfileInput {
            parallelism: NonZeroU16::new(4),
            parent: None,
            discovery: DiscoveryPatch {
                cadence: Some(DiscoveryCadence {
                    interval_seconds: n(120),
                    catch_up: IntervalCatchUp::Latest,
                }),
                recurring_item_limit: Some(n(4)),
                initial_backfill: Some(InitialBackfill::Disabled),
                order: Some(CandidateOrder::NewestObserved),
            },
        };
        c.revise_discovery_profile(scope.library, &profile_key, 0, &named)
            .await
            .unwrap();
        let input = RecurringInterestInput {
            source,
            profile: ProfileParent {
                key: profile_key.clone(),
                revision: 1,
            },
            enabled: true,
            discovery: DiscoveryPatch {
                recurring_item_limit: Some(n(3)),
                ..DiscoveryPatch::default()
            },
        };
        let a = RecurringInterestKey::parse("interest-A").unwrap();
        let b = RecurringInterestKey::parse("interest-B").unwrap();
        let first = c
            .revise_recurring_interest(scope.principal, scope.library, true, &a, 0, &input)
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.snapshot.revision, 1);
        assert_eq!(first.snapshot.interest.source, source);
        assert_eq!(first.snapshot.discovery, input.discovery);
        let second = c
            .revise_recurring_interest(scope.principal, scope.library, true, &b, 0, &input)
            .await
            .unwrap();
        assert_ne!(first.snapshot.interest.id, second.snapshot.interest.id);
        let repeat = c
            .revise_recurring_interest(scope.principal, scope.library, true, &a, 0, &input)
            .await
            .unwrap();
        assert!(repeat.replayed);
        assert_eq!(repeat.snapshot, first.snapshot);
        let mut changed = input.clone();
        changed.enabled = false;
        changed.discovery.initial_backfill = Some(InitialBackfill::AllDiscovered {
            admission_limit: n(2),
        });
        let disabled = c
            .revise_recurring_interest(scope.principal, scope.library, true, &a, 1, &changed)
            .await
            .unwrap();
        assert_eq!(disabled.snapshot.revision, 2);
        assert!(!disabled.snapshot.enabled);
        assert_eq!(disabled.snapshot.interest, first.snapshot.interest);
        let mut later = named.clone();
        later.discovery.cadence = Some(DiscoveryCadence {
            interval_seconds: n(600),
            catch_up: IntervalCatchUp::All,
        });
        later.discovery.recurring_item_limit = Some(n(15));
        c.revise_discovery_profile(scope.library, &profile_key, 1, &later)
            .await
            .unwrap();
        let original = c
            .revise_recurring_interest(scope.principal, scope.library, true, &a, 0, &input)
            .await
            .unwrap();
        assert!(original.replayed);
        assert_eq!(original.snapshot, first.snapshot);
        assert_eq!(
            c.revise_recurring_interest(scope.principal, scope.library, true, &a, 0, &changed)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Conflict)
        );
        let mut conflicts = Vec::new();
        let mut different = input.clone();
        different.enabled = false;
        conflicts.push(different);
        let mut different = input.clone();
        different.profile.key = ProfileKey::parse("different-exact-profile").unwrap();
        conflicts.push(different);
        let mut different = input.clone();
        different.profile.revision = 2;
        conflicts.push(different);
        let mut different = input.clone();
        different.discovery.cadence = Some(DiscoveryCadence {
            interval_seconds: n(60),
            catch_up: IntervalCatchUp::All,
        });
        conflicts.push(different);
        let mut different = input.clone();
        different.discovery.recurring_item_limit = Some(n(1));
        conflicts.push(different);
        let mut different = input.clone();
        different.discovery.initial_backfill = Some(InitialBackfill::Disabled);
        conflicts.push(different);
        let mut different = input.clone();
        different.discovery.order = Some(CandidateOrder::NewestObserved);
        conflicts.push(different);
        for different in conflicts {
            assert_eq!(
                c.revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &a,
                    0,
                    &different
                )
                .await,
                Err(RequestError::Operation(RecurringInterestError::Conflict))
            );
        }
        assert_eq!(
            c.revise_recurring_interest(scope.principal, scope.library, true, &a, 5, &input)
                .await,
            Err(RequestError::Operation(RecurringInterestError::Conflict))
        );
        assert_eq!(
            c.find_recurring_interest(scope.principal, scope.library, true, &a)
                .await
                .unwrap(),
            Some(disabled.snapshot.clone())
        );
        let explanation = c
            .explain_recurring_interest(
                scope.principal,
                scope.library,
                true,
                first.snapshot.interest.id,
                1,
                context(),
            )
            .await
            .unwrap();
        assert_eq!(explanation.snapshot, first.snapshot);
        assert_eq!(explanation.profile.policy.cadence.interval_seconds, n(120));
        assert_eq!(explanation.profile.policy.recurring_item_limit, n(3));
        assert_eq!(
            explanation.profile.origins.recurring_item_limit,
            DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(
            explanation.profile.policy.initial_backfill,
            InitialBackfill::Disabled
        );
        assert_eq!(explanation.profile.snapshot.revision, 1);
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.revise_recurring_interest(scope.principal, scope.library, true, &a, 0, &input)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
        assert_eq!(
            c.find_recurring_interest(scope.principal, scope.library, true, &a)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
        assert_eq!(
            c.inspect_recurring_interest(
                scope.principal,
                scope.library,
                true,
                first.snapshot.interest.id,
                1
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
        assert_eq!(
            c.explain_recurring_interest(
                scope.principal,
                scope.library,
                true,
                first.snapshot.interest.id,
                1,
                context()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.revise_recurring_interest(scope.principal, scope.library, true, &a, 0, &input)
                .await
                .unwrap()
                .snapshot,
            first.snapshot
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

fn prepared_fixture() -> (
    tempfile::TempDir,
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    RecurringInterestInput,
) {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("interest-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let input = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("fixture-account").unwrap(),
                &DiscoverySourceIdentifier::parse("fixture-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let key = ProfileKey::parse("fixture-profile").unwrap();
        c.revise_discovery_profile(
            scope.library,
            &key,
            0,
            &DiscoveryProfileInput {
                parallelism: NonZeroU16::new(4),
                parent: None,
                discovery: DiscoveryPatch {
                    cadence: Some(DiscoveryCadence {
                        interval_seconds: n(120),
                        catch_up: IntervalCatchUp::Latest,
                    }),
                    recurring_item_limit: Some(n(4)),
                    initial_backfill: Some(InitialBackfill::MostRecentObserved {
                        selection_limit: n(32),
                        admission_limit: n(2),
                    }),
                    order: Some(CandidateOrder::OldestObserved),
                },
            },
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        RecurringInterestInput {
            source,
            profile: ProfileParent { key, revision: 1 },
            enabled: true,
            discovery: DiscoveryPatch::default(),
        }
    });
    (root, scope, input)
}
#[test]
fn interest_explanations_keep_stored_subscription_origins_independent_backfill_bounds_and_fresh_layers()
 {
    use taviolo_runtime::persistence::local_profiles::ProfileStoreError;
    let (root, scope, mut input) = prepared_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let key = RecurringInterestKey::parse("layered-interest").unwrap();
        input.discovery = DiscoveryPatch {
            recurring_item_limit: Some(n(3)),
            initial_backfill: Some(InitialBackfill::MostRecentObserved {
                selection_limit: n(16),
                admission_limit: n(1),
            }),
            ..DiscoveryPatch::default()
        };
        let saved = c
            .revise_recurring_interest(scope.principal, scope.library, true, &key, 0, &input)
            .await
            .unwrap()
            .snapshot;
        let id = saved.interest.id;
        let mut cx = context();
        cx.group_discovery = DiscoveryPatch {
            cadence: Some(DiscoveryCadence {
                interval_seconds: n(90),
                catch_up: IntervalCatchUp::All,
            }),
            recurring_item_limit: Some(n(9)),
            initial_backfill: Some(InitialBackfill::AllDiscovered {
                admission_limit: n(4),
            }),
            order: None,
        };
        let explained = c
            .explain_recurring_interest(scope.principal, scope.library, true, id, 1, cx)
            .await
            .unwrap();
        assert_eq!(explained.snapshot, saved);
        assert_eq!(
            explained.profile.policy.cadence,
            cx.group_discovery.cadence.unwrap()
        );
        assert_eq!(
            explained.profile.origins.cadence,
            DiscoveryProfileValueSource::GroupOverride
        );
        assert_eq!(explained.profile.policy.recurring_item_limit, n(3));
        assert_eq!(
            explained.profile.origins.recurring_item_limit,
            DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(
            explained.profile.policy.initial_backfill,
            input.discovery.initial_backfill.unwrap()
        );
        assert_eq!(
            explained.profile.origins.initial_backfill,
            DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(
            explained.profile.policy.order,
            CandidateOrder::OldestObserved
        );
        assert_eq!(
            explained.profile.origins.order,
            DiscoveryProfileValueSource::ProfileRevision(input.profile.clone())
        );
        assert_eq!(explained.profile.parallelism.value.get(), 4);
        let mut tightened = cx;
        tightened.discovery_bounds.max_recurring_items = 2;
        assert!(matches!(
            c.explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
                .await,
            Err(RequestError::Operation(RecurringInterestError::Profile(
                ProfileStoreError::DiscoveryPolicy(_)
            )))
        ));
        tightened.operation_discovery.recurring_item_limit = Some(n(2));
        let repaired = c
            .explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
            .await
            .unwrap();
        assert_eq!(repaired.profile.policy.recurring_item_limit, n(2));
        assert_eq!(
            repaired.profile.origins.recurring_item_limit,
            DiscoveryProfileValueSource::OperationOverride
        );
        assert_eq!(repaired.profile.bounds, tightened.discovery_bounds);
        assert_eq!(repaired.snapshot, saved);
        tightened = cx;
        tightened.discovery_bounds.max_recent_selection = 15;
        assert!(matches!(
            c.explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
                .await,
            Err(RequestError::Operation(RecurringInterestError::Profile(
                ProfileStoreError::DiscoveryPolicy(_)
            )))
        ));
        tightened = cx;
        tightened.discovery_bounds.max_backfill_admissions = 0;
        assert!(matches!(
            c.explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
                .await,
            Err(RequestError::Operation(RecurringInterestError::Profile(
                ProfileStoreError::DiscoveryPolicy(_)
            )))
        ));
        tightened.operation_discovery.initial_backfill = Some(InitialBackfill::Disabled);
        let disabled = c
            .explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
            .await
            .unwrap();
        assert_eq!(
            disabled.profile.policy.initial_backfill,
            InitialBackfill::Disabled
        );
        assert_eq!(
            disabled.profile.origins.initial_backfill,
            DiscoveryProfileValueSource::OperationOverride
        );
        tightened = cx;
        tightened.discovery_bounds.minimum_interval_seconds = n(91);
        assert!(matches!(
            c.explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
                .await,
            Err(RequestError::Operation(RecurringInterestError::Profile(
                ProfileStoreError::DiscoveryPolicy(_)
            )))
        ));
        tightened.operation_discovery.cadence = Some(DiscoveryCadence {
            interval_seconds: n(100),
            catch_up: IntervalCatchUp::Latest,
        });
        assert_eq!(
            c.explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
                .await
                .unwrap()
                .profile
                .origins
                .cadence,
            DiscoveryProfileValueSource::OperationOverride
        );
        tightened = cx;
        tightened.parallelism.operator_ceiling = 3;
        assert!(matches!(
            c.explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
                .await,
            Err(RequestError::Operation(RecurringInterestError::Profile(
                ProfileStoreError::Policy(_)
            )))
        ));
        tightened.parallelism.operation_parallelism = Some(2);
        assert_eq!(
            c.explain_recurring_interest(scope.principal, scope.library, true, id, 1, tightened)
                .await
                .unwrap()
                .profile
                .parallelism
                .value
                .get(),
            2
        );
        let mut large = input.clone();
        large.discovery = DiscoveryPatch {
            cadence: Some(DiscoveryCadence {
                interval_seconds: n(u32::MAX),
                catch_up: IntervalCatchUp::Latest,
            }),
            recurring_item_limit: Some(n(u32::MAX)),
            initial_backfill: Some(InitialBackfill::MostRecentObserved {
                selection_limit: n(u32::MAX),
                admission_limit: n(u32::MAX),
            }),
            order: Some(CandidateOrder::NewestObserved),
        };
        let revised = c
            .revise_recurring_interest(scope.principal, scope.library, true, &key, 1, &large)
            .await
            .unwrap();
        assert_eq!(revised.snapshot.discovery, large.discovery);
        assert!(
            c.explain_recurring_interest(scope.principal, scope.library, true, id, 2, cx)
                .await
                .is_err()
        );
        let mut permissive = context();
        permissive.discovery_bounds.max_recurring_items = u32::MAX;
        permissive.discovery_bounds.max_backfill_admissions = u32::MAX;
        permissive.discovery_bounds.max_recent_selection = u32::MAX;
        let full = c
            .explain_recurring_interest(scope.principal, scope.library, true, id, 2, permissive)
            .await
            .unwrap();
        assert_eq!(full.profile.policy.recurring_item_limit.get(), u32::MAX);
        assert_eq!(
            full.profile.policy.initial_backfill,
            large.discovery.initial_backfill.unwrap()
        );
        assert_eq!(full.snapshot, revised.snapshot);
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn interest_keys_handles_and_profile_revisions_refuse_invalid_values_before_a_closed_client_is_used()
 {
    use taviolo_runtime::persistence::recurring_interests::RecurringInterestId;
    for value in [
        "".to_owned(),
        " ".to_owned(),
        " a".to_owned(),
        "a/b".to_owned(),
        "a\n".to_owned(),
        "é".to_owned(),
        "x".repeat(65),
    ] {
        let error = RecurringInterestKey::parse(&value).unwrap_err();
        assert_eq!(error, RecurringInterestError::InvalidKey);
        assert!(std::error::Error::source(&error).is_none());
        if !value.is_empty() {
            assert!(!format!("{error:?} {error}").contains(&value) || value == " ");
        }
    }
    for value in ["a".to_owned(), "a.B_9-".to_owned(), "x".repeat(64)] {
        let key = RecurringInterestKey::parse(&value).unwrap();
        assert!(!format!("{key:?}").contains(&value));
    }
    for raw in [0, i64::MAX as u64 + 1, u64::MAX] {
        assert_eq!(
            RecurringInterestId::from_u64(raw),
            Err(RecurringInterestError::InvalidRequest)
        );
    }
    assert_eq!(
        RecurringInterestId::from_u64(i64::MAX as u64)
            .unwrap()
            .get(),
        i64::MAX as u64
    );
    let (root, scope, input) = prepared_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let c = owner.client();
    block_on(owner.shutdown()).unwrap();
    block_on(async {
        let key = RecurringInterestKey::parse("closed-interest").unwrap();
        let id = RecurringInterestId::from_u64(1).unwrap();
        let mut invalid = input.clone();
        invalid.profile.revision = 0;
        assert_eq!(
            c.revise_recurring_interest(scope.principal, scope.library, true, &key, 0, &invalid)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::InvalidRequest)
        );
        assert_eq!(
            c.revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &key,
                i64::MAX as u64,
                &input
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::InvalidRequest)
        );
        assert_eq!(
            c.inspect_recurring_interest(scope.principal, scope.library, true, id, 0)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::InvalidRequest)
        );
        assert_eq!(
            c.explain_recurring_interest(
                scope.principal,
                scope.library,
                true,
                id,
                u64::MAX,
                context()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::InvalidRequest)
        );
        assert_eq!(
            c.revise_recurring_interest(scope.principal, scope.library, false, &key, 0, &input)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
        assert_eq!(
            c.find_recurring_interest(scope.principal, scope.library, false, &key)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
        assert_eq!(
            c.inspect_recurring_interest(scope.principal, scope.library, false, id, 1)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
        assert_eq!(
            c.explain_recurring_interest(scope.principal, scope.library, false, id, 1, context())
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Denied)
        );
        assert_eq!(
            c.find_recurring_interest(scope.principal, scope.library, true, &key)
                .await
                .unwrap_err(),
            RequestError::Unavailable
        );
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn interests_keep_principal_library_case_source_and_exact_profile_scope_separate() {
    let (root, a, input) = prepared_fixture();
    let b = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("interest-other-owner").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(b.principal, b.library, Action::CreateJob)
            .await
            .unwrap();
        c.grant_local_action(b.principal, a.library, Action::CreateJob)
            .await
            .unwrap();
        let key = RecurringInterestKey::parse("shared-interest-name").unwrap();
        let first = c
            .revise_recurring_interest(a.principal, a.library, true, &key, 0, &input)
            .await
            .unwrap();
        assert_eq!(
            c.find_recurring_interest(b.principal, b.library, true, &key)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.find_recurring_interest(b.principal, a.library, true, &key)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.inspect_recurring_interest(
                b.principal,
                a.library,
                true,
                first.snapshot.interest.id,
                1
            )
            .await
            .unwrap(),
            None
        );
        assert_eq!(
            c.explain_recurring_interest(
                b.principal,
                b.library,
                true,
                first.snapshot.interest.id,
                1,
                context()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(RecurringInterestError::NotFound)
        );
        assert_eq!(
            c.revise_recurring_interest(b.principal, a.library, true, &key, 0, &input)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::NotFound)
        );
        let source_b = c
            .register_discovery_source(
                b.principal,
                b.library,
                true,
                &DiscoverySourceNamespace::parse("fixture-account").unwrap(),
                &DiscoverySourceIdentifier::parse("fixture-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let mut other = input.clone();
        other.source = source_b;
        assert_eq!(
            c.revise_recurring_interest(b.principal, b.library, true, &key, 0, &other)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::NotFound)
        );
        c.revise_discovery_profile(
            b.library,
            &other.profile.key,
            0,
            &DiscoveryProfileInput {
                parallelism: NonZeroU16::new(2),
                parent: None,
                discovery: DiscoveryPatch::default(),
            },
        )
        .await
        .unwrap();
        let second = c
            .revise_recurring_interest(b.principal, b.library, true, &key, 0, &other)
            .await
            .unwrap();
        assert_ne!(first.snapshot.interest.id, second.snapshot.interest.id);
        assert_ne!(
            first.snapshot.interest.source,
            second.snapshot.interest.source
        );
        let case = RecurringInterestKey::parse("Shared-interest-name").unwrap();
        let distinct = c
            .revise_recurring_interest(a.principal, a.library, true, &case, 0, &input)
            .await
            .unwrap();
        assert_ne!(first.snapshot.interest.id, distinct.snapshot.interest.id);
        let alternative = c
            .register_discovery_source(
                a.principal,
                a.library,
                true,
                &DiscoverySourceNamespace::parse("fixture-account").unwrap(),
                &DiscoverySourceIdentifier::parse("alternative-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let mut retarget = input.clone();
        retarget.source = alternative;
        assert_eq!(
            c.revise_recurring_interest(a.principal, a.library, true, &key, 1, &retarget)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Conflict)
        );
        assert_eq!(
            c.revise_recurring_interest(a.principal, a.library, true, &key, 0, &retarget)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::Conflict)
        );
        let mut missing = input.clone();
        missing.profile.revision = 2;
        let absent = RecurringInterestKey::parse("missing-exact-profile").unwrap();
        assert_eq!(
            c.revise_recurring_interest(a.principal, a.library, true, &absent, 0, &missing)
                .await
                .unwrap_err(),
            RequestError::Operation(RecurringInterestError::NotFound)
        );
        assert_eq!(
            c.find_recurring_interest(a.principal, a.library, true, &absent)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.find_recurring_interest(a.principal, a.library, true, &key)
                .await
                .unwrap(),
            Some(first.snapshot)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
fn fixture_sql(root: &std::path::Path, query: String) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
            .build()
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
}
fn interest_counts(root: &std::path::Path) -> (i64, i64, i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let counts=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_interests),(SELECT count(*) FROM recurring_interest_revisions),(SELECT count(*) FROM interest_fixture_observations),(SELECT count(*) FROM acquisition_jobs),coalesce((SELECT seq FROM sqlite_sequence WHERE name='recurring_interests'),0)").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        counts
    })
}
#[test]
fn failed_and_ignored_interest_writes_roll_back_identity_policy_observations_sequences_and_later_revisions()
 {
    for table in ["recurring_interests", "recurring_interest_revisions"] {
        for mode in ["failed", "ignored"] {
            let (root, scope, input) = prepared_fixture();
            fixture_sql(
                root.path(),
                "CREATE TABLE interest_fixture_observations(value INTEGER NOT NULL)".to_owned(),
            );
            let action = if mode == "failed" {
                "RAISE(FAIL,'owned interest fixture')"
            } else {
                "RAISE(IGNORE)"
            };
            let trigger = format!(
                "CREATE TRIGGER interest_write_fixture BEFORE INSERT ON {table} BEGIN INSERT INTO interest_fixture_observations VALUES(1); SELECT {action}; END"
            );
            fixture_sql(root.path(), trigger.clone());
            let key = RecurringInterestKey::parse("rollback-interest").unwrap();
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                assert_eq!(
                    c.revise_recurring_interest(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        0,
                        &input
                    )
                    .await,
                    Err(RequestError::Operation(if mode == "failed" {
                        RecurringInterestError::Storage
                    } else {
                        RecurringInterestError::Integrity
                    }))
                );
                owner.shutdown().await.unwrap();
            });
            assert_eq!(interest_counts(root.path()), (0, 0, 0, 0, 0));
            fixture_sql(
                root.path(),
                "DROP TRIGGER interest_write_fixture".to_owned(),
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            let original = block_on(async {
                let c = owner.client();
                let saved = c
                    .revise_recurring_interest(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        0,
                        &input,
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                let replay = c
                    .revise_recurring_interest(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        0,
                        &input,
                    )
                    .await
                    .unwrap();
                assert!(replay.replayed);
                assert_eq!(replay.snapshot, saved.snapshot);
                owner.shutdown().await.unwrap();
                saved.snapshot
            });
            assert_eq!(interest_counts(root.path()), (1, 1, 0, 0, 1));
            if table == "recurring_interest_revisions" {
                fixture_sql(root.path(), trigger);
                let mut changed = input.clone();
                changed.enabled = false;
                changed.discovery.initial_backfill = Some(InitialBackfill::Disabled);
                let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
                block_on(async {
                    let c = owner.client();
                    assert_eq!(
                        c.revise_recurring_interest(
                            scope.principal,
                            scope.library,
                            true,
                            &key,
                            1,
                            &changed
                        )
                        .await,
                        Err(RequestError::Operation(if mode == "failed" {
                            RecurringInterestError::Storage
                        } else {
                            RecurringInterestError::Integrity
                        }))
                    );
                    assert_eq!(
                        c.find_recurring_interest(scope.principal, scope.library, true, &key)
                            .await
                            .unwrap(),
                        Some(original.clone())
                    );
                    owner.shutdown().await.unwrap();
                });
                assert_eq!(interest_counts(root.path()), (1, 1, 0, 0, 1));
                fixture_sql(
                    root.path(),
                    "DROP TRIGGER interest_write_fixture".to_owned(),
                );
                let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
                block_on(async {
                    let c = owner.client();
                    let next = c
                        .revise_recurring_interest(
                            scope.principal,
                            scope.library,
                            true,
                            &key,
                            1,
                            &changed,
                        )
                        .await
                        .unwrap();
                    assert_eq!(next.snapshot.interest, original.interest);
                    assert_eq!(next.snapshot.revision, 2);
                    assert!(!next.snapshot.enabled);
                    assert_eq!(
                        c.revise_recurring_interest(
                            scope.principal,
                            scope.library,
                            true,
                            &key,
                            0,
                            &input
                        )
                        .await
                        .unwrap()
                        .snapshot,
                        original
                    );
                    owner.shutdown().await.unwrap();
                });
                assert_eq!(interest_counts(root.path()), (1, 2, 0, 0, 1));
            }
            assert!(!root.path().join("acquisition.key").exists());
        }
    }
}
#[test]
fn uncertain_interest_commit_closes_without_partial_identity_or_policy_and_exact_retry_recovers_original_target()
 {
    for later in [false, true] {
        let (root, scope, input) = prepared_fixture();
        let key = RecurringInterestKey::parse("uncertain-interest").unwrap();
        let original = if later {
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            Some(block_on(async {
                let c = owner.client();
                let saved = c
                    .revise_recurring_interest(
                        scope.principal,
                        scope.library,
                        true,
                        &key,
                        0,
                        &input,
                    )
                    .await
                    .unwrap()
                    .snapshot;
                owner.shutdown().await.unwrap();
                saved
            }))
        } else {
            None
        };
        fixture_sql(root.path(),"CREATE TABLE interest_fixture_observations(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED)".to_owned());
        fixture_sql(root.path(),"CREATE TRIGGER interest_write_fixture AFTER INSERT ON recurring_interest_revisions BEGIN INSERT INTO interest_fixture_observations VALUES(9223372036854775807); END".to_owned());
        let mut desired = input.clone();
        desired.enabled = !later;
        let expected = u64::from(later);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    expected,
                    &desired
                )
                .await,
                Err(RequestError::Operation(
                    RecurringInterestError::OutcomeUnknown
                ))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(
            interest_counts(root.path()),
            if later {
                (1, 1, 0, 0, 1)
            } else {
                (0, 0, 0, 0, 0)
            }
        );
        fixture_sql(
            root.path(),
            "DROP TRIGGER interest_write_fixture".to_owned(),
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            if let Some(original) = &original {
                assert_eq!(
                    c.find_recurring_interest(scope.principal, scope.library, true, &key)
                        .await
                        .unwrap(),
                    Some(original.clone())
                );
            }
            let saved = c
                .revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    expected,
                    &desired,
                )
                .await
                .unwrap();
            assert!(!saved.replayed);
            assert_eq!(saved.snapshot.revision, expected + 1);
            let recovered = c
                .revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &key,
                    expected,
                    &desired,
                )
                .await
                .unwrap();
            assert!(recovered.replayed);
            assert_eq!(recovered.snapshot, saved.snapshot);
            owner.shutdown().await.unwrap();
        });
        assert_eq!(
            interest_counts(root.path()),
            if later {
                (1, 2, 0, 0, 1)
            } else {
                (1, 1, 0, 0, 1)
            }
        );
        assert!(!root.path().join("acquisition.key").exists());
    }
}

fn process_profile_input() -> DiscoveryProfileInput {
    DiscoveryProfileInput {
        parallelism: NonZeroU16::new(2),
        parent: None,
        discovery: DiscoveryPatch {
            cadence: Some(DiscoveryCadence {
                interval_seconds: n(120),
                catch_up: IntervalCatchUp::Latest,
            }),
            recurring_item_limit: Some(n(4)),
            initial_backfill: Some(InitialBackfill::Disabled),
            order: Some(CandidateOrder::OldestObserved),
        },
    }
}
#[test]
#[ignore = "owned child for recurring-interest process recovery"]
fn recurring_interest_recovery_child() {
    use std::io::{Read, Write};
    let root = std::path::PathBuf::from(
        std::env::var_os("TAVIOLO_INTEREST_TEST_ROOT").expect("owned fixture root"),
    );
    assert_eq!(
        std::fs::read(root.join("interest-process-fixture")).unwrap(),
        b"owned synthetic interest recovery"
    );
    let scope =
        provision_local_scope(&root, &ProvisioningKey::parse("interest-child").unwrap()).unwrap();
    let owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("process-account").unwrap(),
                &DiscoverySourceIdentifier::parse("process-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let profile = ProfileParent {
            key: ProfileKey::parse("process-profile").unwrap(),
            revision: 1,
        };
        c.revise_discovery_profile(scope.library, &profile.key, 0, &process_profile_input())
            .await
            .unwrap();
        let input = RecurringInterestInput {
            source,
            profile,
            enabled: true,
            discovery: DiscoveryPatch {
                recurring_item_limit: Some(n(3)),
                ..DiscoveryPatch::default()
            },
        };
        let saved = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("process-interest").unwrap(),
                0,
                &input,
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.snapshot.revision, 1);
        print!("\nINTEREST-REVISION-DURABLE\n");
        std::io::stdout().flush().unwrap();
        let _ = std::io::stdin().read(&mut [0]);
        drop(owner);
    });
}
#[test]
fn original_interest_and_exact_policy_recover_after_owned_process_kill_later_profile_heads_and_disable()
 {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("interest-process-fixture"),
        b"owned synthetic interest recovery",
    )
    .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "recurring_interest_recovery_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("TAVIOLO_INTEREST_TEST_ROOT", root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (sender, receiver) = mpsc::sync_channel(1);
    let output = std::thread::spawn(move || {
        let mut input = BufReader::new(stdout.take(16_384));
        let mut line = String::new();
        for _ in 0..64 {
            line.clear();
            if input.read_line(&mut line).unwrap() == 0 {
                break;
            }
            if line.trim_end() == "INTEREST-REVISION-DURABLE" {
                let _ = sender.send(());
                return;
            }
        }
    });
    let errors = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.take(16_384).read_to_end(&mut bytes).unwrap();
        bytes
    });
    let reached = receiver.recv_timeout(Duration::from_secs(20));
    let killed = child.kill();
    let status = child.wait().unwrap();
    output.join().unwrap();
    let errors = errors.join().unwrap();
    assert!(
        reached.is_ok(),
        "owned interest child failed before commit evidence: {}",
        String::from_utf8_lossy(&errors)
    );
    assert!(killed.is_ok() && !status.success());
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("interest-child").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let key = RecurringInterestKey::parse("process-interest").unwrap();
    let (original, disabled) = block_on(async {
        let c = owner.client();
        let original = c
            .find_recurring_interest(scope.principal, scope.library, true, &key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.revision, 1);
        assert!(original.enabled);
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("process-account").unwrap(),
                &DiscoverySourceIdentifier::parse("process-source").unwrap(),
            )
            .await
            .unwrap();
        assert!(source.replayed);
        assert_eq!(source.source.id, original.interest.source);
        let input = RecurringInterestInput {
            source: original.interest.source,
            profile: ProfileParent {
                key: ProfileKey::parse("process-profile").unwrap(),
                revision: 1,
            },
            enabled: true,
            discovery: DiscoveryPatch {
                recurring_item_limit: Some(n(3)),
                ..DiscoveryPatch::default()
            },
        };
        assert_eq!(original.profile, input.profile);
        assert_eq!(original.discovery, input.discovery);
        assert_eq!(
            c.revise_recurring_interest(scope.principal, scope.library, true, &key, 0, &input)
                .await
                .unwrap()
                .snapshot,
            original
        );
        let mut later = process_profile_input();
        later.discovery.cadence = Some(DiscoveryCadence {
            interval_seconds: n(600),
            catch_up: IntervalCatchUp::All,
        });
        later.discovery.recurring_item_limit = Some(n(15));
        c.revise_discovery_profile(scope.library, &input.profile.key, 1, &later)
            .await
            .unwrap();
        let mut desired = input.clone();
        desired.profile.revision = 2;
        desired.enabled = false;
        let disabled = c
            .revise_recurring_interest(scope.principal, scope.library, true, &key, 1, &desired)
            .await
            .unwrap()
            .snapshot;
        assert_eq!(disabled.interest, original.interest);
        assert_eq!(disabled.revision, 2);
        assert!(!disabled.enabled);
        let second = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("other-interest").unwrap(),
                0,
                &input,
            )
            .await
            .unwrap();
        assert_ne!(second.snapshot.interest.id, original.interest.id);
        let replay = c
            .revise_recurring_interest(scope.principal, scope.library, true, &key, 0, &input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.snapshot, original);
        assert_eq!(
            c.inspect_recurring_interest(
                scope.principal,
                scope.library,
                true,
                original.interest.id,
                1
            )
            .await
            .unwrap(),
            Some(original.clone())
        );
        let explained = c
            .explain_recurring_interest(
                scope.principal,
                scope.library,
                true,
                original.interest.id,
                1,
                context(),
            )
            .await
            .unwrap();
        assert_eq!(explained.profile.snapshot.revision, 1);
        assert_eq!(explained.profile.policy.cadence.interval_seconds, n(120));
        assert_eq!(explained.profile.policy.recurring_item_limit, n(3));
        owner.shutdown().await.unwrap();
        (original, disabled)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.find_recurring_interest(scope.principal, scope.library, true, &key)
                .await
                .unwrap(),
            Some(disabled)
        );
        assert_eq!(
            c.inspect_recurring_interest(
                scope.principal,
                scope.library,
                true,
                original.interest.id,
                1
            )
            .await
            .unwrap(),
            Some(original)
        );
        owner.shutdown().await.unwrap();
    });
    fixture_sql(
        root.path(),
        "CREATE TABLE interest_fixture_observations(value INTEGER NOT NULL)".to_owned(),
    );
    assert_eq!(interest_counts(root.path()), (2, 3, 0, 0, 2));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn native_interest_constraints_bind_scope_source_profile_sequential_revisions_and_retained_immutable_intent()
 {
    use sqlx::{ConnectOptions, Connection};
    let (root, a, input) = prepared_fixture();
    let b = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("native-interest-other").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let first = block_on(async {
        let c = owner.client();
        let first = c
            .revise_recurring_interest(
                a.principal,
                a.library,
                true,
                &RecurringInterestKey::parse("native-interest-A").unwrap(),
                0,
                &input,
            )
            .await
            .unwrap()
            .snapshot;
        c.grant_local_action(b.principal, b.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                b.principal,
                b.library,
                true,
                &DiscoverySourceNamespace::parse("other-account").unwrap(),
                &DiscoverySourceIdentifier::parse("other-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let profile = ProfileParent {
            key: ProfileKey::parse("other-profile").unwrap(),
            revision: 1,
        };
        c.revise_local_profile(b.library, &profile.key, 0, 2)
            .await
            .unwrap();
        let other = RecurringInterestInput {
            source,
            profile,
            enabled: true,
            discovery: DiscoveryPatch::default(),
        };
        c.revise_recurring_interest(
            b.principal,
            b.library,
            true,
            &RecurringInterestKey::parse("native-interest-B").unwrap(),
            0,
            &other,
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        first
    });
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let aid = first.interest.id.get();
        let ap = a.principal.0;
        let al = a.library.0;
        let src = input.source.get();
        let bp = b.principal.0;
        let bl = b.library.0;
        let valid = format!(
            "INSERT INTO recurring_interest_revisions(interest_id,revision,library_id,enabled,profile_key,profile_revision,registered_at) VALUES({aid},2,{al},1,'fixture-profile',1,0)"
        );
        let mut invalid = vec![
            format!(
                "INSERT INTO recurring_interests(id,principal_id,library_id,interest_key,source_id,registered_at) VALUES(0,{ap},{al},'zero-id',{src},0)"
            ),
            format!(
                "INSERT INTO recurring_interests(principal_id,library_id,interest_key,source_id,registered_at) SELECT {ap},{al},'foreign-source',source_id,0 FROM recurring_interests WHERE principal_id={bp} AND library_id={bl}"
            ),
            format!(
                "INSERT INTO recurring_interests(principal_id,library_id,interest_key,source_id,registered_at) VALUES({bp},{bl},'wrong-scope',{src},0)"
            ),
            format!(
                "INSERT INTO recurring_interests(principal_id,library_id,interest_key,source_id,registered_at) VALUES({ap},{al},'invalid/name',{src},0)"
            ),
            format!(
                "INSERT INTO recurring_interests(principal_id,library_id,interest_key,source_id,registered_at) VALUES({ap},{al},'{}',{src},0)",
                "x".repeat(65)
            ),
            format!(
                "INSERT INTO recurring_interests(principal_id,library_id,interest_key,source_id,registered_at) VALUES({ap},{al},'negative-clock',{src},-1)"
            ),
            format!("UPDATE recurring_interests SET source_id=source_id WHERE id={aid}"),
            format!("DELETE FROM recurring_interests WHERE id={aid}"),
            format!(
                "INSERT OR REPLACE INTO recurring_interests SELECT * FROM recurring_interests WHERE id={aid}"
            ),
            format!(
                "UPDATE recurring_interest_revisions SET enabled=0 WHERE interest_id={aid} AND revision=1"
            ),
            format!(
                "DELETE FROM recurring_interest_revisions WHERE interest_id={aid} AND revision=1"
            ),
            format!(
                "INSERT OR REPLACE INTO recurring_interest_revisions SELECT * FROM recurring_interest_revisions WHERE interest_id={aid} AND revision=1"
            ),
            valid.replace(&format!("VALUES({aid},2,"), &format!("VALUES({aid},3,")),
            valid.replace(
                &format!("VALUES({aid},2,{al},1,"),
                &format!("VALUES({aid},2,{al},2,"),
            ),
            valid.replace(
                &format!("VALUES({aid},2,{al},1,'fixture-profile'"),
                &format!("VALUES({aid},2,{bl},1,'other-profile'"),
            ),
            valid.replace("'fixture-profile',1,0)", "'missing-profile',1,0)"),
            valid.replace("'fixture-profile',1,0)", "'fixture-profile',2,0)"),
            valid.replace("'fixture-profile'", "'invalid/profile'"),
            valid.replace("'fixture-profile',1,0)", "'fixture-profile',1,-1)"),
        ];
        for (field, value) in [
            ("schema_version", "3"),
            ("cadence_kind", "0"),
            ("calendar_definition", "'{}'"),
            ("poll_seconds", "0"),
            ("poll_seconds", "90"),
            ("poll_catch_up", "1"),
            ("recurring_item_limit", "4294967296"),
            ("backfill_kind", "3"),
            ("backfill_kind", "1"),
            ("backfill_admission_limit", "1"),
            ("backfill_selection_limit", "1"),
            ("candidate_order", "2"),
        ] {
            invalid.push(format!("INSERT INTO recurring_interest_revisions(interest_id,revision,library_id,enabled,profile_key,profile_revision,registered_at,{field}) VALUES({aid},2,{al},1,'fixture-profile',1,0,{value})"));
        }
        invalid.push(format!("INSERT INTO recurring_interest_revisions(interest_id,revision,library_id,enabled,profile_key,profile_revision,registered_at,backfill_kind,backfill_admission_limit,backfill_selection_limit) VALUES({aid},2,{al},1,'fixture-profile',1,0,0,1,1)"));
        for (index, query) in invalid.into_iter().enumerate() {
            assert!(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                    .build()
                    .execute(&mut c)
                    .await
                    .is_err(),
                "native interest constraint fixture {index} was accepted"
            );
        }
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            "ok"
        );
        c.close().await.unwrap();
    });
    drop(guard);
    fixture_sql(
        root.path(),
        "CREATE TABLE interest_fixture_observations(value INTEGER NOT NULL)".to_owned(),
    );
    assert_eq!(interest_counts(root.path()), (2, 2, 0, 0, 2));
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_interest(a.principal, a.library, true, first.interest.id, 1)
                .await
                .unwrap(),
            Some(first)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
