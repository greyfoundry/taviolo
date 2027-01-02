use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryCadencePreference,
        DiscoveryPreferenceBounds, DiscoveryPreferencePatch, DiscoveryPreferencePolicy,
        InitialBackfill,
    },
    security::Action,
    subscriptions::{
        calendars::{
            CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
            CalendarGap, CalendarTime, CalendarZoneRef,
        },
        intervals::IntervalCatchUp,
    },
};
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, DiscoveryCycleKey, DiscoverySourceIdentifier, DiscoverySourceNamespace,
        RecurringCyclePreferenceInput, RecurringCyclePurpose,
    },
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{
        DiscoveryPreferenceProfileInput, DiscoveryProfileValueSource, ProfileKey, ProfileParent,
        ProfileResolutionContext,
    },
    recurring_interests::{
        RecurringInterestKey, RecurringInterestPreferenceContext, RecurringInterestPreferenceInput,
    },
    store::{RequestError, StoreOwner},
};

fn n(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
fn calendar() -> DiscoveryCadencePreference {
    DiscoveryCadencePreference::Calendar(CalendarDefinition {
        anchor: CalendarDate::new(2027, 2, 28).unwrap(),
        time: CalendarTime::new(1, 30, 0).unwrap(),
        cadence: CalendarCadence::Daily {
            every: NonZeroU16::new(2).unwrap(),
        },
        zone: CalendarZoneRef::new("Owned/Unadopted", [17; 32]).unwrap(),
        catch_up: CalendarCatchUp::All,
        gap: CalendarGap::Reject,
        fold: CalendarFold::Both,
    })
}
fn context() -> RecurringInterestPreferenceContext {
    RecurringInterestPreferenceContext {
        parallelism: ProfileResolutionContext {
            default_parallelism: 2,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: 8,
        },
        default_discovery: DiscoveryPreferencePolicy {
            cadence: DiscoveryCadencePreference::Interval(DiscoveryCadence {
                interval_seconds: n(300),
                catch_up: IntervalCatchUp::Latest,
            }),
            recurring_item_limit: n(8),
            initial_backfill: InitialBackfill::Disabled,
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPreferencePatch::default(),
        operation_discovery: DiscoveryPreferencePatch::default(),
        discovery_bounds: DiscoveryPreferenceBounds {
            calendar_allowed: true,
            discovery: DiscoveryBounds {
                minimum_interval_seconds: n(30),
                max_recurring_items: 16,
                max_backfill_admissions: 4,
                max_recent_selection: 64,
            },
        },
    }
}

struct Fixture {
    root: tempfile::TempDir,
    scope: taviolo_runtime::persistence::local_authority::ProvisionedScope,
    owner: StoreOwner,
    input: RecurringCyclePreferenceInput,
    interest:
        taviolo_runtime::persistence::recurring_interests::RecurringInterestPreferenceSnapshot,
    intent: RecurringInterestPreferenceInput,
    desired: DiscoveryPreferenceProfileInput,
}
fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-cycle-preferences").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (input, interest, intent, desired) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let profile = ProfileKey::parse("calendar-cycle").unwrap();
        let desired = DiscoveryPreferenceProfileInput {
            parallelism: NonZeroU16::new(4),
            parent: None,
            discovery: DiscoveryPreferencePatch {
                cadence: Some(calendar()),
                recurring_item_limit: Some(n(4)),
                initial_backfill: Some(InitialBackfill::AllDiscovered {
                    admission_limit: n(2),
                }),
                order: Some(CandidateOrder::NewestObserved),
            },
        };
        c.revise_discovery_preference_profile(scope.library, &profile, 0, &desired)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-account").unwrap(),
                &DiscoverySourceIdentifier::parse("owned-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let key = RecurringInterestKey::parse("owned-interest").unwrap();
        let intent = RecurringInterestPreferenceInput {
            source,
            profile: ProfileParent {
                key: profile.clone(),
                revision: 1,
            },
            enabled: true,
            discovery: DiscoveryPreferencePatch {
                recurring_item_limit: Some(n(3)),
                ..Default::default()
            },
        };
        let interest = c
            .revise_recurring_interest_preferences(
                scope.principal,
                scope.library,
                true,
                &key,
                0,
                &intent,
            )
            .await
            .unwrap()
            .snapshot;
        let cycle = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("owned-policy").unwrap(),
                n(3),
            )
            .await
            .unwrap()
            .cycle;
        let input = RecurringCyclePreferenceInput {
            cycle: cycle.id,
            interest: interest.interest.id,
            revision: 1,
            purpose: RecurringCyclePurpose::Recurring,
            alias: None,
            context: context(),
        };
        (input, interest, intent, desired)
    });
    Fixture {
        root,
        scope,
        owner,
        input,
        interest,
        intent,
        desired,
    }
}
#[test]
fn whole_cadence_cycle_observation_keeps_exact_original_kind_context_origins_and_cold_retry() {
    let Fixture {
        root,
        scope,
        owner,
        input,
        interest,
        intent,
        desired,
    } = fixture();
    let profile = intent.profile.key.clone();
    let key = RecurringInterestKey::parse("owned-interest").unwrap();
    let (input, saved) = block_on(async {
        let c = owner.client();
        let saved = c
            .bind_recurring_cycle_preferences(scope.principal, scope.library, true, input.clone())
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.snapshot.schema_version, 2);
        assert_eq!(saved.snapshot.interest, interest);
        assert_eq!(saved.snapshot.context, input.context);
        assert_eq!(saved.snapshot.explanation.policy.cadence, calendar());
        assert_eq!(saved.snapshot.explanation.policy.recurring_item_limit, n(3));
        assert_eq!(saved.snapshot.explanation.parallelism.value.get(), 4);
        assert_eq!(
            saved.snapshot.explanation.origins.cadence,
            DiscoveryProfileValueSource::ProfileRevision(intent.profile.clone())
        );
        assert_eq!(
            saved.snapshot.explanation.origins.recurring_item_limit,
            DiscoveryProfileValueSource::SubscriptionOverride
        );
        assert_eq!(
            c.inspect_recurring_cycle_policy(scope.principal, scope.library, true, input.cycle)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        use taviolo_runtime::persistence::acquisitions::{
            DiscoveryPageEnd, DiscoveryPageInput, DiscoveryPageKey,
        };
        assert_eq!(
            c.record_discovery_page(
                scope.principal,
                scope.library,
                true,
                DiscoveryPageInput {
                    cycle: input.cycle,
                    key: DiscoveryPageKey::parse("owned-manual-page").unwrap(),
                    expected_previous: 0,
                    observed_at: 100,
                    end: DiscoveryPageEnd::Exhausted,
                    items: Vec::new(),
                }
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringCycleInterface
            ))
        );
        assert_eq!(
            c.inspect_discovery_page_head(scope.principal, scope.library, true, input.cycle)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringCycleInterface
            ))
        );
        assert!(!root.path().join("acquisition.key").exists());
        let mut later = desired;
        later.discovery.cadence = Some(input.context.default_discovery.cadence.clone());
        c.revise_discovery_preference_profile(scope.library, &profile, 1, &later)
            .await
            .unwrap();
        let mut disabled = intent;
        disabled.enabled = false;
        disabled.profile.revision = 2;
        c.revise_recurring_interest_preferences(
            scope.principal,
            scope.library,
            true,
            &key,
            1,
            &disabled,
        )
        .await
        .unwrap();
        c.close_discovery_cycle(scope.principal, scope.library, true, input.cycle)
            .await
            .unwrap();
        let replay = c
            .bind_recurring_cycle_preferences(scope.principal, scope.library, true, input.clone())
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.snapshot, saved.snapshot);
        let mut changed = input.clone();
        changed.context.discovery_bounds.calendar_allowed = false;
        assert_eq!(
            c.bind_recurring_cycle_preferences(scope.principal, scope.library, true, changed)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringPolicyConflict
            ))
        );
        assert_eq!(
            c.inspect_recurring_cycle_preferences(
                scope.principal,
                scope.library,
                false,
                input.cycle
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        (input, saved)
    });
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_cycle_preferences(
                scope.principal,
                scope.library,
                true,
                input.cycle
            )
            .await
            .unwrap(),
            Some(saved.snapshot.clone())
        );
        assert_eq!(
            c.bind_recurring_cycle_preferences(scope.principal, scope.library, true, input)
                .await
                .unwrap()
                .snapshot,
            saved.snapshot
        );
    });
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn whole_cadence_binding_rechecks_independent_current_conditions_and_one_backfill_without_partial_binding()
 {
    let Fixture {
        root,
        scope,
        owner,
        input,
        ..
    } = fixture();
    block_on(async {
        let c = owner.client();
        for change in [
            |cx: &mut RecurringInterestPreferenceContext| {
                cx.discovery_bounds.calendar_allowed = false
            },
            |cx: &mut RecurringInterestPreferenceContext| {
                cx.discovery_bounds.discovery.max_recurring_items = 2
            },
            |cx: &mut RecurringInterestPreferenceContext| {
                cx.discovery_bounds.discovery.max_backfill_admissions = 1
            },
            |cx: &mut RecurringInterestPreferenceContext| cx.parallelism.operator_ceiling = 3,
            |cx: &mut RecurringInterestPreferenceContext| {
                cx.operation_discovery.initial_backfill =
                    Some(InitialBackfill::MostRecentObserved {
                        selection_limit: n(65),
                        admission_limit: n(1),
                    })
            },
            |cx: &mut RecurringInterestPreferenceContext| {
                cx.operation_discovery.recurring_item_limit = Some(n(4))
            },
        ] {
            let mut changed = input.clone();
            change(&mut changed.context);
            assert_eq!(
                c.bind_recurring_cycle_preferences(scope.principal, scope.library, true, changed)
                    .await,
                Err(RequestError::Operation(
                    AcquisitionError::InvalidRecurringPolicy
                ))
            );
            assert_eq!(
                c.inspect_recurring_cycle_preferences(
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
                c.inspect_discovery_cycle_source(scope.principal, scope.library, true, input.cycle)
                    .await
                    .unwrap(),
                None
            );
            assert_eq!(
                c.inspect_discovery_cycle(scope.principal, scope.library, true, input.cycle)
                    .await
                    .unwrap()
                    .unwrap()
                    .admitted,
                0
            );
        }
        let mut stale = input.clone();
        stale.revision = 2;
        assert_eq!(
            c.bind_recurring_cycle_preferences(scope.principal, scope.library, true, stale)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::RecurringPolicyConflict
            ))
        );
        let saved = c
            .bind_recurring_cycle_preferences(scope.principal, scope.library, true, input.clone())
            .await
            .unwrap();
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.bind_recurring_cycle_preferences(scope.principal, scope.library, true, input.clone())
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_recurring_cycle_preferences(
                scope.principal,
                scope.library,
                true,
                input.cycle
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.bind_recurring_cycle_preferences(scope.principal, scope.library, true, input.clone())
                .await
                .unwrap()
                .snapshot,
            saved.snapshot
        );
        let mut backfill = input.clone();
        backfill.purpose = RecurringCyclePurpose::InitialBackfill;
        for key in ["owned-backfill-first", "owned-backfill-second"] {
            backfill.cycle = c
                .open_discovery_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoveryCycleKey::parse(key).unwrap(),
                    n(2),
                )
                .await
                .unwrap()
                .cycle
                .id;
            let result = c
                .bind_recurring_cycle_preferences(
                    scope.principal,
                    scope.library,
                    true,
                    backfill.clone(),
                )
                .await;
            if key == "owned-backfill-first" {
                let first = result.unwrap();
                assert_eq!(
                    first.snapshot.purpose,
                    RecurringCyclePurpose::InitialBackfill
                );
                assert_eq!(first.snapshot.binding.source, saved.snapshot.binding.source);
            } else {
                assert_eq!(
                    result,
                    Err(RequestError::Operation(
                        AcquisitionError::RecurringPolicyConflict
                    ))
                );
                assert_eq!(
                    c.inspect_discovery_cycle_source(
                        scope.principal,
                        scope.library,
                        true,
                        backfill.cycle
                    )
                    .await
                    .unwrap(),
                    None
                );
            }
        }
    });
    block_on(owner.shutdown()).unwrap();
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn whole_cadence_cycle_alias_keeps_original_revision_after_rebinding_and_never_retargets_source() {
    use taviolo_runtime::persistence::acquisitions::{
        DiscoverySourceAliasInput, DiscoverySourceAliasKey,
    };
    let Fixture {
        root,
        scope,
        owner,
        mut input,
        interest,
        ..
    } = fixture();
    block_on(async {
        let c = owner.client();
        let namespace = DiscoverySourceNamespace::parse("owned-account").unwrap();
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
            .bind_recurring_cycle_preferences(scope.principal, scope.library, true, input.clone())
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
            .bind_recurring_cycle_preferences(scope.principal, scope.library, true, input.clone())
            .await
            .unwrap();
        assert!(recovered.replayed);
        assert_eq!(recovered.snapshot, saved);
        assert_eq!(
            c.inspect_recurring_cycle_preferences(
                scope.principal,
                scope.library,
                true,
                input.cycle
            )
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
            c.bind_recurring_cycle_preferences(scope.principal, scope.library, true, wrong.clone())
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
            .bind_recurring_cycle_preferences(scope.principal, scope.library, true, wrong.clone())
            .await
            .unwrap()
            .snapshot;
        assert_eq!(historical.binding.source, interest.interest.source);
        assert_eq!(historical.binding.alias, Some(first_alias));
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
fn whole_cadence_failed_or_ignored_policy_source_writes_rollback_snapshot_binding_and_observer_effects()
 {
    for table in ["discovery_cycle_sources", "recurring_cycle_policies"] {
        for mode in ["failed", "ignored"] {
            let Fixture {
                root,
                scope,
                owner,
                input,
                ..
            } = fixture();
            block_on(owner.shutdown()).unwrap();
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
                    c.bind_recurring_cycle_preferences(
                        scope.principal,
                        scope.library,
                        true,
                        input.clone()
                    )
                    .await,
                    Err(RequestError::Operation(if mode == "failed" {
                        AcquisitionError::Storage
                    } else {
                        AcquisitionError::Integrity
                    }))
                );
                assert_eq!(
                    c.inspect_recurring_cycle_preferences(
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
                    .bind_recurring_cycle_preferences(
                        scope.principal,
                        scope.library,
                        true,
                        input.clone(),
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                let replay = c
                    .bind_recurring_cycle_preferences(
                        scope.principal,
                        scope.library,
                        true,
                        input.clone(),
                    )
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
fn whole_cadence_deferred_commit_is_unknown_then_reopens_without_partial_binding_before_exact_retry()
 {
    for prebound in [false, true] {
        let Fixture {
            root,
            scope,
            owner,
            input,
            ..
        } = fixture();
        block_on(owner.shutdown()).unwrap();
        if prebound {
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                use taviolo_runtime::persistence::acquisitions::DiscoveryCycleSourceInput;
                let c = owner.client();
                let interest = c
                    .inspect_recurring_interest_preferences(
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
                c.bind_recurring_cycle_preferences(
                    scope.principal,
                    scope.library,
                    true,
                    input.clone()
                )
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
                c.inspect_recurring_cycle_preferences(
                    scope.principal,
                    scope.library,
                    true,
                    input.cycle
                )
                .await
                .unwrap(),
                None
            );
            let saved = c
                .bind_recurring_cycle_preferences(
                    scope.principal,
                    scope.library,
                    true,
                    input.clone(),
                )
                .await
                .unwrap();
            assert!(!saved.replayed);
            let repeated = c
                .bind_recurring_cycle_preferences(
                    scope.principal,
                    scope.library,
                    true,
                    input.clone(),
                )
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
