//! Live due-run pages retain original native identities without dispatching work.
use super::*;
use taviolo_runtime::persistence::acquisitions::{
    IntervalSchedulePosition, Opds12RunMode, Opds12RunReadyQuery,
};

#[test]
fn xml_due_run_pages_are_bounded_ordered_and_separate_observation_from_pending_modes() {
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap();
        let second = c
            .plan_next_recurring_opds12_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: first.record.trigger.occurrence.tick,
                    }),
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap();
        let third = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: second.record.trigger.occurrence.tick,
                    }),
                    ..f.input(220)
                },
            )
            .await
            .unwrap()
            .unwrap();
        let query = Opds12RunReadyQuery {
            source: f.config.source,
            mode: Opds12RunMode::Observe,
            due_at: 500,
            after: None,
            limit: NonZeroU8::MIN,
        };
        let page = c
            .list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, true, query)
            .await
            .unwrap();
        assert_eq!(page.entries, vec![first.record.clone()]);
        let next = page.next.expect("another original observe run is due");
        let page = c
            .list_ready_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12RunReadyQuery {
                    after: Some(next),
                    ..query
                },
            )
            .await
            .unwrap();
        assert_eq!(page.entries, vec![third.record.clone()]);
        assert_eq!(page.next, None);
        let pending = c
            .list_ready_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12RunReadyQuery {
                    mode: Opds12RunMode::PendingDrain,
                    ..query
                },
            )
            .await
            .unwrap();
        assert_eq!(pending.entries, vec![second.record]);
        assert_eq!(pending.next, None);
        for original in [first.record, third.record] {
            assert_eq!(
                c.inspect_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    original.id
                )
                .await
                .unwrap()
                .unwrap(),
                original,
            );
            assert!(
                c.inspect_recurring_opds12_run_lease(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    original.id
                )
                .await
                .unwrap()
                .is_none()
            );
        }
        f.owner.shutdown().await.unwrap();
    });
}

fn query(f: &Fixture, due_at: i64) -> Opds12RunReadyQuery {
    Opds12RunReadyQuery {
        source: f.config.source,
        mode: Opds12RunMode::Observe,
        due_at,
        after: None,
        limit: NonZeroU8::MIN,
    }
}

#[test]
fn xml_due_ties_use_native_ids_and_bound_cursors_to_source_mode_and_cutoff_before_enqueue() {
    use taviolo_runtime::persistence::{
        acquisitions::{AcquisitionError, DiscoverySourceId},
        store::RequestError,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    let (query, cursor) = block_on(async {
        let c = f.owner.client();
        let mut originals = Vec::new();
        for revision in 1..=3 {
            let reference = if revision == 1 {
                f.schedule.reference
            } else {
                c.revise_interval_schedule(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    &IntervalScheduleKey::parse("schedule").unwrap(),
                    revision - 1,
                    IntervalPolicy::new(100, n(60), IntervalCatchUp::All, n(4)).unwrap(),
                )
                .await
                .unwrap()
                .schedule
                .reference
            };
            originals.push(
                c.plan_next_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    RecurringOpds12RunInput {
                        schedule: reference,
                        ..f.input(100)
                    },
                )
                .await
                .unwrap()
                .unwrap()
                .record,
            );
        }
        let query = query(&f, 100);
        assert!(
            c.list_ready_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12RunReadyQuery {
                    due_at: 99,
                    ..query
                }
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
        let mut after = None;
        let mut first = None;
        for (index, original) in originals.iter().enumerate() {
            let page = c
                .list_ready_recurring_opds12_runs(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    Opds12RunReadyQuery { after, ..query },
                )
                .await
                .unwrap();
            assert_eq!(&page.entries, std::slice::from_ref(original));
            if index < 2 {
                let next = page.next.unwrap();
                assert_eq!(next.run(), original.id);
                assert_eq!(next.not_before(), 100);
                if first.is_none() {
                    first = Some(next);
                }
                after = Some(next);
            } else {
                assert_eq!(page.next, None);
            }
        }
        (query, first.unwrap())
    });
    let c = f.owner.client();
    block_on(f.owner.shutdown()).unwrap();
    block_on(async {
        assert_eq!(
            c.list_ready_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12RunReadyQuery {
                    due_at: -1,
                    ..query
                }
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Clock)
        );
        for changed in [
            Opds12RunReadyQuery {
                due_at: 101,
                after: Some(cursor),
                ..query
            },
            Opds12RunReadyQuery {
                mode: Opds12RunMode::PendingDrain,
                after: Some(cursor),
                ..query
            },
            Opds12RunReadyQuery {
                source: DiscoverySourceId::from_u64(i64::MAX as u64).unwrap(),
                after: Some(cursor),
                ..query
            },
        ] {
            assert_eq!(
                c.list_ready_recurring_opds12_runs(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    changed
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidOpds12Run)
            );
        }
    });
}

#[test]
fn xml_due_inspection_excludes_cancelled_and_future_runs_but_does_not_claim_disabled_or_keyless_work()
 {
    use taviolo_runtime::persistence::{
        acquisitions::{AcquisitionError, Opds12RunClaimLimits},
        store::RequestError,
    };
    let f = Fixture::new(IntervalCatchUp::All);
    let (ready, query) = block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        let ready = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: first.trigger.occurrence.tick,
                    }),
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        c.plan_next_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            RecurringOpds12RunInput {
                previous: Some(IntervalSchedulePosition {
                    reference: f.schedule.reference,
                    tick: ready.trigger.occurrence.tick,
                }),
                ..f.input(220)
            },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            c.cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, first.id)
                .await
                .unwrap()
                .state,
            JobState::Cancelled
        );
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
        let query = query(&f, 200);
        let page = c
            .list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, true, query)
            .await
            .unwrap();
        assert_eq!(page.entries, vec![ready.clone()]);
        assert_eq!(page.next, None);
        assert_eq!(
            c.claim_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                ready.id,
                Opds12RunClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                    opds: configuration("bounds").limits
                }
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        (ready, query)
    });
    block_on(f.owner.shutdown()).unwrap();
    // This is newly created disposable synthetic state, after positive owner shutdown.
    std::fs::remove_file(f.root.path().join("acquisition.key")).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let page = c
            .list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, true, query)
            .await
            .unwrap();
        assert_eq!(page.entries, vec![ready]);
        assert_eq!(page.next, None);
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn xml_due_pages_require_current_grants_and_keep_foreign_sources_empty_without_state_effects() {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let f = Fixture::new(IntervalCatchUp::All);
    let original = block_on(async {
        let c = f.owner.client();
        c.plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record
    });
    block_on(f.owner.shutdown()).unwrap();
    let foreign = provision_local_scope(
        f.root.path(),
        &ProvisioningKey::parse("foreign-due-inspection").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(foreign.principal, foreign.library, Action::CreateJob)
            .await
            .unwrap();
        let query = Opds12RunReadyQuery {
            source: f.config.source,
            mode: Opds12RunMode::Observe,
            due_at: 100,
            after: None,
            limit: NonZeroU8::MIN,
        };
        let page = c
            .list_ready_recurring_opds12_runs(foreign.principal, foreign.library, true, query)
            .await
            .unwrap();
        assert!(page.entries.is_empty());
        assert_eq!(page.next, None);
        assert_eq!(
            c.list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, false, query)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, true, query)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, true, query)
                .await
                .unwrap()
                .entries,
            vec![original.clone()]
        );
        assert_eq!(
            c.inspect_recurring_opds12_run(f.scope.principal, f.scope.library, true, original.id)
                .await
                .unwrap()
                .unwrap(),
            original
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn xml_due_live_pages_skip_new_earlier_rows_until_restart_and_include_zero_due_time() {
    let f = Fixture::new(IntervalCatchUp::All);
    block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap()
            .record;
        let second = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: first.trigger.occurrence.tick,
                    }),
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let query = query(&f, 500);
        let page = c
            .list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, true, query)
            .await
            .unwrap();
        assert_eq!(page.entries, vec![first]);
        let cursor = page.next.unwrap();
        assert_eq!(
            c.cancel_recurring_opds12_run(f.scope.principal, f.scope.library, true, second.id)
                .await
                .unwrap()
                .state,
            JobState::Cancelled
        );
        let revision = c
            .revise_interval_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                &IntervalScheduleKey::parse("schedule").unwrap(),
                1,
                IntervalPolicy::new(0, n(60), IntervalCatchUp::All, n(4)).unwrap(),
            )
            .await
            .unwrap()
            .schedule
            .reference;
        let earlier = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    schedule: revision,
                    ..f.input(0)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        assert_eq!(earlier.state, JobState::Ready { not_before: 0 });
        let continued = c
            .list_ready_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12RunReadyQuery {
                    after: Some(cursor),
                    ..query
                },
            )
            .await
            .unwrap();
        assert!(continued.entries.is_empty());
        assert_eq!(continued.next, None);
        let restarted = c
            .list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, true, query)
            .await
            .unwrap();
        assert_eq!(restarted.entries, vec![earlier.clone()]);
        let zero_cursor = restarted.next.unwrap();
        assert_eq!(zero_cursor.run(), earlier.id);
        assert_eq!(zero_cursor.not_before(), 0);
        let zero = c
            .list_ready_recurring_opds12_runs(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12RunReadyQuery { due_at: 0, ..query },
            )
            .await
            .unwrap();
        assert_eq!(zero.entries, vec![earlier]);
        assert_eq!(zero.next, None);
        f.owner.shutdown().await.unwrap();
    });
}

#[test]
fn native_ready_pages_preserve_originals_modes_cursors_grants_and_owner_closure() {
    use taviolo_runtime::{
        configuration::BootstrapConfig,
        execution::native,
        persistence::{StateAuthority, acquisitions::DiscoverySourceId},
    };
    let f = Fixture::new(IntervalCatchUp::All);
    let (first, pending, last) = block_on(async {
        let c = f.owner.client();
        let first = c
            .plan_next_recurring_opds12_run(f.scope.principal, f.scope.library, true, f.input(100))
            .await
            .unwrap()
            .unwrap();
        let second = c
            .plan_next_recurring_opds12_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: first.record.trigger.occurrence.tick,
                    }),
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap();
        let third = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: second.record.trigger.occurrence.tick,
                    }),
                    ..f.input(220)
                },
            )
            .await
            .unwrap()
            .unwrap();
        (first.record, second.record, third.record)
    });
    block_on(f.owner.shutdown()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("operator.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "state_root": f.root.path(), "max_parallelism": 8,
        }))
        .unwrap(),
    )
    .unwrap();
    let config = BootstrapConfig::from_file(&path).unwrap();
    let query = Opds12RunReadyQuery {
        source: f.config.source,
        mode: Opds12RunMode::Observe,
        due_at: 500,
        after: None,
        limit: NonZeroU8::MIN,
    };
    let page = native::list_ready_recurring_opds12_runs(&config, f.scope, query).unwrap();
    assert_eq!(page.entries, vec![first.clone()]);
    let next = page.next.expect("one more original observe row is due");
    let rest = native::list_ready_recurring_opds12_runs(
        &config,
        f.scope,
        Opds12RunReadyQuery {
            after: Some(next),
            ..query
        },
    )
    .unwrap();
    assert_eq!(rest.entries, vec![last.clone()]);
    assert_eq!(rest.next, None);
    let drain = native::list_ready_recurring_opds12_runs(
        &config,
        f.scope,
        Opds12RunReadyQuery {
            mode: Opds12RunMode::PendingDrain,
            ..query
        },
    )
    .unwrap();
    assert_eq!(drain.entries, vec![pending.clone()]);
    assert_eq!(drain.next, None);
    for invalid in [
        Opds12RunReadyQuery {
            due_at: -1,
            ..query
        },
        Opds12RunReadyQuery {
            source: DiscoverySourceId::from_u64(999_999).unwrap(),
            after: Some(next),
            ..query
        },
        Opds12RunReadyQuery {
            due_at: 501,
            after: Some(next),
            ..query
        },
        Opds12RunReadyQuery {
            mode: Opds12RunMode::PendingDrain,
            after: Some(next),
            ..query
        },
    ] {
        assert!(native::list_ready_recurring_opds12_runs(&config, f.scope, invalid).is_err());
    }
    let empty = native::list_ready_recurring_opds12_runs(
        &config,
        f.scope,
        Opds12RunReadyQuery {
            source: DiscoverySourceId::from_u64(999_999).unwrap(),
            ..query
        },
    )
    .unwrap();
    assert!(empty.entries.is_empty());
    assert_eq!(empty.next, None);
    native::set_download_grant(&config, f.scope, false).unwrap();
    assert!(native::list_ready_recurring_opds12_runs(&config, f.scope, query).is_err());
    native::set_download_grant(&config, f.scope, true).unwrap();
    for original in [first, pending, last] {
        assert_eq!(
            native::inspect_recurring_opds12_run(&config, f.scope, original.id).unwrap(),
            Some(original)
        );
    }
    // Successful and rejected native calls both return after acknowledged owner shutdown.
    let authority = StateAuthority::try_acquire(f.root.path()).unwrap();
    drop(authority);
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let unchanged = c
            .list_ready_recurring_opds12_runs(f.scope.principal, f.scope.library, true, query)
            .await
            .unwrap();
        assert_eq!(unchanged.entries, page.entries);
        assert_eq!(unchanged.next, page.next);
        assert!(
            c.inspect_recurring_opds12_run_lease(
                f.scope.principal,
                f.scope.library,
                true,
                next.run()
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_recurring_opds12_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                next.run()
            )
            .await
            .unwrap()
            .is_none()
        );
        owner.shutdown().await.unwrap();
    });
}
