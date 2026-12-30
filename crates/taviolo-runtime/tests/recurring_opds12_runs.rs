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
    adapters::sources::opds::{Opds12Bounds, Opds12Limits},
    persistence::{
        acquisitions::{
            DiscoverySourceIdentifier, DiscoverySourceNamespace, IntervalCatchUp, IntervalPolicy,
            IntervalScheduleKey, Opds12RunAdapter, Opds12SourceConfigurationInput,
            RecurringOpds12RunInput, SourceUri,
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
fn configuration(name: &str) -> Opds12SourceConfigurationInput {
    Opds12SourceConfigurationInput {
        document: SourceUri::from_owned(format!("https://owned.example.test/{name}")).unwrap(),
        limits: Opds12Limits::new(Opds12Bounds {
            bytes: 65536,
            entries: 64,
            depth: 16,
            text: 4096,
            links: 4,
            events: 4096,
            attributes: 32,
            namespaces: 128,
        })
        .unwrap(),
    }
}

#[test]
fn anchored_opds12_run_commits_original_configuration_policy_trigger_and_ready_state_atomically() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("owned-opds12-run").unwrap(),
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
                &DiscoverySourceNamespace::parse("owned-opds12-account").unwrap(),
                &DiscoverySourceIdentifier::parse("stable-opds12").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let config = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                source,
                0,
                configuration("original-opds12"),
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let profile = ProfileKey::parse("opds12-run-profile").unwrap();
        c.revise_local_profile(scope.library, &profile, 0, 2)
            .await
            .unwrap();
        let interest = c
            .revise_recurring_interest(
                scope.principal,
                scope.library,
                true,
                &RecurringInterestKey::parse("owned-opds12-interest").unwrap(),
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
                &IntervalScheduleKey::parse("owned-opds12-schedule").unwrap(),
                0,
                IntervalPolicy::new(100, n(60), IntervalCatchUp::All, n(4)).unwrap(),
            )
            .await
            .unwrap()
            .schedule;
        let bound = c
            .bind_recurring_opds12_schedule(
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
        let input = RecurringOpds12RunInput {
            schedule: schedule.reference,
            previous: None,
            observed_at: 99,
            interest_revision: 1,
            configuration: config,
            alias: None,
            context: context(),
            adapter: Opds12RunAdapter::Opds12V1,
            max_attempts: n(2),
        };
        assert!(
            c.plan_next_recurring_opds12_run(scope.principal, scope.library, true, input)
                .await
                .unwrap()
                .is_none()
        );
        let input = RecurringOpds12RunInput {
            observed_at: 100,
            ..input
        };
        let planned = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, input)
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
        assert_eq!(record.adapter, Opds12RunAdapter::Opds12V1);
        assert_eq!(record.trigger.cycle.admitted, 0);
        let retry = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, input)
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
        c.revise_opds12_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            1,
            configuration("future-opds12"),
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
            .inspect_recurring_opds12_run(scope.principal, scope.library, true, run)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recovered.configuration.reference, original.configuration);
        assert!(!recovered.configuration.current);
        assert_eq!(recovered.policy.interest, interest);
        assert_eq!(recovered.trigger.occurrence.reference, schedule.reference);
        let replay = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, original)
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
    config: taviolo_runtime::persistence::acquisitions::Opds12SourceConfigurationRef,
    context: RecurringInterestContext,
}
impl Fixture {
    fn new(catch_up: IntervalCatchUp) -> Self {
        Self::at_root(tempfile::tempdir().unwrap(), catch_up)
    }
    fn at_root(root: tempfile::TempDir, catch_up: IntervalCatchUp) -> Self {
        let scope =
            provision_local_scope(root.path(), &ProvisioningKey::parse("opds12-runs").unwrap())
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
                    &DiscoverySourceNamespace::parse("opds12-runs-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("stable-source").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            let config = c
                .revise_opds12_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    configuration("owned-opds12"),
                )
                .await
                .unwrap()
                .configuration
                .reference;
            let profile = ProfileKey::parse("opds12-runs-profile").unwrap();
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
            c.bind_recurring_opds12_schedule(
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
    fn input(&self, observed_at: i64) -> RecurringOpds12RunInput {
        RecurringOpds12RunInput {
            schedule: self.schedule.reference,
            previous: None,
            observed_at,
            interest_revision: 1,
            configuration: self.config,
            alias: None,
            context: self.context,
            adapter: Opds12RunAdapter::Opds12V1,
            max_attempts: n(2),
        }
    }
}

#[path = "recurring_opds12_runs/planning.rs"]
mod planning;

#[path = "recurring_opds12_runs/ready.rs"]
mod ready;

#[path = "recurring_opds12_runs/metadata.rs"]
mod metadata;

#[path = "recurring_opds12_runs/contracts.rs"]
mod contracts;

#[path = "recurring_opds12_runs/native.rs"]
mod native;

#[path = "recurring_opds12_runs/recovery.rs"]
mod recovery;

#[path = "recurring_opds12_runs/leases.rs"]
mod leases;

#[path = "recurring_opds12_runs/lease_contracts.rs"]
mod lease_contracts;

#[path = "recurring_opds12_runs/mixed.rs"]
mod mixed;

#[path = "recurring_opds12_runs/json_capacity.rs"]
mod json_capacity;

#[path = "recurring_opds12_runs/transport.rs"]
mod transport;
