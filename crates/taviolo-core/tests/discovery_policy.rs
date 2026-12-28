use std::num::{NonZeroU32, NonZeroU64};
use taviolo_core::policy::discovery::{
    CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryOrigin, DiscoveryPatch,
    DiscoveryPolicy, DiscoveryRevision, InitialBackfill, resolve_discovery_policy,
};
use taviolo_core::policy::profiles::ProfileRevisionRef;
use taviolo_core::subscriptions::intervals::IntervalCatchUp;
fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}
fn reference(profile: u8, revision: u64) -> ProfileRevisionRef<u8> {
    ProfileRevisionRef {
        profile,
        revision: NonZeroU64::new(revision).unwrap(),
    }
}
fn defaults() -> DiscoveryPolicy {
    DiscoveryPolicy {
        cadence: DiscoveryCadence {
            interval_seconds: n(3600),
            catch_up: IntervalCatchUp::All,
        },
        recurring_item_limit: n(4),
        initial_backfill: InitialBackfill::AllDiscovered {
            admission_limit: n(2),
        },
        order: CandidateOrder::OldestObserved,
    }
}
fn bounds() -> DiscoveryBounds {
    DiscoveryBounds {
        minimum_interval_seconds: n(60),
        max_recurring_items: 8,
        max_backfill_admissions: 16,
        max_recent_selection: 16,
    }
}
#[test]
fn discovery_fields_keep_exact_ancestry_independent_origins_and_explicit_disabled_backfill() {
    let parent = DiscoveryRevision {
        reference: reference(1, 2),
        parent: None,
        patch: DiscoveryPatch {
            recurring_item_limit: Some(n(6)),
            initial_backfill: Some(InitialBackfill::MostRecentObserved {
                selection_limit: n(10),
                admission_limit: n(3),
            }),
            ..DiscoveryPatch::default()
        },
    };
    let newer = DiscoveryRevision {
        reference: reference(1, 3),
        parent: None,
        patch: DiscoveryPatch {
            recurring_item_limit: Some(n(8)),
            ..DiscoveryPatch::default()
        },
    };
    let leaf = DiscoveryRevision {
        reference: reference(2, 1),
        parent: Some(parent.reference),
        patch: DiscoveryPatch {
            initial_backfill: Some(InitialBackfill::Disabled),
            ..DiscoveryPatch::default()
        },
    };
    let group = DiscoveryPatch {
        cadence: Some(DiscoveryCadence {
            interval_seconds: n(7200),
            catch_up: IntervalCatchUp::Latest,
        }),
        ..DiscoveryPatch::default()
    };
    let operation = DiscoveryPatch {
        order: Some(CandidateOrder::NewestObserved),
        ..DiscoveryPatch::default()
    };
    let result = resolve_discovery_policy(
        defaults(),
        &[newer, leaf, parent],
        Some(leaf.reference),
        group,
        DiscoveryPatch::default(),
        operation,
        bounds(),
    )
    .unwrap();
    assert_eq!(result.policy.recurring_item_limit, n(6));
    assert_eq!(result.policy.initial_backfill, InitialBackfill::Disabled);
    assert_eq!(result.policy.cadence.interval_seconds, n(7200));
    assert_eq!(result.policy.cadence.catch_up, IntervalCatchUp::Latest);
    assert_eq!(result.policy.order, CandidateOrder::NewestObserved);
    assert_eq!(
        result.origins.recurring_item_limit,
        DiscoveryOrigin::Profile(parent.reference)
    );
    assert_eq!(
        result.origins.initial_backfill,
        DiscoveryOrigin::Profile(leaf.reference)
    );
    assert_eq!(result.origins.cadence, DiscoveryOrigin::GroupOverride);
    assert_eq!(result.origins.order, DiscoveryOrigin::OperationOverride);
    assert_eq!(result.chain, [leaf.reference, parent.reference]);
    assert_eq!(result.bounds, bounds());
}

#[test]
fn current_discovery_bounds_refuse_excess_without_clamping_and_zero_backfill_requires_disabled() {
    use taviolo_core::policy::discovery::{DiscoveryPolicyError, DiscoveryResolutionError};
    let run = |policy, bounds, operation| {
        resolve_discovery_policy::<u8>(
            policy,
            &[],
            None,
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            operation,
            bounds,
        )
    };
    let empty = DiscoveryPatch::default();
    assert_eq!(
        run(
            defaults(),
            DiscoveryBounds {
                max_recurring_items: 3,
                ..bounds()
            },
            empty
        ),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::RecurringLimitExceeded {
                requested: 4,
                maximum: 3
            }
        ))
    );
    assert_eq!(
        run(
            defaults(),
            DiscoveryBounds {
                minimum_interval_seconds: n(7200),
                ..bounds()
            },
            empty
        ),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::PollTooFrequent {
                requested: 3600,
                minimum: 7200
            }
        ))
    );
    let too_many = DiscoveryPolicy {
        initial_backfill: InitialBackfill::AllDiscovered {
            admission_limit: n(17),
        },
        ..defaults()
    };
    assert_eq!(
        run(too_many, bounds(), empty),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::BackfillAdmissionLimitExceeded {
                requested: 17,
                maximum: 16
            }
        ))
    );
    let selection = DiscoveryPolicy {
        initial_backfill: InitialBackfill::MostRecentObserved {
            selection_limit: n(17),
            admission_limit: n(2),
        },
        ..defaults()
    };
    assert_eq!(
        run(selection, bounds(), empty),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::BackfillSelectionLimitExceeded {
                requested: 17,
                maximum: 16
            }
        ))
    );
    let disabled = DiscoveryPatch {
        initial_backfill: Some(InitialBackfill::Disabled),
        ..empty
    };
    let no_backfill = DiscoveryBounds {
        max_backfill_admissions: 0,
        ..bounds()
    };
    assert_eq!(
        run(defaults(), no_backfill, empty),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::BackfillAdmissionLimitExceeded {
                requested: 2,
                maximum: 0
            }
        ))
    );
    assert_eq!(
        run(defaults(), no_backfill, disabled)
            .unwrap()
            .policy
            .initial_backfill,
        InitialBackfill::Disabled
    );
    assert_eq!(
        run(
            defaults(),
            DiscoveryBounds {
                max_recurring_items: 0,
                ..bounds()
            },
            disabled
        ),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::RecurringLimitExceeded {
                requested: 4,
                maximum: 0
            }
        ))
    );
}

fn layer(
    profile: u8,
    parent: Option<ProfileRevisionRef<u8>>,
    patch: DiscoveryPatch,
) -> DiscoveryRevision<u8> {
    DiscoveryRevision {
        reference: reference(profile, 1),
        parent,
        patch,
    }
}
fn complete(policy: DiscoveryPolicy) -> DiscoveryPatch {
    DiscoveryPatch {
        cadence: Some(policy.cadence),
        recurring_item_limit: Some(policy.recurring_item_limit),
        initial_backfill: Some(policy.initial_backfill),
        order: Some(policy.order),
    }
}
#[test]
fn default_and_omitted_discovery_fields_keep_separate_explicit_origins() {
    let empty = layer(1, None, DiscoveryPatch::default());
    let result = resolve_discovery_policy(
        defaults(),
        &[empty],
        Some(empty.reference),
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        bounds(),
    )
    .unwrap();
    assert_eq!(result.policy, defaults());
    assert_eq!(result.chain, [empty.reference]);
    assert_eq!(result.origins.cadence, DiscoveryOrigin::Default);
    assert_eq!(
        result.origins.recurring_item_limit,
        DiscoveryOrigin::Default
    );
    assert_eq!(result.origins.initial_backfill, DiscoveryOrigin::Default);
    assert_eq!(result.origins.order, DiscoveryOrigin::Default);
    let no_named = resolve_discovery_policy::<u8>(
        defaults(),
        &[],
        None,
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        bounds(),
    )
    .unwrap();
    assert_eq!(no_named.policy, defaults());
    assert!(no_named.chain.is_empty());
}

#[test]
fn permitted_explicit_replacement_repairs_earlier_candidates_but_cannot_replace_current_bounds() {
    use taviolo_core::policy::discovery::{DiscoveryPolicyError, DiscoveryResolutionError};
    let invalid = DiscoveryPolicy {
        cadence: DiscoveryCadence {
            interval_seconds: n(1),
            catch_up: IntervalCatchUp::All,
        },
        recurring_item_limit: n(99),
        initial_backfill: InitialBackfill::MostRecentObserved {
            selection_limit: n(99),
            admission_limit: n(99),
        },
        ..defaults()
    };
    let fixed = DiscoveryPolicy {
        cadence: DiscoveryCadence {
            interval_seconds: n(120),
            catch_up: IntervalCatchUp::Latest,
        },
        recurring_item_limit: n(2),
        initial_backfill: InitialBackfill::Disabled,
        order: CandidateOrder::NewestObserved,
    };
    let named = layer(1, None, complete(invalid));
    let resolved = resolve_discovery_policy(
        invalid,
        &[named],
        Some(named.reference),
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        complete(fixed),
        bounds(),
    )
    .unwrap();
    assert_eq!(resolved.policy, fixed);
    assert_eq!(resolved.origins.cadence, DiscoveryOrigin::OperationOverride);
    assert_eq!(
        resolved.origins.recurring_item_limit,
        DiscoveryOrigin::OperationOverride
    );
    assert_eq!(
        resolved.origins.initial_backfill,
        DiscoveryOrigin::OperationOverride
    );
    assert_eq!(resolved.origins.order, DiscoveryOrigin::OperationOverride);
    assert_eq!(
        resolve_discovery_policy(
            invalid,
            &[named],
            Some(named.reference),
            complete(fixed),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryBounds {
                max_recurring_items: 1,
                ..bounds()
            }
        ),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::RecurringLimitExceeded {
                requested: 2,
                maximum: 1
            }
        ))
    );
    assert_eq!(
        resolve_discovery_policy(
            defaults(),
            &[named],
            Some(named.reference),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            bounds()
        ),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::PollTooFrequent {
                requested: 1,
                minimum: 60
            }
        ))
    );
}

#[test]
fn complete_overrides_do_not_excuse_missing_or_cyclic_exact_discovery_ancestry() {
    use taviolo_core::policy::discovery::DiscoveryResolutionError;
    use taviolo_core::policy::profiles::ProfileResolutionError;
    let missing = reference(2, 7);
    let leaf = layer(1, Some(missing), DiscoveryPatch::default());
    let operation = complete(defaults());
    assert_eq!(
        resolve_discovery_policy(
            defaults(),
            &[leaf],
            Some(leaf.reference),
            operation,
            DiscoveryPatch::default(),
            operation,
            bounds()
        ),
        Err(DiscoveryResolutionError::Ancestry(
            ProfileResolutionError::MissingRevision {
                reference: missing,
                path: vec![leaf.reference, missing]
            }
        ))
    );
    let parent = layer(2, Some(leaf.reference), DiscoveryPatch::default());
    let cycle = layer(1, Some(parent.reference), DiscoveryPatch::default());
    let error = resolve_discovery_policy(
        defaults(),
        &[cycle, parent],
        Some(cycle.reference),
        operation,
        DiscoveryPatch::default(),
        operation,
        bounds(),
    )
    .unwrap_err();
    assert_eq!(
        error,
        DiscoveryResolutionError::Ancestry(ProfileResolutionError::Cycle {
            path: vec![cycle.reference, parent.reference, cycle.reference]
        })
    );
    assert_eq!(
        error.to_string(),
        "discovery profile ancestry is inconsistent"
    );
}

#[test]
fn discovery_and_existing_profile_families_share_finite_depth_and_packet_rules() {
    use taviolo_core::policy::discovery::DiscoveryResolutionError;
    use taviolo_core::policy::profiles::{
        MAX_PROFILE_DEPTH, MAX_PROFILE_PACKET, ProfileResolutionError,
    };
    let chain: Vec<_> = (1..=MAX_PROFILE_DEPTH as u8)
        .map(|id| {
            layer(
                id,
                (usize::from(id) < MAX_PROFILE_DEPTH).then(|| reference(id + 1, 1)),
                DiscoveryPatch::default(),
            )
        })
        .collect();
    let valid = resolve_discovery_policy(
        defaults(),
        &chain,
        Some(chain[0].reference),
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        bounds(),
    )
    .unwrap();
    assert_eq!(valid.chain.len(), MAX_PROFILE_DEPTH);
    let mut deep = chain.clone();
    let next = reference(MAX_PROFILE_DEPTH as u8 + 1, 1);
    deep.last_mut().unwrap().parent = Some(next);
    deep.push(layer(next.profile, None, DiscoveryPatch::default()));
    assert_eq!(
        resolve_discovery_policy(
            defaults(),
            &deep,
            Some(deep[0].reference),
            complete(defaults()),
            DiscoveryPatch::default(),
            complete(defaults()),
            bounds()
        ),
        Err(DiscoveryResolutionError::Ancestry(
            ProfileResolutionError::DepthExceeded {
                path: valid.chain.clone(),
                next
            }
        ))
    );
    deep.pop();
    deep.last_mut().unwrap().parent = Some(deep[0].reference);
    let mut cycle_path = valid.chain;
    cycle_path.push(deep[0].reference);
    assert_eq!(
        resolve_discovery_policy(
            defaults(),
            &deep,
            Some(deep[0].reference),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            bounds()
        ),
        Err(DiscoveryResolutionError::Ancestry(
            ProfileResolutionError::Cycle { path: cycle_path }
        ))
    );
    let packet: Vec<_> = (1..=MAX_PROFILE_PACKET as u8)
        .map(|id| layer(id, None, DiscoveryPatch::default()))
        .collect();
    assert!(
        resolve_discovery_policy(
            defaults(),
            &packet,
            None,
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            bounds()
        )
        .unwrap()
        .chain
        .is_empty()
    );
    let mut excess = packet;
    excess.push(layer(
        MAX_PROFILE_PACKET as u8 + 1,
        None,
        DiscoveryPatch::default(),
    ));
    assert_eq!(
        resolve_discovery_policy(
            defaults(),
            &excess,
            None,
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            bounds()
        ),
        Err(DiscoveryResolutionError::Ancestry(
            ProfileResolutionError::PacketTooLarge
        ))
    );
}

#[test]
fn duplicate_references_are_ambiguous_but_unselected_ancestry_is_not_certified() {
    use taviolo_core::policy::discovery::DiscoveryResolutionError;
    use taviolo_core::policy::profiles::ProfileResolutionError;
    let selected = layer(1, None, DiscoveryPatch::default());
    let unrelated = layer(2, Some(reference(99, 7)), DiscoveryPatch::default());
    assert_eq!(
        resolve_discovery_policy(
            defaults(),
            &[unrelated, selected],
            Some(selected.reference),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            bounds()
        )
        .unwrap()
        .chain,
        [selected.reference]
    );
    let mut duplicate = selected;
    duplicate.patch.order = Some(CandidateOrder::NewestObserved);
    for active in [None, Some(unrelated.reference)] {
        assert_eq!(
            resolve_discovery_policy(
                defaults(),
                &[selected, duplicate, unrelated],
                active,
                DiscoveryPatch::default(),
                DiscoveryPatch::default(),
                DiscoveryPatch::default(),
                bounds()
            ),
            Err(DiscoveryResolutionError::Ancestry(
                ProfileResolutionError::DuplicateRevision(selected.reference)
            ))
        );
    }
}

#[test]
fn backfill_variants_replace_as_a_whole_and_input_order_does_not_choose_latest() {
    let parent = layer(
        1,
        None,
        DiscoveryPatch {
            initial_backfill: Some(InitialBackfill::MostRecentObserved {
                selection_limit: n(10),
                admission_limit: n(3),
            }),
            ..DiscoveryPatch::default()
        },
    );
    let mut newer = parent;
    newer.reference.revision = NonZeroU64::new(2).unwrap();
    newer.patch.initial_backfill = Some(InitialBackfill::Disabled);
    let leaf = layer(
        2,
        Some(parent.reference),
        DiscoveryPatch {
            recurring_item_limit: Some(n(5)),
            ..DiscoveryPatch::default()
        },
    );
    let group = DiscoveryPatch {
        initial_backfill: Some(InitialBackfill::MostRecentObserved {
            selection_limit: n(8),
            admission_limit: n(1),
        }),
        ..DiscoveryPatch::default()
    };
    let operation = DiscoveryPatch {
        initial_backfill: Some(InitialBackfill::AllDiscovered {
            admission_limit: n(6),
        }),
        ..DiscoveryPatch::default()
    };
    let mut first = None;
    for packet in [
        [parent, leaf, newer],
        [newer, parent, leaf],
        [leaf, newer, parent],
    ] {
        let inherited = resolve_discovery_policy(
            defaults(),
            &packet,
            Some(leaf.reference),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            bounds(),
        )
        .unwrap();
        assert_eq!(
            inherited.policy.initial_backfill,
            InitialBackfill::MostRecentObserved {
                selection_limit: n(10),
                admission_limit: n(3)
            }
        );
        let resolved = resolve_discovery_policy(
            defaults(),
            &packet,
            Some(leaf.reference),
            group,
            DiscoveryPatch::default(),
            operation,
            bounds(),
        )
        .unwrap();
        assert_eq!(
            resolved.policy.initial_backfill,
            InitialBackfill::AllDiscovered {
                admission_limit: n(6)
            }
        );
        assert_eq!(
            resolved.origins.initial_backfill,
            DiscoveryOrigin::OperationOverride
        );
        assert_eq!(resolved.policy.recurring_item_limit, n(5));
        if let Some(previous) = &first {
            assert_eq!(&resolved, previous)
        } else {
            first = Some(resolved)
        }
    }
}

#[test]
fn subscription_values_replace_group_preferences_before_operation_override_and_keep_bounds() {
    let named = layer(
        1,
        None,
        DiscoveryPatch {
            recurring_item_limit: Some(n(5)),
            ..DiscoveryPatch::default()
        },
    );
    let group = DiscoveryPatch {
        recurring_item_limit: Some(n(6)),
        order: Some(CandidateOrder::NewestObserved),
        ..DiscoveryPatch::default()
    };
    let subscription = DiscoveryPatch {
        recurring_item_limit: Some(n(3)),
        initial_backfill: Some(InitialBackfill::Disabled),
        ..DiscoveryPatch::default()
    };
    let resolved = resolve_discovery_policy(
        defaults(),
        &[named],
        Some(named.reference),
        group,
        subscription,
        DiscoveryPatch::default(),
        bounds(),
    )
    .unwrap();
    assert_eq!(resolved.policy.recurring_item_limit, n(3));
    assert_eq!(
        resolved.origins.recurring_item_limit,
        DiscoveryOrigin::SubscriptionOverride
    );
    assert_eq!(
        resolved.origins.initial_backfill,
        DiscoveryOrigin::SubscriptionOverride
    );
    assert_eq!(resolved.origins.order, DiscoveryOrigin::GroupOverride);
    let operation = DiscoveryPatch {
        recurring_item_limit: Some(n(2)),
        ..DiscoveryPatch::default()
    };
    let resolved = resolve_discovery_policy(
        defaults(),
        &[named],
        Some(named.reference),
        group,
        subscription,
        operation,
        bounds(),
    )
    .unwrap();
    assert_eq!(resolved.policy.recurring_item_limit, n(2));
    assert_eq!(
        resolved.origins.recurring_item_limit,
        DiscoveryOrigin::OperationOverride
    );
    assert_eq!(resolved.policy.initial_backfill, InitialBackfill::Disabled);
}

#[test]
fn exact_positive_discovery_boundaries_and_u32_maximum_values_are_preserved() {
    let exact = DiscoveryPolicy {
        cadence: DiscoveryCadence {
            interval_seconds: n(60),
            catch_up: IntervalCatchUp::Latest,
        },
        recurring_item_limit: n(8),
        initial_backfill: InitialBackfill::MostRecentObserved {
            selection_limit: n(16),
            admission_limit: n(16),
        },
        order: CandidateOrder::NewestObserved,
    };
    assert_eq!(
        resolve_discovery_policy::<u8>(
            exact,
            &[],
            None,
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            bounds()
        )
        .unwrap()
        .policy,
        exact
    );
    let widest = DiscoveryPolicy {
        cadence: DiscoveryCadence {
            interval_seconds: n(u32::MAX),
            catch_up: IntervalCatchUp::All,
        },
        recurring_item_limit: n(u32::MAX),
        initial_backfill: InitialBackfill::MostRecentObserved {
            selection_limit: n(u32::MAX),
            admission_limit: n(u32::MAX),
        },
        order: CandidateOrder::OldestObserved,
    };
    let widest_bounds = DiscoveryBounds {
        minimum_interval_seconds: n(u32::MAX),
        max_recurring_items: u32::MAX,
        max_backfill_admissions: u32::MAX,
        max_recent_selection: u32::MAX,
    };
    assert_eq!(
        resolve_discovery_policy::<u8>(
            widest,
            &[],
            None,
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            widest_bounds
        )
        .unwrap()
        .policy,
        widest
    );
}

#[test]
fn initial_candidate_selection_and_admission_have_independent_current_operator_ceilings() {
    use taviolo_core::policy::discovery::{DiscoveryPolicyError, DiscoveryResolutionError};
    let separate = DiscoveryBounds {
        max_backfill_admissions: 4,
        max_recent_selection: 64,
        ..bounds()
    };
    let desired = DiscoveryPolicy {
        initial_backfill: InitialBackfill::MostRecentObserved {
            selection_limit: n(32),
            admission_limit: n(2),
        },
        ..defaults()
    };
    let run = |policy| {
        resolve_discovery_policy::<u8>(
            policy,
            &[],
            None,
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            DiscoveryPatch::default(),
            separate,
        )
    };
    assert_eq!(
        run(desired).unwrap().policy.initial_backfill,
        desired.initial_backfill
    );
    let more_admissions = DiscoveryPolicy {
        initial_backfill: InitialBackfill::MostRecentObserved {
            selection_limit: n(32),
            admission_limit: n(5),
        },
        ..defaults()
    };
    assert_eq!(
        run(more_admissions),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::BackfillAdmissionLimitExceeded {
                requested: 5,
                maximum: 4
            }
        ))
    );
    let more_selected = DiscoveryPolicy {
        initial_backfill: InitialBackfill::MostRecentObserved {
            selection_limit: n(65),
            admission_limit: n(2),
        },
        ..defaults()
    };
    assert_eq!(
        run(more_selected),
        Err(DiscoveryResolutionError::Bounds(
            DiscoveryPolicyError::BackfillSelectionLimitExceeded {
                requested: 65,
                maximum: 64
            }
        ))
    );
}
