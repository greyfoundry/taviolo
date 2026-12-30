use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use taviolo_core::{
    jobs::JobState,
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        InitialBackfill,
    },
    security::Action,
};
use taviolo_runtime::{
    adapters::sources::opds::OpdsLimits,
    persistence::{
        acquisitions::{
            DiscoverySourceIdentifier, DiscoverySourceNamespace, IntervalCatchUp, IntervalPolicy,
            IntervalScheduleKey, Opds2RunAdapter, Opds2SourceConfigurationInput,
            RecurringOpds2RunInput, SourceUri,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
        local_profiles::{ProfileKey, ProfileParent, ProfileResolutionContext},
        recurring_interests::{
            RecurringInterestContext, RecurringInterestInput, RecurringInterestKey,
        },
        store::StoreOwner,
    },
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
                interval_seconds: n(60),
                catch_up: IntervalCatchUp::All,
            },
            recurring_item_limit: n(4),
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
fn configuration(name: &str) -> Opds2SourceConfigurationInput {
    Opds2SourceConfigurationInput {
        document: SourceUri::from_owned(format!("https://owned.example.test/{name}")).unwrap(),
        limits: OpdsLimits::new(65536, 64, 16, 4096, 4, 4096).unwrap(),
    }
}

#[test]
fn anchored_opds2_run_commits_original_configuration_policy_trigger_and_ready_state_atomically() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-opds2-run").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (run, original, interest, schedule) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-opds2-account").unwrap(),
                &DiscoverySourceIdentifier::parse("stable-opds2").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let config = c
            .revise_opds2_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                configuration("original-opds2"),
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let profile = ProfileKey::parse("opds2-run-profile").unwrap();
        c.revise_local_profile(scope.library, &profile, 0, 2)
            .await
            .unwrap();
        let interest = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("owned-opds2-interest").unwrap(),
                0,
                &RecurringInterestInput {
                    source,
                    profile: ProfileParent {
                        key: profile,
                        revision: 1,
                    },
                    enabled: true,
                    discovery: DiscoveryPatch::default(),
                },
            )
            .await
            .unwrap()
            .snapshot;
        let schedule = c
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("owned-opds2-schedule").unwrap(),
                0,
                IntervalPolicy::new(100, n(60), IntervalCatchUp::All, n(4)).unwrap(),
            )
            .await
            .unwrap()
            .schedule;
        let bound = c
            .bind_recurring_opds2_schedule(
                scope.principal,
                scope.library,
                true,
                interest.interest.id,
                schedule.reference.schedule,
            )
            .await
            .unwrap();
        assert!(!bound.replayed);
        assert_eq!(bound.binding.source, source);
        assert_eq!(bound.binding.interest, interest.interest.id);
        let input = RecurringOpds2RunInput {
            schedule: schedule.reference,
            previous: None,
            observed_at: 99,
            interest_revision: 1,
            configuration: config,
            alias: None,
            context: context(),
            adapter: Opds2RunAdapter::Opds2V1,
            max_attempts: n(2),
        };
        assert!(
            c.plan_next_recurring_opds2_run(scope.principal, scope.library, true, input)
                .await
                .unwrap()
                .is_none()
        );
        let input = RecurringOpds2RunInput {
            observed_at: 100,
            ..input
        };
        let planned = c
            .plan_next_recurring_opds2_run(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(!planned.replayed);
        let record = planned.record;
        assert_eq!(record.trigger.occurrence.tick, 0);
        assert_eq!(record.trigger.occurrence.scheduled_for, 100);
        assert_eq!(record.trigger.cycle.item_limit.get(), 4);
        assert_eq!(record.policy.interest, interest);
        assert_eq!(record.policy.context, context());
        assert_eq!(record.policy.binding.source, source);
        assert_eq!(record.configuration.reference, config);
        assert_eq!(record.state, JobState::Ready { not_before: 100 });
        assert_eq!(record.attempts, 0);
        assert_eq!(record.max_attempts.get(), 2);
        assert_eq!(record.adapter, Opds2RunAdapter::Opds2V1);
        assert_eq!(record.trigger.cycle.admitted, 0);
        let retry = c
            .plan_next_recurring_opds2_run(scope.principal, scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.record.id, record.id);
        assert_eq!(retry.record.recorded_at, record.recorded_at);
        assert!(
            c.list_http_acquisitions(scope.principal, scope.library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
        c.revise_opds2_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            1,
            configuration("future-opds2"),
        )
        .await
        .unwrap();
        (record.id, input, interest, schedule)
    });
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let recovered = c
            .inspect_recurring_opds2_run(scope.principal, scope.library, true, run)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recovered.configuration.reference, original.configuration);
        assert!(!recovered.configuration.current);
        assert_eq!(recovered.policy.interest, interest);
        assert_eq!(recovered.trigger.occurrence.reference, schedule.reference);
        let replay = c
            .plan_next_recurring_opds2_run(scope.principal, scope.library, true, original)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, run);
        assert_eq!(replay.record.state, JobState::Ready { not_before: 100 });
        owner.shutdown().await.unwrap();
    });
}

struct Fixture {
    root: tempfile::TempDir,
    scope: taviolo_runtime::persistence::local_authority::ProvisionedScope,
    owner: StoreOwner,
    interest: taviolo_runtime::persistence::recurring_interests::RecurringInterestSnapshot,
    schedule: taviolo_runtime::persistence::acquisitions::IntervalScheduleRecord,
    config: taviolo_runtime::persistence::acquisitions::Opds2SourceConfigurationRef,
    context: RecurringInterestContext,
}
impl Fixture {
    fn new(catch_up: IntervalCatchUp) -> Self {
        Self::at_root(tempfile::tempdir().unwrap(), catch_up)
    }
    fn at_root(root: tempfile::TempDir, catch_up: IntervalCatchUp) -> Self {
        let scope =
            provision_local_scope(root.path(), &ProvisioningKey::parse("opds2-runs").unwrap())
                .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let mut context = context();
        context.default_discovery.cadence.catch_up = catch_up;
        let (interest, schedule, config) = block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let source = c
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoverySourceNamespace::parse("opds2-runs-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("stable-source").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            let config = c
                .revise_opds2_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    configuration("owned-opds2"),
                )
                .await
                .unwrap()
                .configuration
                .reference;
            let profile = ProfileKey::parse("opds2-runs-profile").unwrap();
            c.revise_local_profile(scope.library, &profile, 0, 2)
                .await
                .unwrap();
            let interest = c
                .revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &RecurringInterestKey::parse("interest").unwrap(),
                    0,
                    &RecurringInterestInput {
                        source,
                        profile: ProfileParent {
                            key: profile,
                            revision: 1,
                        },
                        enabled: true,
                        discovery: DiscoveryPatch::default(),
                    },
                )
                .await
                .unwrap()
                .snapshot;
            let schedule = c
                .revise_interval_schedule(
                    scope.principal,
                    scope.library,
                    true,
                    &IntervalScheduleKey::parse("schedule").unwrap(),
                    0,
                    IntervalPolicy::new(100, n(60), catch_up, n(4)).unwrap(),
                )
                .await
                .unwrap()
                .schedule;
            c.bind_recurring_opds2_schedule(
                scope.principal,
                scope.library,
                true,
                interest.interest.id,
                schedule.reference.schedule,
            )
            .await
            .unwrap();
            (interest, schedule, config)
        });
        Self {
            root,
            scope,
            owner,
            interest,
            schedule,
            config,
            context,
        }
    }
    fn input(&self, observed_at: i64) -> RecurringOpds2RunInput {
        RecurringOpds2RunInput {
            schedule: self.schedule.reference,
            previous: None,
            observed_at,
            interest_revision: 1,
            configuration: self.config,
            alias: None,
            context: self.context,
            adapter: Opds2RunAdapter::Opds2V1,
            max_attempts: n(2),
        }
    }
}

#[test]
fn opds2_anchored_all_and_latest_runs_reuse_native_ticks_and_explain_omissions_without_completion_drift()
 {
    use taviolo_runtime::persistence::acquisitions::IntervalSchedulePosition;
    for catch_up in [IntervalCatchUp::All, IntervalCatchUp::Latest] {
        let f = Fixture::new(catch_up);
        block_on(async {
            let c = f.owner.client();
            let first = c
                .plan_next_recurring_opds2_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.input(185),
                )
                .await
                .unwrap()
                .unwrap();
            let tick = if catch_up == IntervalCatchUp::All {
                0
            } else {
                1
            };
            assert_eq!(first.record.trigger.occurrence.tick, tick);
            assert_eq!(
                first.record.trigger.occurrence.scheduled_for,
                100 + tick as i64 * 60
            );
            assert_eq!(first.record.trigger.skipped_due, tick);
            let position = IntervalSchedulePosition {
                reference: f.schedule.reference,
                tick,
            };
            let rollback = RecurringOpds2RunInput {
                previous: Some(position),
                observed_at: 90,
                ..f.input(185)
            };
            assert!(
                c.plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, rollback)
                    .await
                    .unwrap()
                    .is_none()
            );
            assert_eq!(
                c.inspect_interval_schedule(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.schedule.reference
                )
                .await
                .unwrap()
                .unwrap()
                .last,
                Some(position)
            );
            let second = c
                .plan_next_recurring_opds2_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    RecurringOpds2RunInput {
                        previous: Some(position),
                        observed_at: 240,
                        ..f.input(185)
                    },
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                second.record.trigger.occurrence.tick,
                if catch_up == IntervalCatchUp::All {
                    1
                } else {
                    2
                }
            );
            assert_eq!(second.record.trigger.cycle.admitted, 0);
            assert_ne!(first.record.id, second.record.id);
            f.owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn opds2_complete_retry_identity_refuses_changed_cutoff_attempt_budget_context_configuration_revision_or_alias()
 {
    use taviolo_runtime::persistence::{
        acquisitions::{AcquisitionError, DiscoverySourceAliasInput, DiscoverySourceAliasKey},
        store::RequestError,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let input = f.input(100);
        let original = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        let next = c
            .revise_opds2_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                1,
                configuration("future-input"),
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let alias = c
            .revise_discovery_source_alias(
                f.scope.principal,
                f.scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: DiscoverySourceNamespace::parse("opds2-runs-account").unwrap(),
                    alias: DiscoverySourceAliasKey::parse("handle").unwrap(),
                    expected_revision: 0,
                    target: Some(f.config.source),
                    observed_at: 1,
                },
            )
            .await
            .unwrap()
            .alias
            .reference;
        let mut changes = vec![
            RecurringOpds2RunInput {
                observed_at: 101,
                ..input
            },
            RecurringOpds2RunInput {
                max_attempts: n(3),
                ..input
            },
            RecurringOpds2RunInput {
                interest_revision: 2,
                ..input
            },
            RecurringOpds2RunInput {
                configuration: next,
                ..input
            },
            RecurringOpds2RunInput {
                alias: Some(alias),
                ..input
            },
        ];
        for i in 0..3 {
            let mut changed = input;
            match i {
                0 => changed.context.parallelism.operator_ceiling = 7,
                1 => changed.context.default_discovery.order = CandidateOrder::NewestObserved,
                _ => changed.context.discovery_bounds.max_recent_selection = 63,
            }
            changes.push(changed);
        }
        for changed in changes {
            assert_eq!(
                c.plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, changed)
                    .await
                    .unwrap_err(),
                RequestError::Operation(AcquisitionError::Opds2RunConflict)
            );
        }
        let replay = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.id, original.record.id);
        assert_eq!(replay.record.recorded_at, original.record.recorded_at);
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds2_configuration_edits_select_only_future_runs_without_resetting_interval_position_or_retargeting_old_runs()
 {
    use taviolo_runtime::persistence::{
        acquisitions::{AcquisitionError, IntervalSchedulePosition},
        store::RequestError,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap();
        let configuration = c
            .revise_opds2_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                1,
                configuration("future-input"),
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let input = RecurringOpds2RunInput {
            previous: Some(IntervalSchedulePosition {
                reference: f.schedule.reference,
                tick: 0,
            }),
            ..f.input(160)
        };
        assert_eq!(
            c.plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2RunConflict)
        );
        assert_eq!(
            c.inspect_interval_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                f.schedule.reference
            )
            .await
            .unwrap()
            .unwrap()
            .last
            .unwrap()
            .tick,
            0
        );
        let next = c
            .plan_next_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds2RunInput {
                    configuration,
                    ..input
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next.record.trigger.occurrence.tick, 1);
        assert_eq!(next.record.trigger.occurrence.scheduled_for, 160);
        assert_eq!(next.record.configuration.reference, configuration);
        let old = c
            .inspect_recurring_opds2_run(f.scope.principal, f.scope.library, true, first.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old.configuration.reference, f.config);
        assert!(!old.configuration.current);
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds2_key_loss_does_not_create_a_key_or_block_due_metadata_planning_and_original_recovery() {
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("saved-owned.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert!(
            c.plan_next_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds2RunInput {
                    observed_at: 99,
                    ..input
                }
            )
            .await
            .unwrap()
            .is_none()
        );
        let run = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(run.record.configuration.reference, input.configuration);
        assert!(
            c.plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
                .await
                .unwrap()
                .unwrap()
                .replayed
        );
        assert!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::MIN
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!f.root.path().join("acquisition.key").exists());
}

#[test]
fn opds2_disabled_or_revoked_intent_blocks_new_runs_while_original_complete_receipts_keep_their_identity()
 {
    use taviolo_runtime::persistence::{
        acquisitions::{AcquisitionError, IntervalSchedulePosition},
        recurring_interests::RecurringInterestInput,
        store::RequestError,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let input = f.input(100);
        let first = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        c.revise_recurring_interest(
            f.scope.principal,
            f.scope.library,
            true,
            &RecurringInterestKey::parse("interest").unwrap(),
            1,
            &RecurringInterestInput {
                source: f.config.source,
                profile: f.interest.profile.clone(),
                enabled: false,
                discovery: DiscoveryPatch::default(),
            },
        )
        .await
        .unwrap();
        let next = RecurringOpds2RunInput {
            previous: Some(IntervalSchedulePosition {
                reference: f.schedule.reference,
                tick: 0,
            }),
            interest_revision: 2,
            ..f.input(160)
        };
        assert_eq!(
            c.plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, next)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        let old = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        assert!(old.replayed);
        assert_eq!(old.record.id, first.record.id);
        assert_eq!(old.record.policy.interest.revision, 1);
        c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn opds2_generic_interval_planning_cannot_commit_partial_work_for_a_bound_opds2_schedule() {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.plan_next_interval_cycle(
                f.scope.principal,
                f.scope.library,
                true,
                f.schedule.reference,
                None,
                100
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2RunInterface)
        );
        assert!(
            c.inspect_interval_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                f.schedule.reference
            )
            .await
            .unwrap()
            .unwrap()
            .last
            .is_none()
        );
        let first = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.record.trigger.occurrence.tick, 0);
        assert_eq!(first.record.trigger.cycle.id.get(), 1);
        f.owner.shutdown().await.unwrap();
    });
}

#[path = "recurring_opds2_runs/leases.rs"]
mod leases;

#[path = "recurring_opds2_runs/mixed.rs"]
mod mixed;

#[test]
fn opds2_generic_page_writes_and_manual_close_refuse_a_run_owned_cycle_before_private_key_access() {
    use taviolo_runtime::persistence::{
        acquisitions::{
            AcquisitionError, DiscoveryEligibility, DiscoveryPageEnd, DiscoveryPageKey,
            RecurringPageInput, RecurringPageItemInput, RecurringSourcePageInput, SourceAdapterTag,
            SourceItemMaterialInput, SourcePublicationInput,
        },
        catalogue::SourceItemIdentifier,
        store::RequestError,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    let input = f.input(100);
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("saved-owned.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let run = c
            .plan_next_recurring_opds2_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let page = RecurringPageInput {
            cycle: run.trigger.cycle.id,
            key: DiscoveryPageKey::parse("owned-page").unwrap(),
            expected_previous: 0,
            observed_at: 100,
            end: DiscoveryPageEnd::Exhausted,
            items: vec![RecurringPageItemInput {
                identifier: SourceItemIdentifier::parse("owned-item").unwrap(),
                eligibility: DiscoveryEligibility::Eligible,
                published_at: None,
            }],
        };
        assert!(matches!(
            c.record_recurring_discovery_page(
                f.scope.principal,
                f.scope.library,
                true,
                page.clone()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Opds2RunInterface))
        ));
        let source = RecurringSourcePageInput {
            page,
            adapter: SourceAdapterTag::parse("rss-atom-v1").unwrap(),
            document: SourceUri::from_owned("https://owned.example.test/owned-opds2".into())
                .unwrap(),
            continuation: None,
            items: vec![SourceItemMaterialInput {
                publication: SourcePublicationInput {
                    raw: None,
                    unix_seconds: None,
                },
                representations: vec![],
            }],
        };
        assert!(matches!(
            c.record_recurring_source_page(f.scope.principal, f.scope.library, true, source)
                .await,
            Err(RequestError::Operation(AcquisitionError::Opds2RunInterface))
        ));
        assert_eq!(
            c.close_discovery_cycle(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds2RunInterface)
        );
        let retained = c
            .inspect_recurring_opds2_run(f.scope.principal, f.scope.library, true, run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.attempts, 0);
        assert!(!retained.trigger.cycle.closed);
        assert_eq!(retained.trigger.cycle.admitted, 0);
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}

#[path = "recurring_opds2_runs/contracts.rs"]
mod contracts;

#[path = "recurring_opds2_runs/native.rs"]
mod native;

#[path = "recurring_opds2_runs/recovery.rs"]
mod recovery;

#[path = "recurring_opds2_runs/transport.rs"]
mod transport;

#[path = "recurring_opds2_runs/ready.rs"]
mod ready;
