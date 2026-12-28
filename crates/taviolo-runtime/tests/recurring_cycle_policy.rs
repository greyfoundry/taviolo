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
    acquisitions::{
        AcquisitionError, DiscoveryCycleKey, DiscoverySourceIdentifier, DiscoverySourceNamespace,
        RecurringCyclePolicyInput, RecurringCyclePurpose,
    },
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{
        DiscoveryProfileInput, DiscoveryProfileValueSource, ProfileKey, ProfileParent,
        ProfileResolutionContext,
    },
    recurring_interests::{RecurringInterestContext, RecurringInterestInput, RecurringInterestKey},
    store::{RequestError, StoreOwner},
};
fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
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
            initial_backfill: InitialBackfill::Disabled,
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
fn cycle_policy_snapshot_keeps_exact_interest_profile_context_and_origins_after_later_heads_disable_and_closure()
 {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("cycle-policy").unwrap(),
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
                &DiscoverySourceNamespace::parse("policy-account").unwrap(),
                &DiscoverySourceIdentifier::parse("policy-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let profile = ProfileKey::parse("cycle-base").unwrap();
        let desired = DiscoveryProfileInput {
            parallelism: NonZeroU16::new(4),
            parent: None,
            discovery: DiscoveryPatch {
                cadence: Some(DiscoveryCadence {
                    interval_seconds: n(120),
                    catch_up: IntervalCatchUp::Latest,
                }),
                recurring_item_limit: Some(n(4)),
                initial_backfill: Some(InitialBackfill::MostRecentObserved {
                    selection_limit: n(16),
                    admission_limit: n(1),
                }),
                order: Some(CandidateOrder::NewestObserved),
            },
        };
        c.revise_discovery_profile(scope.library, &profile, 0, &desired)
            .await
            .unwrap();
        let key = RecurringInterestKey::parse("cycle-interest").unwrap();
        let interest_input = RecurringInterestInput {
            source,
            profile: ProfileParent {
                key: profile.clone(),
                revision: 1,
            },
            enabled: true,
            discovery: DiscoveryPatch {
                recurring_item_limit: Some(n(3)),
                ..DiscoveryPatch::default()
            },
        };
        let interest = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &key,
                0,
                &interest_input,
            )
            .await
            .unwrap()
            .snapshot;
        let cycle = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("policy-cycle").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        let input = RecurringCyclePolicyInput {
            cycle: cycle.id,
            interest: interest.interest.id,
            revision: 1,
            purpose: RecurringCyclePurpose::Recurring,
            alias: None,
            context: context(),
        };
        let saved = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.snapshot.cycle, cycle.id);
        assert_eq!(saved.snapshot.interest, interest);
        assert_eq!(saved.snapshot.context, input.context);
        assert_eq!(saved.snapshot.binding.source, source);
        assert_eq!(saved.snapshot.purpose, RecurringCyclePurpose::Recurring);
        assert_eq!(saved.snapshot.explanation.policy.recurring_item_limit, n(3));
        assert_eq!(
            saved.snapshot.explanation.origins.recurring_item_limit,
            DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(saved.snapshot.explanation.snapshot.revision, 1);
        assert_eq!(saved.snapshot.explanation.parallelism.value.get(), 4);
        let replay = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.snapshot, saved.snapshot);
        let mut later = desired.clone();
        later.discovery.cadence = Some(DiscoveryCadence {
            interval_seconds: n(600),
            catch_up: IntervalCatchUp::All,
        });
        c.revise_discovery_profile(scope.library, &profile, 1, &later)
            .await
            .unwrap();
        let mut disabled = interest_input.clone();
        disabled.enabled = false;
        disabled.profile.revision = 2;
        c.revise_recurring_interest(scope.principal, scope.library, true, &key, 1, &disabled)
            .await
            .unwrap();
        c.close_discovery_cycle(scope.principal, scope.library, true, cycle.id)
            .await
            .unwrap();
        let recovered = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(recovered.replayed);
        assert_eq!(recovered.snapshot, saved.snapshot);
        assert_eq!(
            c.inspect_recurring_cycle_policy(scope.principal, scope.library, true, cycle.id)
                .await
                .unwrap(),
            Some(saved.snapshot.clone())
        );
        let mut alternatives = Vec::new();
        let mut different = input;
        different.interest =
            taviolo_runtime::persistence::recurring_interests::RecurringInterestId::from_u64(9999)
                .unwrap();
        alternatives.push(different);
        let mut different = input;
        different.revision = 2;
        alternatives.push(different);
        let mut different = input;
        different.purpose = RecurringCyclePurpose::InitialBackfill;
        alternatives.push(different);
        let mut different = input;
        different.alias = Some(
            taviolo_runtime::persistence::acquisitions::DiscoverySourceAliasRef {
                alias:
                    taviolo_runtime::persistence::acquisitions::DiscoverySourceAliasId::from_u64(
                        9999,
                    )
                    .unwrap(),
                revision: std::num::NonZeroU64::MIN,
            },
        );
        alternatives.push(different);
        let mut different = input;
        different.context.default_discovery.cadence.interval_seconds = n(600);
        alternatives.push(different);
        let mut different = input;
        different.context.parallelism.operator_ceiling = 9;
        alternatives.push(different);
        for different in alternatives {
            assert_eq!(
                c.bind_recurring_cycle_policy(scope.principal, scope.library, true, different)
                    .await,
                Err(RequestError::Operation(
                    AcquisitionError::RecurringPolicyConflict
                ))
            );
        }
        let mut changed = input;
        changed.context.operation_discovery.order = Some(CandidateOrder::OldestObserved);
        assert_eq!(
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, changed)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyConflict)
        );
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        assert_eq!(
            c.inspect_recurring_cycle_policy(scope.principal, scope.library, true, cycle.id)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                .await
                .unwrap()
                .snapshot,
            saved.snapshot
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

fn seed_fixture(
    root: &std::path::Path,
) -> (
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    RecurringCyclePolicyInput,
) {
    let scope = provision_local_scope(
        root,
        &ProvisioningKey::parse("cycle-policy-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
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
                &DiscoverySourceNamespace::parse("fixture-policy-account").unwrap(),
                &DiscoverySourceIdentifier::parse("fixture-policy-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let profile = ProfileKey::parse("fixture-policy").unwrap();
        c.revise_discovery_profile(
            scope.library,
            &profile,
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
                        selection_limit: n(16),
                        admission_limit: n(1),
                    }),
                    order: Some(CandidateOrder::NewestObserved),
                },
            },
        )
        .await
        .unwrap();
        let interest = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("fixture-policy-interest").unwrap(),
                0,
                &RecurringInterestInput {
                    source,
                    profile: ProfileParent {
                        key: profile,
                        revision: 1,
                    },
                    enabled: true,
                    discovery: DiscoveryPatch {
                        recurring_item_limit: Some(n(3)),
                        ..DiscoveryPatch::default()
                    },
                },
            )
            .await
            .unwrap()
            .snapshot;
        let cycle = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("fixture-policy-cycle").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        owner.shutdown().await.unwrap();
        RecurringCyclePolicyInput {
            cycle: cycle.id,
            interest: interest.interest.id,
            revision: 1,
            purpose: RecurringCyclePurpose::Recurring,
            alias: None,
            context: context(),
        }
    });
    (scope, input)
}
fn prepared_fixture() -> (
    tempfile::TempDir,
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    RecurringCyclePolicyInput,
) {
    let root = tempfile::tempdir().unwrap();
    let (scope, input) = seed_fixture(root.path());
    (root, scope, input)
}
#[test]
fn policy_binding_checks_fresh_independent_budgets_and_preserves_one_initial_backfill_across_disable_resume()
 {
    let (root, scope, input) = prepared_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let mut tight = input;
        tight.context.discovery_bounds.max_recurring_items = 2;
        assert_eq!(
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, tight)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidRecurringPolicy)
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap(),
            None
        );
        let mut wrong = input;
        wrong.purpose = RecurringCyclePurpose::InitialBackfill;
        assert_eq!(
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, wrong)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidRecurringPolicy)
        );
        let backfill = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("first-policy-backfill").unwrap(),
                n(1),
            )
            .await
            .unwrap()
            .cycle;
        let mut initial = wrong;
        initial.cycle = backfill.id;
        initial.context.operation_discovery.initial_backfill = Some(InitialBackfill::Disabled);
        assert_eq!(
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, initial)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidRecurringPolicy)
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(scope.principal, scope.library, true, backfill.id)
                .await
                .unwrap(),
            None
        );
        initial.context = input.context;
        let first = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, initial)
            .await
            .unwrap()
            .snapshot;
        assert_eq!(
            first.explanation.policy.initial_backfill,
            InitialBackfill::MostRecentObserved {
                selection_limit: n(16),
                admission_limit: n(1)
            }
        );
        assert_eq!(first.purpose, RecurringCyclePurpose::InitialBackfill);
        let recurring = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .snapshot;
        assert_eq!(recurring.explanation.policy.recurring_item_limit, n(3));
        assert_ne!(first.cycle, recurring.cycle);
        let old = c
            .inspect_recurring_interest(scope.principal, scope.library, true, input.interest, 1)
            .await
            .unwrap()
            .unwrap();
        let mut desired = RecurringInterestInput {
            source: old.interest.source,
            profile: old.profile,
            enabled: false,
            discovery: old.discovery,
        };
        let key = RecurringInterestKey::parse("fixture-policy-interest").unwrap();
        c.revise_recurring_interest(scope.principal, scope.library, true, &key, 1, &desired)
            .await
            .unwrap();
        desired.enabled = true;
        c.revise_recurring_interest(scope.principal, scope.library, true, &key, 2, &desired)
            .await
            .unwrap();
        let other = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("no-reset-backfill").unwrap(),
                n(1),
            )
            .await
            .unwrap()
            .cycle;
        let mut duplicate = initial;
        duplicate.cycle = other.id;
        duplicate.revision = 3;
        assert_eq!(
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, duplicate)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyConflict)
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(scope.principal, scope.library, true, other.id)
                .await
                .unwrap(),
            None
        );
        let recovered = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, initial)
            .await
            .unwrap();
        assert!(recovered.replayed);
        assert_eq!(recovered.snapshot, first);
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn policy_binding_requires_current_enabled_exact_scope_and_refuses_retroactive_manual_page_attribution()
 {
    use taviolo_runtime::persistence::{
        acquisitions::{
            DiscoveryCycleId, DiscoveryCycleSourceInput, DiscoveryPageEnd, DiscoveryPageInput,
            DiscoveryPageKey,
        },
        recurring_interests::RecurringInterestId,
    };
    let (root, a, input) = prepared_fixture();
    let b = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("other-cycle-policy-owner").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(b.principal, b.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_recurring_cycle_policy(b.principal, b.library, true, input.cycle)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.bind_recurring_cycle_policy(b.principal, b.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyNotFound)
        );
        let mut unknown = input;
        unknown.interest = RecurringInterestId::from_u64(9999).unwrap();
        assert_eq!(
            c.bind_recurring_cycle_policy(a.principal, a.library, true, unknown)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyNotFound)
        );
        unknown = input;
        unknown.cycle = DiscoveryCycleId::from_u64(9999).unwrap();
        assert_eq!(
            c.bind_recurring_cycle_policy(a.principal, a.library, true, unknown)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleNotFound)
        );
        let original = c
            .inspect_recurring_interest(a.principal, a.library, true, input.interest, 1)
            .await
            .unwrap()
            .unwrap();
        let key = RecurringInterestKey::parse("fixture-policy-interest").unwrap();
        let mut desired = RecurringInterestInput {
            source: original.interest.source,
            profile: original.profile,
            enabled: false,
            discovery: original.discovery,
        };
        c.revise_recurring_interest(a.principal, a.library, true, &key, 1, &desired)
            .await
            .unwrap();
        assert_eq!(
            c.bind_recurring_cycle_policy(a.principal, a.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyConflict)
        );
        let mut disabled = input;
        disabled.revision = 2;
        assert_eq!(
            c.bind_recurring_cycle_policy(a.principal, a.library, true, disabled)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        desired.enabled = true;
        c.revise_recurring_interest(a.principal, a.library, true, &key, 2, &desired)
            .await
            .unwrap();
        let mut current = input;
        current.revision = 3;
        c.bind_discovery_cycle_source(
            a.principal,
            a.library,
            true,
            DiscoveryCycleSourceInput {
                cycle: input.cycle,
                source: desired.source,
                alias: None,
            },
        )
        .await
        .unwrap();
        c.record_discovery_page(
            a.principal,
            a.library,
            true,
            DiscoveryPageInput {
                cycle: input.cycle,
                key: DiscoveryPageKey::parse("already-observed").unwrap(),
                expected_previous: 0,
                observed_at: 100,
                end: DiscoveryPageEnd::Exhausted,
                items: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            c.bind_recurring_cycle_policy(a.principal, a.library, true, current)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringPolicyConflict)
        );
        assert_eq!(
            c.inspect_recurring_cycle_policy(a.principal, a.library, true, input.cycle)
                .await
                .unwrap(),
            None
        );
        let closed = c
            .open_discovery_cycle(
                a.principal,
                a.library,
                true,
                &DiscoveryCycleKey::parse("closed-policy-cycle").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        c.close_discovery_cycle(a.principal, a.library, true, closed.id)
            .await
            .unwrap();
        current.cycle = closed.id;
        assert_eq!(
            c.bind_recurring_cycle_policy(a.principal, a.library, true, current)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleClosed)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn reserved_policy_cycles_reject_manual_pages_and_admissions_before_key_access_while_legacy_cycles_remain_usable()
 {
    use taviolo_runtime::persistence::acquisitions::{
        AcquisitionKey, DiscoveryCycleSourceInput, DiscoveryHttpItem, DiscoveryItemKey,
        DiscoveryPageEnd, DiscoveryPageInput, DiscoveryPageKey, HttpAcquisitionRequest, SourceUri,
    };
    let (root, scope, input) = prepared_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let saved = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .snapshot;
        let page = DiscoveryPageInput {
            cycle: input.cycle,
            key: DiscoveryPageKey::parse("partial-page").unwrap(),
            expected_previous: 0,
            observed_at: 100,
            end: DiscoveryPageEnd::Exhausted,
            items: Vec::new(),
        };
        assert_eq!(
            c.record_discovery_page(scope.principal, scope.library, true, page)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringCycleInterface)
        );
        assert_eq!(
            c.inspect_discovery_page_head(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringCycleInterface)
        );
        let item = DiscoveryHttpItem {
            cycle: input.cycle,
            item_key: DiscoveryItemKey::parse("partial-item").unwrap(),
            request_key: AcquisitionKey::parse("partial-request").unwrap(),
            request: HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.invalid/partial-policy".to_owned()).unwrap(),
                100,
                2,
            )
            .unwrap(),
        };
        assert_eq!(
            c.admit_discovery_http_item(scope.principal, scope.library, true, item, n(8))
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringCycleInterface)
        );
        let cycle = c
            .inspect_discovery_cycle(scope.principal, scope.library, true, input.cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cycle.admitted, 0);
        assert!(!cycle.closed);
        assert_eq!(
            c.inspect_recurring_cycle_policy(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap(),
            Some(saved.clone())
        );
        assert!(!root.path().join("acquisition.key").exists());
        let legacy = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("legacy-policy-neighbour").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_discovery_cycle_source(
            scope.principal,
            scope.library,
            true,
            DiscoveryCycleSourceInput {
                cycle: legacy.id,
                source: saved.binding.source,
                alias: None,
            },
        )
        .await
        .unwrap();
        let old = c
            .record_discovery_page(
                scope.principal,
                scope.library,
                true,
                DiscoveryPageInput {
                    cycle: legacy.id,
                    key: DiscoveryPageKey::parse("legacy-page").unwrap(),
                    expected_previous: 0,
                    observed_at: 100,
                    end: DiscoveryPageEnd::Exhausted,
                    items: Vec::new(),
                },
            )
            .await
            .unwrap();
        assert_eq!(old.page.reference.cycle, legacy.id);
        assert_eq!(
            c.inspect_discovery_page_head(scope.principal, scope.library, true, legacy.id)
                .await
                .unwrap(),
            Some(old.page)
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
fn policy_counts(root: &std::path::Path) -> (i64, i64, i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let counts=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_cycle_policies),(SELECT count(*) FROM discovery_cycle_sources),(SELECT count(*) FROM policy_fixture_observations),(SELECT count(*) FROM discovery_pages),(SELECT count(*) FROM acquisition_jobs)").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        counts
    })
}
#[test]
fn failed_and_ignored_policy_or_source_writes_roll_back_the_complete_snapshot_binding_and_observer_effects()
 {
    for table in ["discovery_cycle_sources", "recurring_cycle_policies"] {
        for mode in ["failed", "ignored"] {
            let (root, scope, input) = prepared_fixture();
            fixture_sql(
                root.path(),
                "CREATE TABLE policy_fixture_observations(value INTEGER NOT NULL)".to_owned(),
            );
            let action = if mode == "failed" {
                "RAISE(FAIL,'owned policy fixture')"
            } else {
                "RAISE(IGNORE)"
            };
            fixture_sql(
                root.path(),
                format!(
                    "CREATE TRIGGER policy_write_fixture BEFORE INSERT ON {table} BEGIN INSERT INTO policy_fixture_observations VALUES(1); SELECT {action}; END"
                ),
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                assert_eq!(
                    c.bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                        .await,
                    Err(RequestError::Operation(if mode == "failed" {
                        AcquisitionError::Storage
                    } else {
                        AcquisitionError::Integrity
                    }))
                );
                assert_eq!(
                    c.inspect_recurring_cycle_policy(
                        scope.principal,
                        scope.library,
                        true,
                        input.cycle
                    )
                    .await
                    .unwrap(),
                    None
                );
                assert_eq!(
                    c.inspect_discovery_cycle_source(
                        scope.principal,
                        scope.library,
                        true,
                        input.cycle
                    )
                    .await
                    .unwrap(),
                    None
                );
                owner.shutdown().await.unwrap();
            });
            assert_eq!(policy_counts(root.path()), (0, 0, 0, 0, 0));
            fixture_sql(root.path(), "DROP TRIGGER policy_write_fixture".to_owned());
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                let saved = c
                    .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                let replay = c
                    .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                    .await
                    .unwrap();
                assert!(replay.replayed);
                assert_eq!(replay.snapshot, saved.snapshot);
                owner.shutdown().await.unwrap();
            });
            assert_eq!(policy_counts(root.path()), (1, 1, 0, 0, 0));
            assert!(!root.path().join("acquisition.key").exists());
        }
    }
}
#[test]
fn deferred_policy_commit_is_unknown_and_reopens_without_a_partial_source_or_snapshot_before_identical_retry()
 {
    for prebound in [false, true] {
        let (root, scope, input) = prepared_fixture();
        if prebound {
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                use taviolo_runtime::persistence::acquisitions::DiscoveryCycleSourceInput;
                let c = owner.client();
                let interest = c
                    .inspect_recurring_interest(
                        scope.principal,
                        scope.library,
                        true,
                        input.interest,
                        1,
                    )
                    .await
                    .unwrap()
                    .unwrap();
                c.bind_discovery_cycle_source(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoveryCycleSourceInput {
                        cycle: input.cycle,
                        source: interest.interest.source,
                        alias: None,
                    },
                )
                .await
                .unwrap();
                owner.shutdown().await.unwrap();
            });
        }
        fixture_sql(root.path(),"CREATE TABLE policy_fixture_observations(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED)".to_owned());
        fixture_sql(root.path(),"CREATE TRIGGER policy_write_fixture AFTER INSERT ON recurring_cycle_policies BEGIN INSERT INTO policy_fixture_observations VALUES(9223372036854775807); END".to_owned());
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                    .await,
                Err(RequestError::Operation(AcquisitionError::OutcomeUnknown))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(
            policy_counts(root.path()),
            (0, i64::from(prebound), 0, 0, 0)
        );
        fixture_sql(root.path(), "DROP TRIGGER policy_write_fixture".to_owned());
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.inspect_recurring_cycle_policy(scope.principal, scope.library, true, input.cycle)
                    .await
                    .unwrap(),
                None
            );
            let saved = c
                .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                .await
                .unwrap();
            assert!(!saved.replayed);
            let repeated = c
                .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
                .await
                .unwrap();
            assert!(repeated.replayed);
            assert_eq!(repeated.snapshot, saved.snapshot);
            owner.shutdown().await.unwrap();
        });
        assert_eq!(policy_counts(root.path()), (1, 1, 0, 0, 0));
        assert!(!root.path().join("acquisition.key").exists());
    }
}
#[test]
fn cycle_policy_keeps_exact_historical_alias_provenance_and_never_retargets_the_interest_after_rebinding()
 {
    use taviolo_runtime::persistence::acquisitions::{
        DiscoverySourceAliasInput, DiscoverySourceAliasKey,
    };
    let (root, scope, mut input) = prepared_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let interest = c
            .inspect_recurring_interest(scope.principal, scope.library, true, input.interest, 1)
            .await
            .unwrap()
            .unwrap();
        let namespace = DiscoverySourceNamespace::parse("fixture-policy-account").unwrap();
        let alias = DiscoverySourceAliasKey::parse("moving-policy-source").unwrap();
        let first_alias = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: namespace.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(interest.interest.source),
                    observed_at: 100,
                },
            )
            .await
            .unwrap()
            .alias
            .reference;
        input.alias = Some(first_alias);
        let saved = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .snapshot;
        assert_eq!(saved.binding.alias, Some(first_alias));
        let other = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &DiscoverySourceIdentifier::parse("other-policy-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let rebound = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace,
                    alias,
                    expected_revision: 1,
                    target: Some(other),
                    observed_at: 200,
                },
            )
            .await
            .unwrap()
            .alias
            .reference;
        let recovered = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(recovered.replayed);
        assert_eq!(recovered.snapshot, saved);
        assert_eq!(
            c.inspect_recurring_cycle_policy(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap(),
            Some(saved.clone())
        );
        let cycle = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("wrong-alias-policy-cycle").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        let mut wrong = input;
        wrong.cycle = cycle.id;
        wrong.alias = Some(rebound);
        assert_eq!(
            c.bind_recurring_cycle_policy(scope.principal, scope.library, true, wrong)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::SourceConflict)
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(scope.principal, scope.library, true, cycle.id)
                .await
                .unwrap(),
            None
        );
        wrong.alias = Some(first_alias);
        let historical = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, wrong)
            .await
            .unwrap()
            .snapshot;
        assert_eq!(historical.binding.source, interest.interest.source);
        assert_eq!(historical.binding.alias, Some(first_alias));
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn native_policy_constraints_bind_scope_source_budget_body_and_retention_and_refuse_partial_legacy_journals()
 {
    use sqlx::{ConnectOptions, Connection};
    use taviolo_runtime::persistence::acquisitions::{
        AcquisitionKey, DiscoveryCycleSourceInput, HttpAcquisitionRequest, SourceUri,
    };
    let (root, a, input) = prepared_fixture();
    let b = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("native-policy-other").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (saved, other, foreign, initial, duplicate, job) = block_on(async {
        let c = owner.client();
        let saved = c
            .bind_recurring_cycle_policy(a.principal, a.library, true, input)
            .await
            .unwrap()
            .snapshot;
        let other = c
            .open_discovery_cycle(
                a.principal,
                a.library,
                true,
                &DiscoveryCycleKey::parse("native-unplanned-policy").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_discovery_cycle_source(
            a.principal,
            a.library,
            true,
            DiscoveryCycleSourceInput {
                cycle: other.id,
                source: saved.binding.source,
                alias: None,
            },
        )
        .await
        .unwrap();
        c.grant_local_action(b.principal, b.library, Action::CreateJob)
            .await
            .unwrap();
        let foreign_source = c
            .register_discovery_source(
                b.principal,
                b.library,
                true,
                &DiscoverySourceNamespace::parse("foreign-native-account").unwrap(),
                &DiscoverySourceIdentifier::parse("foreign-native-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let foreign = c
            .open_discovery_cycle(
                b.principal,
                b.library,
                true,
                &DiscoveryCycleKey::parse("foreign-policy-cycle").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_discovery_cycle_source(
            b.principal,
            b.library,
            true,
            DiscoveryCycleSourceInput {
                cycle: foreign.id,
                source: foreign_source,
                alias: None,
            },
        )
        .await
        .unwrap();
        let initial = c
            .open_discovery_cycle(
                a.principal,
                a.library,
                true,
                &DiscoveryCycleKey::parse("native-first-backfill").unwrap(),
                n(1),
            )
            .await
            .unwrap()
            .cycle;
        let mut first = input;
        first.cycle = initial.id;
        first.purpose = RecurringCyclePurpose::InitialBackfill;
        c.bind_recurring_cycle_policy(a.principal, a.library, true, first)
            .await
            .unwrap();
        let duplicate = c
            .open_discovery_cycle(
                a.principal,
                a.library,
                true,
                &DiscoveryCycleKey::parse("native-duplicate-backfill").unwrap(),
                n(1),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_discovery_cycle_source(
            a.principal,
            a.library,
            true,
            DiscoveryCycleSourceInput {
                cycle: duplicate.id,
                source: saved.binding.source,
                alias: None,
            },
        )
        .await
        .unwrap();
        let job = c
            .admit_http_acquisition(
                a.principal,
                a.library,
                true,
                &AcquisitionKey::parse("owned-unbound-policy-job").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/native-policy-test".to_owned())
                        .unwrap(),
                    100,
                    2,
                )
                .unwrap(),
                n(8),
            )
            .await
            .unwrap()
            .record
            .id;
        owner.shutdown().await.unwrap();
        (saved, other, foreign, initial, duplicate, job)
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
        let id = input.cycle.get();
        let target = other.id.get();
        let base = format!(
            "INSERT INTO recurring_cycle_policies(cycle_id,interest_id,interest_revision,purpose,item_limit,schema_version,payload,recorded_at) SELECT {target},interest_id,interest_revision,purpose,item_limit,schema_version,payload,recorded_at FROM recurring_cycle_policies WHERE cycle_id={id}"
        );
        let invalid = vec![
            format!("UPDATE recurring_cycle_policies SET payload=payload WHERE cycle_id={id}"),
            format!("DELETE FROM recurring_cycle_policies WHERE cycle_id={id}"),
            format!(
                "INSERT OR REPLACE INTO recurring_cycle_policies SELECT * FROM recurring_cycle_policies WHERE cycle_id={id}"
            ),
            base.replace(
                &format!("SELECT {target},"),
                &format!("SELECT {},", foreign.id.get()),
            ),
            base.replace(
                ",purpose,item_limit,schema_version,payload,recorded_at FROM",
                ",2,item_limit,schema_version,payload,recorded_at FROM",
            ),
            base.replace(
                ",purpose,item_limit,schema_version,payload,recorded_at FROM",
                ",purpose,4,schema_version,payload,recorded_at FROM",
            ),
            base.replace(
                ",purpose,item_limit,schema_version,payload,recorded_at FROM",
                ",purpose,item_limit,2,payload,recorded_at FROM",
            ),
            base.replace(",payload,recorded_at FROM", ",zeroblob(0),recorded_at FROM"),
            base.replace(
                ",payload,recorded_at FROM",
                ",zeroblob(8193),recorded_at FROM",
            ),
            base.replace(",payload,recorded_at FROM", ",payload,-1 FROM"),
            base.replace(
                &format!("SELECT {target},interest_id,interest_revision"),
                &format!("SELECT {target},0,interest_revision"),
            ),
            base.replace(
                &format!("SELECT {target},interest_id,interest_revision"),
                &format!("SELECT {target},interest_id,9999"),
            ),
            format!(
                "INSERT INTO recurring_cycle_policies(cycle_id,interest_id,interest_revision,purpose,item_limit,schema_version,payload,recorded_at) SELECT {},interest_id,interest_revision,purpose,item_limit,schema_version,payload,recorded_at FROM recurring_cycle_policies WHERE cycle_id={}",
                duplicate.id.get(),
                initial.id.get()
            ),
        ];
        for (index, query) in invalid.into_iter().enumerate() {
            assert!(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                    .build()
                    .execute(&mut c)
                    .await
                    .is_err(),
                "native policy constraint {index} was accepted"
            );
        }
        sqlx::query("INSERT INTO discovery_page_heads(cycle_id) VALUES(?)")
            .bind(id as i64)
            .execute(&mut c)
            .await
            .unwrap();
        assert!(sqlx::query("INSERT INTO discovery_pages(cycle_id,sequence,page_key,observed_at,page_end,item_count) VALUES(?,1,'partial-native-page',100,1,0)").bind(id as i64).execute(&mut c).await.is_err());
        assert!(sqlx::query("INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) VALUES(?,'partial-native-item',1,?)").bind(id as i64).bind(job.get() as i64).execute(&mut c).await.is_err());
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT admitted FROM discovery_cycles WHERE id=?")
                .bind(id as i64)
                .fetch_one(&mut c)
                .await
                .unwrap(),
            0
        );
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
        "CREATE TABLE policy_fixture_observations(value INTEGER NOT NULL)".to_owned(),
    );
    assert_eq!(policy_counts(root.path()), (2, 5, 0, 0, 1));
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .inspect_recurring_cycle_policy(a.principal, a.library, true, input.cycle)
                .await
                .unwrap(),
            Some(saved)
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
#[ignore = "owned child for recurring-cycle policy process recovery"]
fn recurring_cycle_policy_recovery_child() {
    use std::io::{Read, Write};
    let root = std::path::PathBuf::from(
        std::env::var_os("TAVIOLO_POLICY_TEST_ROOT").expect("owned fixture root"),
    );
    assert_eq!(
        std::fs::read(root.join("cycle-policy-process-fixture")).unwrap(),
        b"owned synthetic cycle policy recovery"
    );
    let (scope, input) = seed_fixture(&root);
    let owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let saved = owner
            .client()
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.snapshot.explanation.policy.recurring_item_limit, n(3));
        print!("\nCYCLE-POLICY-DURABLE\n");
        std::io::stdout().flush().unwrap();
        let _ = std::io::stdin().read(&mut [0]);
        drop(owner);
    });
}
#[test]
fn original_cycle_policy_and_source_recover_after_owned_process_kill_and_later_interest_profile_heads_and_closure()
 {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("cycle-policy-process-fixture"),
        b"owned synthetic cycle policy recovery",
    )
    .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "recurring_cycle_policy_recovery_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("TAVIOLO_POLICY_TEST_ROOT", root.path())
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
            if line.trim_end() == "CYCLE-POLICY-DURABLE" {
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
        "owned cycle-policy child failed before commit evidence: {}",
        String::from_utf8_lossy(&errors)
    );
    assert!(killed.is_ok() && !status.success());
    let (scope, input) = seed_fixture(root.path());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let original = block_on(async {
        let c = owner.client();
        let original = c
            .inspect_recurring_cycle_policy(scope.principal, scope.library, true, input.cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.interest.revision, 1);
        assert_eq!(original.context, input.context);
        assert_eq!(original.explanation.policy.recurring_item_limit, n(3));
        let mut changed = DiscoveryProfileInput {
            parallelism: NonZeroU16::new(4),
            parent: None,
            discovery: original.explanation.snapshot.discovery,
        };
        changed.discovery.cadence = Some(DiscoveryCadence {
            interval_seconds: n(600),
            catch_up: IntervalCatchUp::All,
        });
        c.revise_discovery_profile(
            scope.library,
            &ProfileKey::parse("fixture-policy").unwrap(),
            1,
            &changed,
        )
        .await
        .unwrap();
        c.revise_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &RecurringInterestKey::parse("fixture-policy-interest").unwrap(),
            1,
            &RecurringInterestInput {
                source: original.binding.source,
                profile: ProfileParent {
                    key: ProfileKey::parse("fixture-policy").unwrap(),
                    revision: 2,
                },
                enabled: false,
                discovery: original.interest.discovery,
            },
        )
        .await
        .unwrap();
        c.close_discovery_cycle(scope.principal, scope.library, true, input.cycle)
            .await
            .unwrap();
        let recovered = c
            .bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(recovered.replayed);
        assert_eq!(recovered.snapshot, original);
        assert_eq!(
            c.inspect_recurring_cycle_policy(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap(),
            Some(original.clone())
        );
        owner.shutdown().await.unwrap();
        original
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_cycle_policy(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap(),
            Some(original)
        );
        assert!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap()
                .unwrap()
                .closed
        );
        owner.shutdown().await.unwrap();
    });
    fixture_sql(
        root.path(),
        "CREATE TABLE policy_fixture_observations(value INTEGER NOT NULL)".to_owned(),
    );
    assert_eq!(policy_counts(root.path()), (1, 1, 0, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}
