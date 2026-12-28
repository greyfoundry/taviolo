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
        AcquisitionError, AcquisitionKey, DiscoveryCycleKey, DiscoveryEligibility,
        DiscoveryPageEnd, DiscoveryPageKey, DiscoverySourceIdentifier, DiscoverySourceNamespace,
        HttpAcquisitionRequest, RecurringAdmissionLimits, RecurringCyclePolicyInput,
        RecurringCyclePurpose, RecurringHttpItem, RecurringPageInput, RecurringPageItemInput,
        SourceUri,
    },
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{DiscoveryProfileInput, ProfileKey, ProfileParent, ProfileResolutionContext},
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
fn six_canonical_candidates_four_original_charges_keep_two_pending_across_reopen_and_a_later_cycle_without_rediscovery()
 {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("recurring-pending-six-four").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (interest, observations, original_page, first_cycle) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("pending-owned-account").unwrap(),
                &DiscoverySourceIdentifier::parse("pending-owned-channel").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let key = ProfileKey::parse("pending-policy").unwrap();
        let desired = DiscoveryProfileInput {
            parallelism: NonZeroU16::new(2),
            parent: None,
            discovery: DiscoveryPatch {
                recurring_item_limit: Some(n(4)),
                order: Some(CandidateOrder::OldestObserved),
                ..DiscoveryPatch::default()
            },
        };
        c.revise_discovery_profile(scope.library, &key, 0, &desired)
            .await
            .unwrap();
        let interest = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("pending-interest").unwrap(),
                0,
                &RecurringInterestInput {
                    source,
                    profile: ProfileParent { key, revision: 1 },
                    enabled: true,
                    discovery: DiscoveryPatch::default(),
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
                &DiscoveryCycleKey::parse("pending-first-cycle").unwrap(),
                n(4),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_recurring_cycle_policy(
            scope.principal,
            scope.library,
            true,
            RecurringCyclePolicyInput {
                cycle: cycle.id,
                interest: interest.interest.id,
                revision: 1,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: context(),
            },
        )
        .await
        .unwrap();
        let input = RecurringPageInput {
            cycle: cycle.id,
            key: DiscoveryPageKey::parse("six-actual-observations").unwrap(),
            expected_previous: 0,
            observed_at: 123,
            end: DiscoveryPageEnd::Exhausted,
            items: (1..=6)
                .map(|i| RecurringPageItemInput {
                    identifier:
                        taviolo_runtime::persistence::catalogue::SourceItemIdentifier::parse(
                            &format!("owned-native-item-{i}"),
                        )
                        .unwrap(),
                    eligibility: DiscoveryEligibility::Eligible,
                    published_at: None,
                })
                .collect(),
        };
        let saved = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, input.clone())
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.page.observations.len(), 6);
        assert_eq!(saved.page.candidates.len(), 6);
        assert!(
            saved
                .page
                .observations
                .iter()
                .all(|o| o.published_at.is_none())
        );
        let pending = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 6);
        assert!(pending.next.is_none());
        let observations = saved.page.observations.clone();
        let limits = RecurringAdmissionLimits {
            max_pending: n(16),
            discovery_bounds: context().discovery_bounds,
            parallelism_ceiling: NonZeroU16::new(8).unwrap(),
        };
        for (index, o) in observations.iter().take(4).enumerate() {
            let request = || RecurringHttpItem {
                cycle: cycle.id,
                item: o.item,
                identity: o.identity,
                request_key: AcquisitionKey::parse(&format!("recurring-owned-request-{index}"))
                    .unwrap(),
                request: HttpAcquisitionRequest::new(
                    SourceUri::from_owned(format!("https://fixture.invalid/owned-pending/{index}"))
                        .unwrap(),
                    100,
                    2,
                )
                .unwrap(),
            };
            let new = c
                .admit_recurring_http_item(scope.principal, scope.library, true, request(), limits)
                .await
                .unwrap();
            assert!(!new.replayed);
            assert_eq!(new.charge.item, o.item);
            assert_eq!(new.charge.identity, o.identity);
            assert_eq!(new.charge.cycle, cycle.id);
            assert_eq!(new.charge.ordinal.get(), (index + 1) as u32);
            let retry = c
                .admit_recurring_http_item(scope.principal, scope.library, true, request(), limits)
                .await
                .unwrap();
            assert!(retry.replayed);
            assert_eq!(retry.charge, new.charge);
            assert_eq!(retry.record, new.record);
        }
        let fifth = &observations[4];
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                RecurringHttpItem {
                    cycle: cycle.id,
                    item: fifth.item,
                    identity: fifth.identity,
                    request_key: AcquisitionKey::parse("recurring-owned-request-4").unwrap(),
                    request: HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/owned-pending/4".into())
                            .unwrap(),
                        100,
                        2
                    )
                    .unwrap()
                },
                limits
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::CycleBudgetExhausted
            ))
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, cycle.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            4
        );
        c.close_discovery_cycle(scope.principal, scope.library, true, cycle.id)
            .await
            .unwrap();
        let replay = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, input.clone())
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.page.observations, observations);
        assert_eq!(
            replay
                .page
                .candidates
                .iter()
                .filter(|v| v.cycle_admission.is_some())
                .count(),
            4
        );
        owner.shutdown().await.unwrap();
        (interest, observations, input, cycle.id)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let pending = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            pending.items.iter().map(|v| v.item).collect::<Vec<_>>(),
            observations[4..].iter().map(|o| o.item).collect::<Vec<_>>()
        );
        let cycle = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("pending-later-cycle").unwrap(),
                n(4),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_recurring_cycle_policy(
            scope.principal,
            scope.library,
            true,
            RecurringCyclePolicyInput {
                cycle: cycle.id,
                interest: interest.interest.id,
                revision: 1,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: context(),
            },
        )
        .await
        .unwrap();
        let limits = RecurringAdmissionLimits {
            max_pending: n(16),
            discovery_bounds: context().discovery_bounds,
            parallelism_ceiling: NonZeroU16::new(8).unwrap(),
        };
        for (offset, o) in observations.iter().skip(4).enumerate() {
            let index = offset + 4;
            let saved = c
                .admit_recurring_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    RecurringHttpItem {
                        cycle: cycle.id,
                        item: o.item,
                        identity: o.identity,
                        request_key: AcquisitionKey::parse(&format!(
                            "recurring-owned-request-{index}"
                        ))
                        .unwrap(),
                        request: HttpAcquisitionRequest::new(
                            SourceUri::from_owned(format!(
                                "https://fixture.invalid/owned-pending/{index}"
                            ))
                            .unwrap(),
                            100,
                            2,
                        )
                        .unwrap(),
                    },
                    limits,
                )
                .await
                .unwrap();
            assert!(!saved.replayed);
            assert_eq!(saved.charge.cycle, cycle.id);
            assert_eq!(saved.charge.ordinal.get(), (offset + 1) as u32);
        }
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, first_cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            4
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, cycle.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            2
        );
        assert!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap()
            )
            .await
            .unwrap()
            .items
            .is_empty()
        );
        let old = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, original_page)
            .await
            .unwrap();
        assert!(old.replayed);
        assert_eq!(old.page.observations, observations);
        assert_eq!(
            old.page
                .candidates
                .iter()
                .filter(|v| v.cycle_admission.is_some())
                .count(),
            4
        );
        owner.shutdown().await.unwrap();
    });
}

fn seed(
    root: &std::path::Path,
    patch: DiscoveryPatch,
) -> (
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    RecurringCyclePolicyInput,
    RecurringInterestInput,
) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("pending-fixture").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    let (input, desired) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("pending-account").unwrap(),
                &DiscoverySourceIdentifier::parse("pending-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let key = ProfileKey::parse("pending-fixture-profile").unwrap();
        let mut choices = DiscoveryPatch {
            recurring_item_limit: Some(n(4)),
            ..DiscoveryPatch::default()
        };
        if patch.cadence.is_some() {
            choices.cadence = patch.cadence
        }
        if patch.recurring_item_limit.is_some() {
            choices.recurring_item_limit = patch.recurring_item_limit
        }
        if patch.initial_backfill.is_some() {
            choices.initial_backfill = patch.initial_backfill
        }
        if patch.order.is_some() {
            choices.order = patch.order
        }
        c.revise_discovery_profile(
            scope.library,
            &key,
            0,
            &DiscoveryProfileInput {
                parallelism: NonZeroU16::new(2),
                parent: None,
                discovery: choices,
            },
        )
        .await
        .unwrap();
        let desired = RecurringInterestInput {
            source,
            profile: ProfileParent { key, revision: 1 },
            enabled: true,
            discovery: DiscoveryPatch::default(),
        };
        let interest = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("pending-fixture-interest").unwrap(),
                0,
                &desired,
            )
            .await
            .unwrap()
            .snapshot;
        let cycle = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("pending-fixture-cycle").unwrap(),
                n(4),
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
        c.bind_recurring_cycle_policy(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        (input, desired)
    });
    (scope, input, desired)
}
fn observed(
    cycle: taviolo_runtime::persistence::acquisitions::DiscoveryCycleId,
    name: &str,
    previous: u64,
    end: DiscoveryPageEnd,
    items: &[(&str, DiscoveryEligibility, Option<i64>)],
) -> RecurringPageInput {
    RecurringPageInput {
        cycle,
        key: DiscoveryPageKey::parse(name).unwrap(),
        expected_previous: previous,
        observed_at: 123 + previous as i64,
        end,
        items: items
            .iter()
            .map(|(id, eligibility, published_at)| RecurringPageItemInput {
                identifier: taviolo_runtime::persistence::catalogue::SourceItemIdentifier::parse(
                    id,
                )
                .unwrap(),
                eligibility: *eligibility,
                published_at: *published_at,
            })
            .collect(),
    }
}
fn limits() -> RecurringAdmissionLimits {
    RecurringAdmissionLimits {
        max_pending: n(16),
        discovery_bounds: context().discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}
fn http(
    cycle: taviolo_runtime::persistence::acquisitions::DiscoveryCycleId,
    o: &taviolo_runtime::persistence::acquisitions::RecurringPageObservation,
    index: u32,
) -> RecurringHttpItem {
    RecurringHttpItem {
        cycle,
        item: o.item,
        identity: o.identity,
        request_key: AcquisitionKey::parse(&format!("pending-request-{index}")).unwrap(),
        request: HttpAcquisitionRequest::new(
            SourceUri::from_owned(format!("https://fixture.invalid/pending/{index}")).unwrap(),
            100,
            2,
        )
        .unwrap(),
    }
}
#[test]
fn reviewed_aliases_keep_every_raw_observation_one_logical_candidate_and_independent_identity_eligibility_without_withdrawal()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, input, desired) = seed(root.path(), DiscoveryPatch::default());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let canonical = block_on(async {
        let r = owner
            .client()
            .register_source_item(
                scope.principal,
                scope.library,
                true,
                desired.source,
                &taviolo_runtime::persistence::catalogue::SourceItemIdentifier::parse("alias-A")
                    .unwrap(),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        r
    });
    {
        use sqlx::{ConnectOptions, Connection};
        let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            let alias:i64=sqlx::query_scalar("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES(?,?,'pending-account','alias-B',?,0) RETURNING id").bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(canonical.item.id.get() as i64).fetch_one(&mut c).await.unwrap();
            sqlx::query("INSERT INTO catalogue_source_items(source_id,identity_id,registered_at) VALUES(?,?,0)").bind(desired.source.get() as i64).bind(alias).execute(&mut c).await.unwrap();
            c.close().await.unwrap();
        });
    }
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let original = observed(
            input.cycle,
            "aliases-original",
            0,
            DiscoveryPageEnd::More,
            &[
                ("alias-A", DiscoveryEligibility::Eligible, None),
                ("alias-B", DiscoveryEligibility::Ineligible, Some(0)),
            ],
        );
        let saved = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, original.clone())
            .await
            .unwrap();
        assert_eq!(saved.page.observations.len(), 2);
        assert_eq!(saved.page.candidates.len(), 1);
        assert_eq!(saved.page.observations[0].item, canonical.item.id);
        assert_eq!(saved.page.observations[1].item, canonical.item.id);
        assert_ne!(
            saved.page.observations[0].identity,
            saved.page.observations[1].identity
        );
        assert_eq!(
            saved.page.candidates[0].eligibility,
            DiscoveryEligibility::Eligible
        );
        let first = c
            .inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                input.interest,
                canonical.item.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.first_observation.ordinal.get(), 1);
        assert_eq!(first.last_observation.ordinal.get(), 2);
        for (previous, key, id, state, aggregate) in [
            (
                1,
                "a-ineligible",
                "alias-A",
                DiscoveryEligibility::Ineligible,
                DiscoveryEligibility::Ineligible,
            ),
            (
                2,
                "b-unknown",
                "alias-B",
                DiscoveryEligibility::Undetermined,
                DiscoveryEligibility::Undetermined,
            ),
            (
                3,
                "b-eligible",
                "alias-B",
                DiscoveryEligibility::Eligible,
                DiscoveryEligibility::Eligible,
            ),
        ] {
            let page = c
                .record_recurring_discovery_page(
                    scope.principal,
                    scope.library,
                    true,
                    observed(
                        input.cycle,
                        key,
                        previous,
                        DiscoveryPageEnd::More,
                        &[(id, state, None)],
                    ),
                )
                .await
                .unwrap();
            assert_eq!(page.page.candidates[0].eligibility, aggregate);
            let now = c
                .inspect_recurring_candidate(
                    scope.principal,
                    scope.library,
                    true,
                    input.interest,
                    canonical.item.id,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(now.position, first.position);
            assert_eq!(now.first_observation, first.first_observation);
            assert_eq!(now.last_observation.page.sequence.get(), previous + 1);
            assert_eq!(now.eligibility, aggregate);
        }
        c.record_recurring_discovery_page(
            scope.principal,
            scope.library,
            true,
            observed(
                input.cycle,
                "empty-exhaustion",
                4,
                DiscoveryPageEnd::Exhausted,
                &[],
            ),
        )
        .await
        .unwrap();
        let pending = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(1).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 1);
        assert!(pending.next.is_none());
        assert_eq!(pending.items[0].eligibility, DiscoveryEligibility::Eligible);
        assert_eq!(pending.items[0].last_observation.page.sequence.get(), 4);
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &saved.page.observations[0], 101),
                limits()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringCandidateUnavailable
            ))
        );
        assert!(!root.path().join("acquisition.key").exists());
        let replay = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, original)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert!(!replay.page.current);
        assert_eq!(replay.page.observations, saved.page.observations);
        assert_eq!(
            replay.page.candidates[0].eligibility,
            DiscoveryEligibility::Eligible
        );
        let second = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("independent-alias-interest").unwrap(),
                0,
                &desired,
            )
            .await
            .unwrap()
            .snapshot;
        let cycle = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("independent-alias-cycle").unwrap(),
                n(4),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_recurring_cycle_policy(
            scope.principal,
            scope.library,
            true,
            RecurringCyclePolicyInput {
                cycle: cycle.id,
                interest: second.interest.id,
                ..input
            },
        )
        .await
        .unwrap();
        c.record_recurring_discovery_page(
            scope.principal,
            scope.library,
            true,
            observed(
                cycle.id,
                "independent-a",
                0,
                DiscoveryPageEnd::Exhausted,
                &[("alias-A", DiscoveryEligibility::Ineligible, None)],
            ),
        )
        .await
        .unwrap();
        assert_eq!(
            c.inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                second.interest.id,
                canonical.item.id
            )
            .await
            .unwrap()
            .unwrap()
            .eligibility,
            DiscoveryEligibility::Ineligible
        );
        assert_eq!(
            c.inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                input.interest,
                canonical.item.id
            )
            .await
            .unwrap()
            .unwrap()
            .eligibility,
            DiscoveryEligibility::Eligible
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn pending_inspection_has_a_finite_highwater_and_current_metadata_without_duplicates_or_cross_scope_exposure()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, input, _) = seed(root.path(), DiscoveryPatch::default());
    let foreign = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("pending-foreign-scope").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(foreign.principal, foreign.library, Action::CreateJob)
            .await
            .unwrap();
        let original = c
            .record_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                observed(
                    input.cycle,
                    "first-six",
                    0,
                    DiscoveryPageEnd::More,
                    &[
                        ("one", DiscoveryEligibility::Eligible, None),
                        ("two", DiscoveryEligibility::Eligible, None),
                        ("three", DiscoveryEligibility::Eligible, None),
                        ("four", DiscoveryEligibility::Eligible, None),
                        ("five", DiscoveryEligibility::Eligible, None),
                        ("six", DiscoveryEligibility::Eligible, None),
                    ],
                ),
            )
            .await
            .unwrap();
        let first = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(2).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(first.items.len(), 2);
        assert!(first.next.is_some());
        c.record_recurring_discovery_page(
            scope.principal,
            scope.library,
            true,
            observed(
                input.cycle,
                "new-and-updated",
                1,
                DiscoveryPageEnd::Exhausted,
                &[
                    ("one", DiscoveryEligibility::Ineligible, None),
                    ("seven", DiscoveryEligibility::Eligible, None),
                    ("eight", DiscoveryEligibility::Eligible, None),
                ],
            ),
        )
        .await
        .unwrap();
        let mut cursor = first.next;
        let mut all = first.items;
        while let Some(position) = cursor {
            let page = c
                .inspect_recurring_pending(
                    scope.principal,
                    scope.library,
                    true,
                    input.interest,
                    Some(position),
                    NonZeroU16::new(2).unwrap(),
                )
                .await
                .unwrap();
            cursor = page.next;
            all.extend(page.items);
            assert!(all.len() <= 6)
        }
        assert_eq!(
            all.iter().map(|v| v.item).collect::<Vec<_>>(),
            original
                .page
                .observations
                .iter()
                .map(|v| v.item)
                .collect::<Vec<_>>()
        );
        let now = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(now.items.len(), 8);
        assert!(now.next.is_none());
        assert_eq!(now.items[0].position, all[0].position);
        assert_eq!(now.items[0].eligibility, DiscoveryEligibility::Ineligible);
        assert_eq!(now.items[0].first_observation, all[0].first_observation);
        assert_eq!(
            c.inspect_recurring_pending(
                foreign.principal,
                foreign.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(2).unwrap()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringPolicyNotFound
            ))
        );
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(2).unwrap()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                original.page.reference
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                original.page.reference
            )
            .await
            .unwrap()
            .unwrap()
            .observations,
            original.page.observations
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn initial_selection_and_admission_budgets_stay_independent_and_fixed_while_fresh_limits_and_disable_gate_only_new_effects()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, input, desired) = seed(
        root.path(),
        DiscoveryPatch {
            initial_backfill: Some(InitialBackfill::MostRecentObserved {
                selection_limit: n(2),
                admission_limit: n(3),
            }),
            ..DiscoveryPatch::default()
        },
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let initial = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("initial-window").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_recurring_cycle_policy(
            scope.principal,
            scope.library,
            true,
            RecurringCyclePolicyInput {
                cycle: initial.id,
                purpose: RecurringCyclePurpose::InitialBackfill,
                ..input
            },
        )
        .await
        .unwrap();
        let body = observed(
            initial.id,
            "initial-four",
            0,
            DiscoveryPageEnd::More,
            &[
                ("one", DiscoveryEligibility::Eligible, None),
                ("two", DiscoveryEligibility::Eligible, None),
                ("three", DiscoveryEligibility::Eligible, None),
                ("four", DiscoveryEligibility::Eligible, None),
            ],
        );
        let page = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, body.clone())
            .await
            .unwrap()
            .page;
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(initial.id, &page.observations[1], 2),
                limits()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringPolicyConflict
            ))
        );
        let mut bad = limits();
        bad.discovery_bounds.max_recent_selection = 1;
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(initial.id, &page.observations[2], 3),
                bad
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::InvalidRecurringPolicy
            ))
        );
        bad = limits();
        bad.discovery_bounds.max_backfill_admissions = 2;
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(initial.id, &page.observations[2], 3),
                bad
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::InvalidRecurringPolicy
            ))
        );
        bad = limits();
        bad.parallelism_ceiling = NonZeroU16::MIN;
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(initial.id, &page.observations[2], 3),
                bad
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::InvalidRecurringPolicy
            ))
        );
        assert!(!root.path().join("acquisition.key").exists());
        let first = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(initial.id, &page.observations[2], 3),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(first.charge.ordinal.get(), 1);
        let later_observation = c
            .record_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                observed(
                    input.cycle,
                    "another-cycle-new-candidate",
                    0,
                    DiscoveryPageEnd::Exhausted,
                    &[("fifth", DiscoveryEligibility::Eligible, None)],
                ),
            )
            .await
            .unwrap()
            .page;
        assert_eq!(
            c.record_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                observed(
                    initial.id,
                    "cannot-refill-window",
                    1,
                    DiscoveryPageEnd::More,
                    &[("fifth", DiscoveryEligibility::Eligible, None)]
                )
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringPolicyConflict
            ))
        );
        let second = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(initial.id, &page.observations[3], 4),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(second.charge.ordinal.get(), 2);
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(initial.id, &page.observations[1], 2),
                limits()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringCandidateUnavailable
            ))
        );
        let pending = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 3);
        assert_eq!(pending.items[0].item, page.observations[0].item);
        assert_eq!(pending.items[1].item, page.observations[1].item);
        assert_eq!(
            pending.items[2].item,
            later_observation.observations[0].item
        );
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(initial.id, &later_observation.observations[0], 5),
                limits()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringCandidateUnavailable
            ))
        );
        let old = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, body)
            .await
            .unwrap();
        assert!(old.replayed);
        assert_eq!(old.page.observations, page.observations);
        c.close_discovery_cycle(scope.principal, scope.library, true, initial.id)
            .await
            .unwrap();
        let recurring = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[0], 1),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(recurring.charge.ordinal.get(), 1);
        let mut disabled = desired.clone();
        disabled.enabled = false;
        c.revise_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &RecurringInterestKey::parse("pending-fixture-interest").unwrap(),
            1,
            &disabled,
        )
        .await
        .unwrap();
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[1], 2),
                limits()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringInterestDisabled
            ))
        );
        bad = limits();
        bad.discovery_bounds.max_recurring_items = 0;
        bad.parallelism_ceiling = NonZeroU16::MIN;
        let replay = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[0], 1),
                bad,
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.charge, recurring.charge);
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[2], 3),
                limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
        c.revise_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &RecurringInterestKey::parse("pending-fixture-interest").unwrap(),
            2,
            &desired,
        )
        .await
        .unwrap();
        let next = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("no-reset-initial").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        assert_eq!(
            c.bind_recurring_cycle_policy(
                scope.principal,
                scope.library,
                true,
                RecurringCyclePolicyInput {
                    cycle: next.id,
                    purpose: RecurringCyclePurpose::InitialBackfill,
                    revision: 3,
                    ..input
                }
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringPolicyConflict
            ))
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, initial.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            2
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            1
        );
        owner.shutdown().await.unwrap();
    });
}

fn raw(root: &std::path::Path, sql: &'static str) {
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
        sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
        c.close().await.unwrap();
    });
}
fn native_counts(root: &std::path::Path) -> (Vec<i64>, Vec<(String, i64)>) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let mut counts = Vec::new();
        for table in [
            "catalogue_items",
            "catalogue_item_identities",
            "catalogue_source_items",
            "discovery_page_heads",
            "discovery_pages",
            "discovery_page_entries",
            "recurring_pages",
            "recurring_observations",
            "recurring_identity_heads",
            "recurring_candidates",
            "recurring_selections",
            "recurring_item_charges",
            "acquisition_jobs",
            "acquisition_inputs",
        ] {
            let query = format!("SELECT count(*) FROM {table}");
            counts.push(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                    .build_query_scalar()
                    .fetch_one(&mut c)
                    .await
                    .unwrap(),
            );
        }
        let sequences = sqlx::query_as("SELECT name,seq FROM sqlite_sequence ORDER BY name")
            .fetch_all(&mut c)
            .await
            .unwrap();
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        c.close().await.unwrap();
        (counts, sequences)
    })
}
macro_rules! page_fault {
    ($table:literal,$condition:literal,$action:literal)=>{concat!("CREATE TABLE pending_fixture_effects(value INTEGER NOT NULL); CREATE TRIGGER pending_fixture_failure BEFORE INSERT ON ",$table," WHEN ",$condition," BEGIN INSERT INTO pending_fixture_effects VALUES(1); ",$action," END;")};
}
#[test]
fn failed_and_ignored_compound_page_writes_roll_back_catalogue_projections_progress_sequences_and_observer_effects()
 {
    let cases = [
        (
            "recurring_pages",
            AcquisitionError::Integrity,
            page_fault!(
                "recurring_pages",
                "1",
                "SELECT RAISE(FAIL,'owned compound page statement fixture');"
            ),
            page_fault!("recurring_pages", "1", "SELECT RAISE(IGNORE);"),
        ),
        (
            "recurring_observations",
            AcquisitionError::Integrity,
            page_fault!(
                "recurring_observations",
                "NEW.ordinal=2",
                "SELECT RAISE(FAIL,'owned compound page statement fixture');"
            ),
            page_fault!(
                "recurring_observations",
                "NEW.ordinal=2",
                "SELECT RAISE(IGNORE);"
            ),
        ),
        (
            "recurring_identity_heads",
            AcquisitionError::Storage,
            page_fault!(
                "recurring_identity_heads",
                "(SELECT count(*) FROM recurring_observations)>=2",
                "SELECT RAISE(FAIL,'owned compound page statement fixture');"
            ),
            page_fault!(
                "recurring_identity_heads",
                "(SELECT count(*) FROM recurring_observations)>=2",
                "SELECT RAISE(IGNORE);"
            ),
        ),
        (
            "recurring_candidates",
            AcquisitionError::Integrity,
            page_fault!(
                "recurring_candidates",
                "(SELECT count(*) FROM recurring_observations)>=2",
                "SELECT RAISE(FAIL,'owned compound page statement fixture');"
            ),
            page_fault!(
                "recurring_candidates",
                "(SELECT count(*) FROM recurring_observations)>=2",
                "SELECT RAISE(IGNORE);"
            ),
        ),
        (
            "discovery_page_entries",
            AcquisitionError::Integrity,
            page_fault!(
                "discovery_page_entries",
                "NEW.ordinal=2",
                "SELECT RAISE(FAIL,'owned compound page statement fixture');"
            ),
            page_fault!(
                "discovery_page_entries",
                "NEW.ordinal=2",
                "SELECT RAISE(IGNORE);"
            ),
        ),
        (
            "discovery_pages",
            AcquisitionError::Integrity,
            page_fault!(
                "discovery_pages",
                "1",
                "SELECT RAISE(FAIL,'owned compound page statement fixture');"
            ),
            page_fault!("discovery_pages", "1", "SELECT RAISE(IGNORE);"),
        ),
    ];
    for (table, ignored_error, fail_sql, ignore_sql) in cases {
        for (mode, fixture) in [("FAIL", fail_sql), ("IGNORE", ignore_sql)] {
            let root = tempfile::tempdir().unwrap();
            let (scope, input, _) = seed(root.path(), DiscoveryPatch::default());
            raw(root.path(), fixture);
            let before = native_counts(root.path());
            assert_eq!(before.0, vec![0; 14]);
            let body = observed(
                input.cycle,
                "whole-page-retry",
                0,
                DiscoveryPageEnd::Exhausted,
                &[
                    ("first", DiscoveryEligibility::Eligible, None),
                    ("second", DiscoveryEligibility::Undetermined, Some(0)),
                ],
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            block_on(async {
                let error = owner
                    .client()
                    .record_recurring_discovery_page(
                        scope.principal,
                        scope.library,
                        true,
                        body.clone(),
                    )
                    .await
                    .unwrap_err();
                assert_eq!(
                    error,
                    RequestError::Operation(if mode == "FAIL" {
                        AcquisitionError::Storage
                    } else {
                        ignored_error
                    }),
                    "{table}/{mode}"
                );
                owner.shutdown().await.unwrap();
            });
            assert_eq!(native_counts(root.path()), before, "{table}/{mode}");
            raw(
                root.path(),
                "CREATE TRIGGER pending_fixture_confirm_empty BEFORE INSERT ON pending_fixture_effects WHEN (SELECT count(*) FROM pending_fixture_effects)<>0 BEGIN SELECT RAISE(ABORT,'observer effects persisted'); END; INSERT INTO pending_fixture_effects VALUES(0); DROP TRIGGER pending_fixture_confirm_empty; DELETE FROM pending_fixture_effects; DROP TRIGGER pending_fixture_failure;",
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                let saved = c
                    .record_recurring_discovery_page(
                        scope.principal,
                        scope.library,
                        true,
                        body.clone(),
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                assert_eq!(saved.page.observations.len(), 2);
                assert_eq!(saved.page.candidates.len(), 2);
                assert_eq!(saved.page.observations[0].item.get(), 1);
                assert_eq!(saved.page.observations[1].item.get(), 2);
                let replay = c
                    .record_recurring_discovery_page(scope.principal, scope.library, true, body)
                    .await
                    .unwrap();
                assert!(replay.replayed);
                assert_eq!(replay.page, saved.page);
                owner.shutdown().await.unwrap();
            });
            assert_eq!(
                native_counts(root.path()).0,
                vec![2, 2, 2, 1, 1, 2, 1, 2, 2, 2, 0, 0, 0, 0]
            );
            assert!(!root.path().join("acquisition.key").exists());
        }
    }
}
#[test]
fn bounded_full_pages_preserve_exact_utf8_unknown_publication_and_refuse_invalid_requests_before_a_closed_client()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, input, _) = seed(root.path(), DiscoveryPatch::default());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let c = owner.client();
    let boundary = "é".repeat(512);
    let mut items = vec![RecurringPageItemInput {
        identifier: taviolo_runtime::persistence::catalogue::SourceItemIdentifier::parse(&boundary)
            .unwrap(),
        eligibility: DiscoveryEligibility::Eligible,
        published_at: None,
    }];
    items.extend((1..256).map(|i| {
        RecurringPageItemInput {
            identifier: taviolo_runtime::persistence::catalogue::SourceItemIdentifier::parse(
                &format!("bounded-{i}"),
            )
            .unwrap(),
            eligibility: DiscoveryEligibility::Undetermined,
            published_at: Some(i64::MAX),
        }
    }));
    let body = RecurringPageInput {
        cycle: input.cycle,
        key: DiscoveryPageKey::parse("maximum-page").unwrap(),
        expected_previous: 0,
        observed_at: i64::MAX,
        end: DiscoveryPageEnd::Exhausted,
        items,
    };
    block_on(async {
        let saved = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, body.clone())
            .await
            .unwrap();
        assert_eq!(saved.page.observations.len(), 256);
        assert_eq!(saved.page.candidates.len(), 256);
        assert_eq!(
            saved.page.observations[0].identifier.expose_identifier(),
            boundary
        );
        assert_eq!(saved.page.observations[0].published_at, None);
        assert!(
            saved.page.observations[1..]
                .iter()
                .all(|o| o.published_at == Some(i64::MAX))
        );
        let pending = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(256).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 256);
        assert!(pending.next.is_none());
        owner.shutdown().await.unwrap();
    });
    let original = std::fs::read(root.path().join("state.sqlite3")).unwrap();
    block_on(async {
        let mut invalid = body.clone();
        invalid.items.push(RecurringPageItemInput {
            identifier: taviolo_runtime::persistence::catalogue::SourceItemIdentifier::parse(
                "bounded-overflow",
            )
            .unwrap(),
            eligibility: DiscoveryEligibility::Eligible,
            published_at: None,
        });
        assert_eq!(
            c.record_recurring_discovery_page(scope.principal, scope.library, true, invalid)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::InvalidDiscoveryPage
            ))
        );
        let mut invalid = body.clone();
        invalid.items.truncate(2);
        invalid.items[1] = invalid.items[0].clone();
        assert_eq!(
            c.record_recurring_discovery_page(scope.principal, scope.library, true, invalid)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::InvalidDiscoveryPage
            ))
        );
        let mut invalid = body.clone();
        invalid.expected_previous = i64::MAX as u64;
        assert_eq!(
            c.record_recurring_discovery_page(scope.principal, scope.library, true, invalid)
                .await,
            Err(RequestError::Operation(AcquisitionError::InvalidId))
        );
        let mut invalid = body.clone();
        invalid.observed_at = -1;
        assert_eq!(
            c.record_recurring_discovery_page(scope.principal, scope.library, true, invalid)
                .await,
            Err(RequestError::Operation(AcquisitionError::Clock))
        );
        let mut invalid = body;
        invalid.items[0].published_at = Some(-1);
        assert_eq!(
            c.record_recurring_discovery_page(scope.principal, scope.library, true, invalid)
                .await,
            Err(RequestError::Operation(AcquisitionError::Clock))
        );
        assert_eq!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(257).unwrap()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::InvalidLimits))
        );
    });
    assert_eq!(
        std::fs::read(root.path().join("state.sqlite3")).unwrap(),
        original
    );
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn old_page_tuples_and_original_charges_survive_new_desired_heads_cancellation_closure_and_missing_source_key()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, input, mut desired) = seed(root.path(), DiscoveryPatch::default());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (original, page, charge) = block_on(async {
        let c = owner.client();
        let original = observed(
            input.cycle,
            "original-tuple",
            0,
            DiscoveryPageEnd::More,
            &[
                ("one", DiscoveryEligibility::Eligible, None),
                ("two", DiscoveryEligibility::Eligible, None),
                ("three", DiscoveryEligibility::Eligible, Some(0)),
            ],
        );
        let page = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, original.clone())
            .await
            .unwrap()
            .page;
        c.revise_discovery_profile(
            scope.library,
            &desired.profile.key,
            1,
            &DiscoveryProfileInput {
                parallelism: NonZeroU16::new(6),
                parent: None,
                discovery: DiscoveryPatch {
                    recurring_item_limit: Some(n(1)),
                    order: Some(CandidateOrder::NewestObserved),
                    ..DiscoveryPatch::default()
                },
            },
        )
        .await
        .unwrap();
        desired.profile.revision = 2;
        c.revise_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &RecurringInterestKey::parse("pending-fixture-interest").unwrap(),
            1,
            &desired,
        )
        .await
        .unwrap();
        let admitted = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[0], 1),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(admitted.charge.ordinal.get(), 1);
        let mut alternatives = Vec::new();
        let mut changed = original.clone();
        changed.observed_at = 0;
        alternatives.push(changed);
        let mut changed = original.clone();
        changed.end = DiscoveryPageEnd::Exhausted;
        alternatives.push(changed);
        let mut changed = original.clone();
        changed.key = DiscoveryPageKey::parse("different-page-key").unwrap();
        alternatives.push(changed);
        let mut changed = original.clone();
        changed.items[0].eligibility = DiscoveryEligibility::Undetermined;
        alternatives.push(changed);
        let mut changed = original.clone();
        changed.items[0].published_at = Some(0);
        alternatives.push(changed);
        let mut changed = original.clone();
        changed.items[0].identifier =
            taviolo_runtime::persistence::catalogue::SourceItemIdentifier::parse(
                "not-a-previous-identity",
            )
            .unwrap();
        alternatives.push(changed);
        let mut changed = original.clone();
        changed.items.swap(0, 1);
        alternatives.push(changed);
        let mut changed = original.clone();
        changed.items.pop();
        alternatives.push(changed);
        let mut changed = original.clone();
        changed.items.push(RecurringPageItemInput {
            identifier: taviolo_runtime::persistence::catalogue::SourceItemIdentifier::parse(
                "four-not-in-original-page",
            )
            .unwrap(),
            eligibility: DiscoveryEligibility::Eligible,
            published_at: None,
        });
        alternatives.push(changed);
        for changed in alternatives {
            assert_eq!(
                c.record_recurring_discovery_page(scope.principal, scope.library, true, changed)
                    .await,
                Err(RequestError::Operation(
                    AcquisitionError::DiscoveryPageConflict
                ))
            )
        }
        let stopped = c
            .cancel_acquisition(scope.principal, scope.library, true, admitted.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stopped.snapshot.state,
            taviolo_core::jobs::JobState::Cancelled
        );
        c.close_discovery_cycle(scope.principal, scope.library, true, input.cycle)
            .await
            .unwrap();
        let retry = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[0], 1),
                limits(),
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.charge, admitted.charge);
        assert_eq!(
            retry.record.snapshot.state,
            taviolo_core::jobs::JobState::Cancelled
        );
        let old = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, original.clone())
            .await
            .unwrap();
        assert!(old.replayed);
        assert_eq!(old.page.observations, page.observations);
        assert_eq!(old.page.policy, page.policy);
        assert_eq!(old.page.cycle.admitted, 1);
        assert!(old.page.cycle.closed);
        assert_eq!(
            old.page.candidates[0].cycle_admission,
            Some(admitted.charge)
        );
        owner.shutdown().await.unwrap();
        (original, page, admitted.charge)
    });
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("retained-owned-fixture-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let old = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, original)
            .await
            .unwrap();
        assert!(old.replayed);
        assert_eq!(old.page.observations, page.observations);
        assert_eq!(old.page.policy, page.policy);
        assert_eq!(old.page.candidates[0].cycle_admission, Some(charge));
        let candidate = c
            .inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                input.interest,
                charge.item,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(candidate.admission, Some(charge));
        let pending = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            pending.items.iter().map(|v| v.item).collect::<Vec<_>>(),
            page.observations[1..]
                .iter()
                .map(|v| v.item)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[0], 1),
                limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
        );
        assert_eq!(
            c.inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                input.interest,
                charge.item
            )
            .await
            .unwrap()
            .unwrap()
            .admission,
            Some(charge)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn uncertain_page_and_admission_commits_retire_before_reopen_and_preserve_only_complete_original_history()
 {
    for admission_failure in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (scope, input, _) = seed(root.path(), DiscoveryPatch::default());
        let body = observed(
            input.cycle,
            "uncertain-compound-page",
            0,
            DiscoveryPageEnd::Exhausted,
            &[
                ("one", DiscoveryEligibility::Eligible, None),
                ("two", DiscoveryEligibility::Eligible, None),
            ],
        );
        let page = if admission_failure {
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            Some(block_on(async {
                let saved = owner
                    .client()
                    .record_recurring_discovery_page(
                        scope.principal,
                        scope.library,
                        true,
                        body.clone(),
                    )
                    .await
                    .unwrap()
                    .page;
                owner.shutdown().await.unwrap();
                saved
            }))
        } else {
            None
        };
        if admission_failure {
            raw(
                root.path(),
                "CREATE TABLE pending_commit_fixture(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER pending_uncertain_commit AFTER INSERT ON recurring_item_charges BEGIN INSERT INTO pending_commit_fixture VALUES(9223372036854775807); END;",
            );
        } else {
            raw(
                root.path(),
                "CREATE TABLE pending_commit_fixture(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER pending_uncertain_commit AFTER INSERT ON recurring_pages BEGIN INSERT INTO pending_commit_fixture VALUES(9223372036854775807); END;",
            );
        }
        let before = native_counts(root.path());
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            let error = if let Some(page) = &page {
                c.admit_recurring_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    http(input.cycle, &page.observations[0], 1),
                    limits(),
                )
                .await
                .unwrap_err()
            } else {
                c.record_recurring_discovery_page(
                    scope.principal,
                    scope.library,
                    true,
                    body.clone(),
                )
                .await
                .unwrap_err()
            };
            assert_eq!(
                error,
                RequestError::Operation(AcquisitionError::OutcomeUnknown)
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(native_counts(root.path()), before);
        raw(root.path(), "DROP TRIGGER pending_uncertain_commit;");
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            if let Some(page) = &page {
                let pending = c
                    .inspect_recurring_pending(
                        scope.principal,
                        scope.library,
                        true,
                        input.interest,
                        None,
                        NonZeroU16::new(16).unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(pending.items.len(), 2);
                assert!(
                    c.inspect_recurring_candidate(
                        scope.principal,
                        scope.library,
                        true,
                        input.interest,
                        page.observations[0].item
                    )
                    .await
                    .unwrap()
                    .unwrap()
                    .admission
                    .is_none()
                );
                let saved = c
                    .admit_recurring_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        http(input.cycle, &page.observations[0], 1),
                        limits(),
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                assert_eq!(saved.charge.ordinal.get(), 1);
                let retry = c
                    .admit_recurring_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        http(input.cycle, &page.observations[0], 1),
                        limits(),
                    )
                    .await
                    .unwrap();
                assert!(retry.replayed);
                assert_eq!(retry.charge, saved.charge);
            } else {
                assert!(
                    c.inspect_recurring_discovery_page_head(
                        scope.principal,
                        scope.library,
                        true,
                        input.cycle
                    )
                    .await
                    .unwrap()
                    .is_none()
                );
                let saved = c
                    .record_recurring_discovery_page(
                        scope.principal,
                        scope.library,
                        true,
                        body.clone(),
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                let retry = c
                    .record_recurring_discovery_page(scope.principal, scope.library, true, body)
                    .await
                    .unwrap();
                assert!(retry.replayed);
                assert_eq!(retry.page, saved.page);
            }
            owner.shutdown().await.unwrap();
        });
    }
}
macro_rules! admission_fault {
 ($event:literal,$condition:literal,$action:literal)=>{concat!("CREATE TABLE pending_fixture_effects(value INTEGER NOT NULL); CREATE TRIGGER pending_fixture_failure BEFORE ",$event," WHEN ",$condition," BEGIN INSERT INTO pending_fixture_effects VALUES(1); ",$action," END;")};
}
#[test]
fn failed_and_ignored_canonical_admissions_roll_back_window_job_inputs_permanent_charge_cycle_count_and_sequence_effects()
 {
    let cases = [
        (
            "recurring_selections",
            AcquisitionError::Integrity,
            admission_fault!(
                "INSERT ON recurring_selections",
                "1",
                "SELECT RAISE(FAIL,'owned canonical admission statement fixture');"
            ),
            admission_fault!(
                "INSERT ON recurring_selections",
                "1",
                "SELECT RAISE(IGNORE);"
            ),
        ),
        (
            "acquisition_jobs",
            AcquisitionError::Storage,
            admission_fault!(
                "INSERT ON acquisition_jobs",
                "1",
                "SELECT RAISE(FAIL,'owned canonical admission statement fixture');"
            ),
            admission_fault!("INSERT ON acquisition_jobs", "1", "SELECT RAISE(IGNORE);"),
        ),
        (
            "acquisition_inputs",
            AcquisitionError::Integrity,
            admission_fault!(
                "INSERT ON acquisition_inputs",
                "1",
                "SELECT RAISE(FAIL,'owned canonical admission statement fixture');"
            ),
            admission_fault!("INSERT ON acquisition_inputs", "1", "SELECT RAISE(IGNORE);"),
        ),
        (
            "recurring_item_charges",
            AcquisitionError::Integrity,
            admission_fault!(
                "INSERT ON recurring_item_charges",
                "1",
                "SELECT RAISE(FAIL,'owned canonical admission statement fixture');"
            ),
            admission_fault!(
                "INSERT ON recurring_item_charges",
                "1",
                "SELECT RAISE(IGNORE);"
            ),
        ),
        (
            "discovery_cycle_items",
            AcquisitionError::Integrity,
            admission_fault!(
                "INSERT ON discovery_cycle_items",
                "1",
                "SELECT RAISE(FAIL,'owned canonical admission statement fixture');"
            ),
            admission_fault!(
                "INSERT ON discovery_cycle_items",
                "1",
                "SELECT RAISE(IGNORE);"
            ),
        ),
        (
            "discovery_cycles",
            AcquisitionError::Integrity,
            admission_fault!(
                "UPDATE OF admitted ON discovery_cycles",
                "NEW.admitted>OLD.admitted",
                "SELECT RAISE(FAIL,'owned canonical admission statement fixture');"
            ),
            admission_fault!(
                "UPDATE OF admitted ON discovery_cycles",
                "NEW.admitted>OLD.admitted",
                "SELECT RAISE(IGNORE);"
            ),
        ),
    ];
    for (table, ignored, fail_sql, ignore_sql) in cases {
        for (mode, fixture) in [("FAIL", fail_sql), ("IGNORE", ignore_sql)] {
            let root = tempfile::tempdir().unwrap();
            let (scope, input, _) = seed(root.path(), DiscoveryPatch::default());
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            let page = block_on(async {
                let page = owner
                    .client()
                    .record_recurring_discovery_page(
                        scope.principal,
                        scope.library,
                        true,
                        observed(
                            input.cycle,
                            "admission-page",
                            0,
                            DiscoveryPageEnd::Exhausted,
                            &[
                                ("one", DiscoveryEligibility::Eligible, None),
                                ("two", DiscoveryEligibility::Eligible, None),
                            ],
                        ),
                    )
                    .await
                    .unwrap()
                    .page;
                owner.shutdown().await.unwrap();
                page
            });
            raw(root.path(), fixture);
            let before = native_counts(root.path());
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                assert_eq!(
                    c.admit_recurring_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        http(input.cycle, &page.observations[0], 1),
                        limits()
                    )
                    .await,
                    Err(RequestError::Operation(if mode == "FAIL" {
                        AcquisitionError::Storage
                    } else {
                        ignored
                    })),
                    "{table}/{mode}"
                );
                assert_eq!(
                    c.inspect_discovery_cycle(scope.principal, scope.library, true, input.cycle)
                        .await
                        .unwrap()
                        .unwrap()
                        .admitted,
                    0
                );
                assert!(
                    c.inspect_recurring_candidate(
                        scope.principal,
                        scope.library,
                        true,
                        input.interest,
                        page.observations[0].item
                    )
                    .await
                    .unwrap()
                    .unwrap()
                    .admission
                    .is_none()
                );
                owner.shutdown().await.unwrap();
            });
            assert_eq!(native_counts(root.path()), before, "{table}/{mode}");
            raw(
                root.path(),
                "CREATE TRIGGER pending_fixture_confirm_empty BEFORE INSERT ON pending_fixture_effects WHEN (SELECT count(*) FROM pending_fixture_effects)<>0 BEGIN SELECT RAISE(ABORT,'observer effects persisted'); END; INSERT INTO pending_fixture_effects VALUES(0); DROP TRIGGER pending_fixture_confirm_empty; DELETE FROM pending_fixture_effects; DROP TRIGGER pending_fixture_failure;",
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                let saved = c
                    .admit_recurring_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        http(input.cycle, &page.observations[0], 1),
                        limits(),
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                assert_eq!(saved.charge.ordinal.get(), 1);
                assert_eq!(saved.record.id.get(), 1);
                let replay = c
                    .admit_recurring_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        http(input.cycle, &page.observations[0], 1),
                        limits(),
                    )
                    .await
                    .unwrap();
                assert!(replay.replayed);
                assert_eq!(replay.charge, saved.charge);
                owner.shutdown().await.unwrap();
            });
            assert_eq!(
                native_counts(root.path()).0,
                vec![2, 2, 2, 1, 1, 2, 1, 2, 2, 2, 1, 1, 1, 1]
            );
        }
    }
}

#[test]
fn native_compound_constraints_require_complete_provenance_projection_page_and_charge_bindings_with_retained_immutable_history()
 {
    use sqlx::{ConnectOptions, Connection};
    let root = tempfile::tempdir().unwrap();
    let (scope, input, desired) = seed(root.path(), DiscoveryPatch::default());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (page, second_interest, unrelated) = block_on(async {
        let c = owner.client();
        let page = c
            .record_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                observed(
                    input.cycle,
                    "native-original",
                    0,
                    DiscoveryPageEnd::More,
                    &[
                        ("one", DiscoveryEligibility::Eligible, None),
                        ("two", DiscoveryEligibility::Eligible, None),
                    ],
                ),
            )
            .await
            .unwrap()
            .page;
        let second = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("native-other-interest").unwrap(),
                0,
                &desired,
            )
            .await
            .unwrap()
            .snapshot
            .interest
            .id;
        let unrelated = c
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("native-unrelated-job").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://fixture.invalid/unrelated-native".into())
                        .unwrap(),
                    100,
                    2,
                )
                .unwrap(),
                n(16),
            )
            .await
            .unwrap()
            .record
            .id;
        owner.shutdown().await.unwrap();
        (page, second, unrelated)
    });
    let before = native_counts(root.path());
    {
        let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            assert!(sqlx::query("INSERT INTO discovery_pages(cycle_id,sequence,page_key,observed_at,page_end,item_count) VALUES(?,2,'uncoupled-native-page',123,0,0)").bind(input.cycle.get() as i64).execute(&mut c).await.is_err());
            assert!(sqlx::query("INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) VALUES(?,'canonical-2',1,?)").bind(input.cycle.get() as i64).bind(unrelated.get() as i64).execute(&mut c).await.is_err());
            let item = page.observations[0].item.get() as i64;
            let identity = page.observations[0].identity.get() as i64;
            for (interest, item, identity, ordinal, published) in [
                (second_interest.get() as i64, item, identity, 1, None),
                (
                    input.interest.get() as i64,
                    page.observations[1].item.get() as i64,
                    identity,
                    1,
                    None,
                ),
                (input.interest.get() as i64, item, identity, 2, None),
                (input.interest.get() as i64, item, identity, 257, None),
                (input.interest.get() as i64, item, identity, 1, Some(-1)),
            ] {
                let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
                sqlx::query("INSERT INTO recurring_pages(cycle_id,sequence,observation_count,recorded_at) VALUES(?,2,1,0)").bind(input.cycle.get() as i64).execute(&mut *tx).await.unwrap();
                assert!(sqlx::query("INSERT INTO recurring_observations(cycle_id,sequence,ordinal,interest_id,item_id,identity_id,eligibility,published_at) VALUES(?,2,?,?,?,?,1,?)").bind(input.cycle.get() as i64).bind(ordinal).bind(interest).bind(item).bind(identity).bind(published).execute(&mut *tx).await.is_err());
                tx.rollback().await.unwrap();
            }
            sqlx::query("BEGIN IMMEDIATE")
                .execute(&mut c)
                .await
                .unwrap();
            sqlx::query("INSERT INTO recurring_pages(cycle_id,sequence,observation_count,recorded_at) VALUES(?,2,1,0)").bind(input.cycle.get() as i64).execute(&mut c).await.unwrap();
            sqlx::query("INSERT INTO recurring_observations(cycle_id,sequence,ordinal,interest_id,item_id,identity_id,eligibility,published_at) VALUES(?,2,1,?,?,?,1,NULL)").bind(input.cycle.get() as i64).bind(input.interest.get() as i64).bind(item).bind(identity).execute(&mut c).await.unwrap();
            assert!(sqlx::query("COMMIT").execute(&mut c).await.is_err());
            sqlx::query("ROLLBACK").execute(&mut c).await.unwrap();
            for query in [
                "UPDATE recurring_pages SET recorded_at=recorded_at",
                "UPDATE recurring_observations SET published_at=0",
                "UPDATE recurring_candidates SET eligibility=2",
                "UPDATE recurring_identity_heads SET observation_id=observation_id",
                "DELETE FROM recurring_pages",
                "DELETE FROM recurring_observations",
                "DELETE FROM recurring_candidates",
                "DELETE FROM recurring_identity_heads",
                "INSERT OR REPLACE INTO recurring_pages SELECT * FROM recurring_pages",
                "INSERT OR REPLACE INTO recurring_observations SELECT * FROM recurring_observations",
                "INSERT OR REPLACE INTO recurring_candidates SELECT * FROM recurring_candidates",
                "INSERT OR REPLACE INTO recurring_identity_heads SELECT * FROM recurring_identity_heads",
            ] {
                assert!(sqlx::query(query).execute(&mut c).await.is_err(), "{query}");
            }
            assert!(
                sqlx::query("PRAGMA foreign_key_check")
                    .fetch_all(&mut c)
                    .await
                    .unwrap()
                    .is_empty()
            );
            c.close().await.unwrap();
        });
    }
    assert_eq!(native_counts(root.path()), before);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let charge = block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                page.reference
            )
            .await
            .unwrap()
            .unwrap()
            .observations,
            page.observations
        );
        let charged = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[0], 1),
                limits(),
            )
            .await
            .unwrap()
            .charge;
        owner.shutdown().await.unwrap();
        charged
    });
    let before = native_counts(root.path());
    {
        let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            for query in [
                "UPDATE recurring_selections SET upper_position=upper_position",
                "DELETE FROM recurring_selections",
                "INSERT OR REPLACE INTO recurring_selections SELECT * FROM recurring_selections",
                "UPDATE recurring_item_charges SET ordinal=ordinal",
                "DELETE FROM recurring_item_charges",
                "INSERT OR REPLACE INTO recurring_item_charges SELECT * FROM recurring_item_charges",
            ] {
                assert!(sqlx::query(query).execute(&mut c).await.is_err(), "{query}");
            }
            assert!(sqlx::query("INSERT INTO recurring_pages(cycle_id,sequence,observation_count,recorded_at) VALUES(?,2,0,0)").bind(input.cycle.get() as i64).execute(&mut c).await.is_err());
            let original:(i64,i64)=sqlx::query_as("SELECT ordinal,job_id FROM recurring_item_charges WHERE interest_id=? AND item_id=?").bind(input.interest.get() as i64).bind(charge.item.get() as i64).fetch_one(&mut c).await.unwrap();
            assert_eq!(
                original,
                (i64::from(charge.ordinal.get()), charge.job.get() as i64)
            );
            assert!(
                sqlx::query("PRAGMA foreign_key_check")
                    .fetch_all(&mut c)
                    .await
                    .unwrap()
                    .is_empty()
            );
            c.close().await.unwrap();
        });
    }
    assert_eq!(native_counts(root.path()), before);
}
#[test]
fn newest_selection_and_global_capacity_are_independent_and_conflicting_retry_inputs_never_retarget_original_charges()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, input, _) = seed(
        root.path(),
        DiscoveryPatch {
            order: Some(CandidateOrder::NewestObserved),
            ..DiscoveryPatch::default()
        },
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let page = c
            .record_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                observed(
                    input.cycle,
                    "newest-three",
                    0,
                    DiscoveryPageEnd::Exhausted,
                    &[
                        ("one", DiscoveryEligibility::Eligible, None),
                        ("two", DiscoveryEligibility::Eligible, None),
                        ("three", DiscoveryEligibility::Eligible, None),
                    ],
                ),
            )
            .await
            .unwrap()
            .page;
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[0], 1),
                limits()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringPolicyConflict
            ))
        );
        assert!(!root.path().join("acquisition.key").exists());
        let first = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[2], 3),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(first.charge.ordinal.get(), 1);
        let mut wrong = http(input.cycle, &page.observations[2], 99);
        assert_eq!(
            c.admit_recurring_http_item(scope.principal, scope.library, true, wrong, limits())
                .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
        wrong = http(input.cycle, &page.observations[2], 3);
        wrong.request = HttpAcquisitionRequest::new(
            SourceUri::from_owned("https://fixture.invalid/a-different-owned-request".into())
                .unwrap(),
            100,
            2,
        )
        .unwrap();
        assert_eq!(
            c.admit_recurring_http_item(scope.principal, scope.library, true, wrong, limits())
                .await,
            Err(RequestError::Operation(AcquisitionError::Conflict))
        );
        wrong = http(input.cycle, &page.observations[2], 3);
        wrong.identity = page.observations[1].identity;
        assert_eq!(
            c.admit_recurring_http_item(scope.principal, scope.library, true, wrong, limits())
                .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
        let mut low = limits();
        low.max_pending = NonZeroU32::MIN;
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[1], 2),
                low
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Capacity))
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            1
        );
        assert!(
            c.inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                input.interest,
                page.observations[1].item
            )
            .await
            .unwrap()
            .unwrap()
            .admission
            .is_none()
        );
        let second = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[1], 2),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(second.charge.ordinal.get(), 2);
        let later = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("later-newest-no-rediscovery").unwrap(),
                n(4),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_recurring_cycle_policy(
            scope.principal,
            scope.library,
            true,
            RecurringCyclePolicyInput {
                cycle: later.id,
                ..input
            },
        )
        .await
        .unwrap();
        assert_eq!(
            c.admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(later.id, &page.observations[0], 1),
                low
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Capacity))
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, later.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            0
        );
        let third = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(later.id, &page.observations[0], 1),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(third.charge.ordinal.get(), 1);
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, input.cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            2
        );
        assert!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(16).unwrap()
            )
            .await
            .unwrap()
            .items
            .is_empty()
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
#[ignore = "owned child for compound pending process recovery"]
fn recurring_pending_recovery_child() {
    use std::io::{Read, Write};
    let root = std::path::PathBuf::from(
        std::env::var_os("TAVIOLO_PENDING_TEST_ROOT").expect("owned pending fixture root"),
    );
    assert_eq!(
        std::fs::read(root.join("compound-pending-process-fixture")).unwrap(),
        b"owned synthetic compound pending recovery"
    );
    let (scope, input, _) = seed(&root, DiscoveryPatch::default());
    let owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let page = c
            .record_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                observed(
                    input.cycle,
                    "process-compound-page",
                    0,
                    DiscoveryPageEnd::Exhausted,
                    &[
                        ("one", DiscoveryEligibility::Eligible, None),
                        ("two", DiscoveryEligibility::Eligible, None),
                        ("three", DiscoveryEligibility::Undetermined, Some(0)),
                    ],
                ),
            )
            .await
            .unwrap()
            .page;
        let first = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &page.observations[0], 1),
                limits(),
            )
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.charge.ordinal.get(), 1);
        print!("\nCOMPOUND-PENDING-DURABLE\n");
        std::io::stdout().flush().unwrap();
        let _ = std::io::stdin().read(&mut [0]);
        drop(owner);
    });
}
#[test]
fn original_compound_observations_pending_and_charge_recover_after_owned_process_kill_later_heads_disable_cancellation_and_closure()
 {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("compound-pending-process-fixture"),
        b"owned synthetic compound pending recovery",
    )
    .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "recurring_pending_recovery_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("TAVIOLO_PENDING_TEST_ROOT", root.path())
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
            if line.trim_end() == "COMPOUND-PENDING-DURABLE" {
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
        "owned compound child failed before durable evidence: {}",
        String::from_utf8_lossy(&errors)
    );
    assert!(killed.is_ok() && !status.success());
    let (scope, input, mut desired) = seed(root.path(), DiscoveryPatch::default());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (body, old, charge) = block_on(async {
        let c = owner.client();
        let body = observed(
            input.cycle,
            "process-compound-page",
            0,
            DiscoveryPageEnd::Exhausted,
            &[
                ("one", DiscoveryEligibility::Eligible, None),
                ("two", DiscoveryEligibility::Eligible, None),
                ("three", DiscoveryEligibility::Undetermined, Some(0)),
            ],
        );
        let old = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, body.clone())
            .await
            .unwrap();
        assert!(old.replayed);
        assert_eq!(old.page.observations.len(), 3);
        assert_eq!(
            old.page
                .candidates
                .iter()
                .filter(|v| v.cycle_admission.is_some())
                .count(),
            1
        );
        let charge = old.page.candidates[0].cycle_admission.unwrap();
        let replay = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &old.page.observations[0], 1),
                limits(),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.charge, charge);
        let pending = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 2);
        assert_eq!(pending.items[0].eligibility, DiscoveryEligibility::Eligible);
        assert_eq!(
            pending.items[1].eligibility,
            DiscoveryEligibility::Undetermined
        );
        c.revise_discovery_profile(
            scope.library,
            &desired.profile.key,
            1,
            &DiscoveryProfileInput {
                parallelism: NonZeroU16::new(7),
                parent: None,
                discovery: DiscoveryPatch {
                    recurring_item_limit: Some(n(1)),
                    order: Some(CandidateOrder::NewestObserved),
                    ..DiscoveryPatch::default()
                },
            },
        )
        .await
        .unwrap();
        desired.profile.revision = 2;
        desired.enabled = false;
        c.revise_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &RecurringInterestKey::parse("pending-fixture-interest").unwrap(),
            1,
            &desired,
        )
        .await
        .unwrap();
        c.cancel_acquisition(scope.principal, scope.library, true, charge.job)
            .await
            .unwrap()
            .unwrap();
        c.close_discovery_cycle(scope.principal, scope.library, true, input.cycle)
            .await
            .unwrap();
        let known = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, body.clone())
            .await
            .unwrap();
        assert!(known.replayed);
        assert_eq!(known.page.observations, old.page.observations);
        assert_eq!(known.page.policy, old.page.policy);
        let retry = c
            .admit_recurring_http_item(
                scope.principal,
                scope.library,
                true,
                http(input.cycle, &old.page.observations[0], 1),
                limits(),
            )
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.charge, charge);
        assert_eq!(
            retry.record.snapshot.state,
            taviolo_core::jobs::JobState::Cancelled
        );
        owner.shutdown().await.unwrap();
        (body, old.page, charge)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let retry = c
            .record_recurring_discovery_page(scope.principal, scope.library, true, body)
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.page.observations, old.observations);
        assert_eq!(retry.page.policy, old.policy);
        assert_eq!(retry.page.cycle.admitted, 1);
        assert!(retry.page.cycle.closed);
        assert_eq!(
            c.inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                input.interest,
                charge.item
            )
            .await
            .unwrap()
            .unwrap()
            .admission,
            Some(charge)
        );
        assert_eq!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                input.interest,
                None,
                NonZeroU16::new(16).unwrap()
            )
            .await
            .unwrap()
            .items
            .len(),
            2
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(
        native_counts(root.path()).0,
        vec![3, 3, 3, 1, 1, 3, 1, 3, 3, 3, 1, 1, 1, 1]
    );
}

#[test]
fn most_recent_initial_window_counts_logical_observations_before_eligibility_and_original_charge_filtering()
 {
    for already_charged in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (scope, input, _) = seed(
            root.path(),
            DiscoveryPatch {
                order: Some(CandidateOrder::NewestObserved),
                initial_backfill: Some(InitialBackfill::MostRecentObserved {
                    selection_limit: n(2),
                    admission_limit: n(3),
                }),
                ..DiscoveryPatch::default()
            },
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            let initial = c
                .open_discovery_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoveryCycleKey::parse("initial-before-filter").unwrap(),
                    n(3),
                )
                .await
                .unwrap()
                .cycle;
            c.bind_recurring_cycle_policy(
                scope.principal,
                scope.library,
                true,
                RecurringCyclePolicyInput {
                    cycle: initial.id,
                    purpose: RecurringCyclePurpose::InitialBackfill,
                    ..input
                },
            )
            .await
            .unwrap();
            let third = if already_charged {
                DiscoveryEligibility::Eligible
            } else {
                DiscoveryEligibility::Ineligible
            };
            let fourth = if already_charged {
                DiscoveryEligibility::Eligible
            } else {
                DiscoveryEligibility::Undetermined
            };
            let page = c
                .record_recurring_discovery_page(
                    scope.principal,
                    scope.library,
                    true,
                    observed(
                        input.cycle,
                        "four-before-filter",
                        0,
                        DiscoveryPageEnd::Exhausted,
                        &[
                            ("one", DiscoveryEligibility::Eligible, None),
                            ("two", DiscoveryEligibility::Eligible, None),
                            ("three", third, None),
                            ("four", fourth, None),
                        ],
                    ),
                )
                .await
                .unwrap()
                .page;
            if already_charged {
                let fourth = c
                    .admit_recurring_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        http(input.cycle, &page.observations[3], 4),
                        limits(),
                    )
                    .await
                    .unwrap();
                let third = c
                    .admit_recurring_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        http(input.cycle, &page.observations[2], 3),
                        limits(),
                    )
                    .await
                    .unwrap();
                assert_eq!(fourth.charge.ordinal.get(), 1);
                assert_eq!(third.charge.ordinal.get(), 2);
            }
            assert_eq!(
                c.admit_recurring_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    http(initial.id, &page.observations[1], 2),
                    limits()
                )
                .await,
                Err(RequestError::Operation(
                    AcquisitionError::RecurringCandidateUnavailable
                ))
            );
            assert_eq!(
                c.inspect_discovery_cycle(scope.principal, scope.library, true, initial.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .admitted,
                0
            );
            let pending = c
                .inspect_recurring_pending(
                    scope.principal,
                    scope.library,
                    true,
                    input.interest,
                    None,
                    NonZeroU16::new(16).unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(pending.items.len(), if already_charged { 2 } else { 4 });
            assert_eq!(pending.items[0].item, page.observations[0].item);
            assert_eq!(pending.items[1].item, page.observations[1].item);
            owner.shutdown().await.unwrap();
        });
        assert_eq!(
            root.path().join("acquisition.key").exists(),
            already_charged
        );
    }
}
