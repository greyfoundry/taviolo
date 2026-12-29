use super::*;
#[test]
fn opds12_anchored_all_and_latest_runs_reuse_native_ticks_and_explain_omissions_without_completion_drift()
 {
    use taviolo_runtime::persistence::acquisitions::IntervalSchedulePosition;
    for catch_up in [IntervalCatchUp::All, IntervalCatchUp::Latest] {
        let f = Fixture::new(catch_up);
        block_on(async {
            let c = f.owner.client();
            let first = c
                .plan_next_recurring_opds12_run(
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
            let rollback = RecurringOpds12RunInput {
                previous: Some(position),
                observed_at: 90,
                ..f.input(185)
            };
            assert!(
                c.plan_next_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    rollback
                )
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
                .plan_next_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    RecurringOpds12RunInput {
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
fn opds12_complete_retry_identity_refuses_changed_cutoff_attempt_budget_context_configuration_revision_or_alias()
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
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap()
            .unwrap();
        let next = c
            .revise_opds12_source_configuration(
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
                    namespace: DiscoverySourceNamespace::parse("opds12-runs-account").unwrap(),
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
            RecurringOpds12RunInput {
                observed_at: 101,
                ..input
            },
            RecurringOpds12RunInput {
                max_attempts: n(3),
                ..input
            },
            RecurringOpds12RunInput {
                interest_revision: 2,
                ..input
            },
            RecurringOpds12RunInput {
                configuration: next,
                ..input
            },
            RecurringOpds12RunInput {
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
                c.plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, changed)
                    .await
                    .unwrap_err(),
                RequestError::Operation(AcquisitionError::Opds12RunConflict)
            );
        }
        let replay = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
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
fn opds12_configuration_edits_select_only_future_runs_without_resetting_interval_position_or_retargeting_old_runs()
 {
    use taviolo_runtime::persistence::{
        acquisitions::{AcquisitionError, IntervalSchedulePosition},
        store::RequestError,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap();
        let configuration = c
            .revise_opds12_source_configuration(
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
        let input = RecurringOpds12RunInput {
            previous: Some(IntervalSchedulePosition {
                reference: f.schedule.reference,
                tick: 0,
            }),
            ..f.input(160)
        };
        assert_eq!(
            c.plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12RunConflict)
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
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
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
            .inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, first.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old.configuration.reference, f.config);
        assert!(!old.configuration.current);
        f.owner.shutdown().await.unwrap();
    });
}
