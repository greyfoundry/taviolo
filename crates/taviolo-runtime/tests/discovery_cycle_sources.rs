use std::{
    future::Future,
    num::{NonZeroU16, NonZeroU32},
};
use taviolo_core::security::Action;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, AcquisitionKey, DiscoveryCycleId, DiscoveryCycleKey,
        DiscoveryCycleRecord, DiscoveryCycleSourceInput, DiscoveryHttpItem, DiscoveryItemKey,
        DiscoverySourceAliasInput, DiscoverySourceAliasKey, DiscoverySourceIdentifier,
        DiscoverySourceNamespace, DiscoverySourceRecord, HttpAcquisitionRequest, SourceUri,
    },
    local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
    store::{RequestError, StoreClient, StoreOwner},
};
fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn open(root: &std::path::Path) -> StoreOwner {
    StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap()
}
fn setup(root: &std::path::Path) -> ProvisionedScope {
    let s = provision_local_scope(
        root,
        &ProvisioningKey::parse("cycle-source-consumer").unwrap(),
    )
    .unwrap();
    let owner = open(root);
    block_on(async {
        owner
            .client()
            .grant_local_action(s.principal, s.library, Action::CreateJob)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    s
}
async fn source(c: &StoreClient, s: ProvisionedScope, name: &str) -> DiscoverySourceRecord {
    c.register_discovery_source(
        s.principal,
        s.library,
        true,
        &DiscoverySourceNamespace::parse("fixture-account").unwrap(),
        &DiscoverySourceIdentifier::parse(name).unwrap(),
    )
    .await
    .unwrap()
    .source
}
async fn cycle(c: &StoreClient, s: ProvisionedScope, name: &str) -> DiscoveryCycleRecord {
    c.open_discovery_cycle(
        s.principal,
        s.library,
        true,
        &DiscoveryCycleKey::parse(name).unwrap(),
        NonZeroU32::new(4).unwrap(),
    )
    .await
    .unwrap()
    .cycle
}
fn item(cycle: DiscoveryCycleId, index: u32) -> DiscoveryHttpItem {
    DiscoveryHttpItem {
        cycle,
        item_key: DiscoveryItemKey::parse(&format!("item-{index}")).unwrap(),
        request_key: AcquisitionKey::parse(&format!("binding-request-{index}")).unwrap(),
        request: HttpAcquisitionRequest::new(
            SourceUri::from_owned(format!("https://fixture.invalid/binding/{index}")).unwrap(),
            100,
            2,
        )
        .unwrap(),
    }
}

#[test]
fn exact_binding_pins_historical_alias_provenance_after_reassignment_unbinding_close_and_restart() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let (input, saved) = block_on(async {
        let c = owner.client();
        let a = source(&c, s, "creator-A").await;
        let b = source(&c, s, "creator-B").await;
        let namespace = a.namespace.clone();
        let alias = DiscoverySourceAliasKey::parse("@creator").unwrap();
        let first = c
            .revise_discovery_source_alias(
                s.principal,
                s.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: namespace.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(a.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        c.revise_discovery_source_alias(
            s.principal,
            s.library,
            true,
            DiscoverySourceAliasInput {
                namespace: namespace.clone(),
                alias: alias.clone(),
                expected_revision: 1,
                target: Some(b.id),
                observed_at: 200,
            },
        )
        .await
        .unwrap();
        c.revise_discovery_source_alias(
            s.principal,
            s.library,
            true,
            DiscoverySourceAliasInput {
                namespace,
                alias,
                expected_revision: 2,
                target: None,
                observed_at: 300,
            },
        )
        .await
        .unwrap();
        let cycle = cycle(&c, s, "pinned").await;
        let input = DiscoveryCycleSourceInput {
            cycle: cycle.id,
            source: a.id,
            alias: Some(first.alias.reference),
        };
        let bound = c
            .bind_discovery_cycle_source(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(!bound.replayed);
        assert_eq!(bound.binding.source, a.id);
        assert_eq!(bound.binding.alias, Some(first.alias.reference));
        assert_eq!(
            (bound.binding.principal, bound.binding.library),
            (s.principal, s.library)
        );
        assert!(bound.binding.bound_at >= 0);
        c.close_discovery_cycle(s.principal, s.library, true, cycle.id)
            .await
            .unwrap();
        let replay = c
            .bind_discovery_cycle_source(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.binding, bound.binding);
        assert_eq!(
            c.bind_discovery_cycle_source(
                s.principal,
                s.library,
                true,
                DiscoveryCycleSourceInput {
                    source: b.id,
                    ..input
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::SourceConflict))
        );
        assert_eq!(
            c.bind_discovery_cycle_source(
                s.principal,
                s.library,
                true,
                DiscoveryCycleSourceInput {
                    alias: None,
                    ..input
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::SourceConflict))
        );
        owner.shutdown().await.unwrap();
        (input, bound.binding)
    });
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_discovery_cycle_source(s.principal, s.library, true, input.cycle)
                .await
                .unwrap(),
            Some(saved)
        );
        let replay = c
            .bind_discovery_cycle_source(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.binding, saved);
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn first_binding_cannot_attribute_admitted_or_closed_work_but_original_binding_replays_without_refunding()
 {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let source = source(&c, s, "direct-source").await;
        let admitted = cycle(&c, s, "already-admitted").await;
        c.admit_discovery_http_item(
            s.principal,
            s.library,
            true,
            item(admitted.id, 1),
            NonZeroU32::new(16).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            c.bind_discovery_cycle_source(
                s.principal,
                s.library,
                true,
                DiscoveryCycleSourceInput {
                    cycle: admitted.id,
                    source: source.id,
                    alias: None
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(s.principal, s.library, true, admitted.id)
                .await
                .unwrap(),
            None
        );
        let closed = cycle(&c, s, "already-closed").await;
        c.close_discovery_cycle(s.principal, s.library, true, closed.id)
            .await
            .unwrap();
        assert_eq!(
            c.bind_discovery_cycle_source(
                s.principal,
                s.library,
                true,
                DiscoveryCycleSourceInput {
                    cycle: closed.id,
                    source: source.id,
                    alias: None
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CycleClosed))
        );
        let bound = cycle(&c, s, "before-admission").await;
        let input = DiscoveryCycleSourceInput {
            cycle: bound.id,
            source: source.id,
            alias: None,
        };
        let first = c
            .bind_discovery_cycle_source(s.principal, s.library, true, input)
            .await
            .unwrap();
        for index in 2..=5 {
            c.admit_discovery_http_item(
                s.principal,
                s.library,
                true,
                item(bound.id, index),
                NonZeroU32::new(16).unwrap(),
            )
            .await
            .unwrap();
        }
        assert_eq!(
            c.admit_discovery_http_item(
                s.principal,
                s.library,
                true,
                item(bound.id, 6),
                NonZeroU32::new(16).unwrap()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::CycleBudgetExhausted
            ))
        );
        let replay = c
            .bind_discovery_cycle_source(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(first.binding, replay.binding);
        let current = c
            .inspect_discovery_cycle(s.principal, s.library, true, bound.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.admitted, 4);
        assert_eq!(current.item_limit.get(), 4);
        assert!(!current.closed);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn source_target_alias_scope_and_current_permission_are_required_for_binding_and_inspection() {
    let root = tempfile::tempdir().unwrap();
    let own = setup(root.path());
    let second = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("other-library").unwrap(),
    )
    .unwrap();
    let shared = ProvisionedScope {
        principal: own.principal,
        library: second.library,
    };
    assert_ne!(shared.principal.0, shared.library.0);
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        c.grant_local_action(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        let a = source(&c, own, "creator-A").await;
        let b = source(&c, shared, "creator-A").await;
        let cycle = cycle(&c, shared, "shared").await;
        assert_eq!(
            c.bind_discovery_cycle_source(
                shared.principal,
                shared.library,
                true,
                DiscoveryCycleSourceInput {
                    cycle: cycle.id,
                    source: a.id,
                    alias: None
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::SourceConflict))
        );
        let alias = c
            .revise_discovery_source_alias(
                own.principal,
                own.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: a.namespace,
                    alias: DiscoverySourceAliasKey::parse("@other-scope").unwrap(),
                    expected_revision: 0,
                    target: Some(a.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            c.bind_discovery_cycle_source(
                shared.principal,
                shared.library,
                true,
                DiscoveryCycleSourceInput {
                    cycle: cycle.id,
                    source: b.id,
                    alias: Some(alias.alias.reference)
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::SourceConflict))
        );
        let input = DiscoveryCycleSourceInput {
            cycle: cycle.id,
            source: b.id,
            alias: None,
        };
        let saved = c
            .bind_discovery_cycle_source(shared.principal, shared.library, true, input)
            .await
            .unwrap();
        assert_eq!(saved.binding.library, shared.library);
        assert_eq!(
            c.inspect_discovery_cycle_source(own.principal, own.library, true, cycle.id)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.bind_discovery_cycle_source(shared.principal, shared.library, false, input)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.revoke_local_grant(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.bind_discovery_cycle_source(shared.principal, shared.library, true, input)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(shared.principal, shared.library, true, cycle.id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        owner.shutdown().await.unwrap();
    });
}

fn fixture_sql(root: &std::path::Path, sql: &'static str) {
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
fn counts(root: &std::path::Path) -> (i64, i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let result=sqlx::query_as("SELECT (SELECT count(*) FROM discovery_cycle_sources),(SELECT coalesce(sum(admitted),0) FROM discovery_cycles),(SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM discovery_sources)").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        result
    })
}
#[test]
fn ignored_statement_failure_and_unknown_commit_never_acknowledge_or_leave_partial_bindings() {
    for (sql, expected) in [
        (
            "CREATE TRIGGER binding_fixture BEFORE INSERT ON discovery_cycle_sources BEGIN SELECT RAISE(IGNORE); END;",
            AcquisitionError::Integrity,
        ),
        (
            "CREATE TABLE binding_fixture_effect(value INTEGER); CREATE TRIGGER binding_fixture BEFORE INSERT ON discovery_cycle_sources BEGIN INSERT INTO binding_fixture_effect VALUES(1); SELECT RAISE(FAIL,'owned statement fixture'); END;",
            AcquisitionError::Storage,
        ),
        (
            "CREATE TABLE binding_fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE binding_fixture_child(parent INTEGER REFERENCES binding_fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER binding_fixture AFTER INSERT ON discovery_cycle_sources BEGIN INSERT INTO binding_fixture_child VALUES(1); END;",
            AcquisitionError::OutcomeUnknown,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let s = setup(root.path());
        let owner = open(root.path());
        let input = block_on(async {
            let c = owner.client();
            let source = source(&c, s, "fixed").await;
            let cycle = cycle(&c, s, "faults").await;
            owner.shutdown().await.unwrap();
            DiscoveryCycleSourceInput {
                cycle: cycle.id,
                source: source.id,
                alias: None,
            }
        });
        let before = counts(root.path());
        assert_eq!(before, (0, 0, 0, 1));
        fixture_sql(root.path(), sql);
        let owner = open(root.path());
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .bind_discovery_cycle_source(s.principal, s.library, true, input)
                    .await,
                Err(RequestError::Operation(expected))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), before);
        if expected == AcquisitionError::Storage {
            fixture_sql(
                root.path(),
                "CREATE TRIGGER binding_fixture_no_effect BEFORE INSERT ON binding_fixture_effect WHEN (SELECT count(*) FROM binding_fixture_effect)<>0 BEGIN SELECT RAISE(ABORT,'statement effects survived rollback'); END; INSERT INTO binding_fixture_effect VALUES(2);",
            );
        }
        fixture_sql(root.path(), "DROP TRIGGER binding_fixture;");
        let owner = open(root.path());
        block_on(async {
            let saved = owner
                .client()
                .bind_discovery_cycle_source(s.principal, s.library, true, input)
                .await
                .unwrap();
            assert!(!saved.replayed);
            assert_eq!(
                (saved.binding.source, saved.binding.cycle),
                (input.source, input.cycle)
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (1, 0, 0, 1));
        assert!(!root.path().join("acquisition.key").exists());
    }
}
#[test]
fn an_abandoned_polled_binding_reply_recovers_original_metadata_after_acknowledged_close() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let input = block_on(async {
        let c = owner.client();
        let source = source(&c, s, "lost-reply").await;
        let cycle = cycle(&c, s, "lost-reply").await;
        let input = DiscoveryCycleSourceInput {
            cycle: cycle.id,
            source: source.id,
            alias: None,
        };
        let mut reply =
            Box::pin(c.bind_discovery_cycle_source(s.principal, s.library, true, input));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let _ = reply.as_mut().poll(&mut context);
        drop(reply);
        owner.shutdown().await.unwrap();
        input
    });
    assert_eq!(counts(root.path()), (1, 0, 0, 1));
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let original = c
            .inspect_discovery_cycle_source(s.principal, s.library, true, input.cycle)
            .await
            .unwrap()
            .unwrap();
        let saved = c
            .bind_discovery_cycle_source(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(saved.replayed);
        assert_eq!(saved.binding, original);
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn concurrent_source_choices_have_one_immutable_winner_without_changing_the_cycle_budget() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let a = source(&c, s, "choice-A").await;
        let b = source(&c, s, "choice-B").await;
        let cycle = cycle(&c, s, "concurrent").await;
        let input = DiscoveryCycleSourceInput {
            cycle: cycle.id,
            source: a.id,
            alias: None,
        };
        let other = DiscoveryCycleSourceInput {
            source: b.id,
            ..input
        };
        let (first, second) = tokio::join!(
            c.bind_discovery_cycle_source(s.principal, s.library, true, input),
            c.bind_discovery_cycle_source(s.principal, s.library, true, other)
        );
        let winner = match (first, second) {
            (Ok(saved), Err(RequestError::Operation(AcquisitionError::SourceConflict)))
            | (Err(RequestError::Operation(AcquisitionError::SourceConflict)), Ok(saved)) => saved,
            pair => panic!("unexpected choices: {pair:?}"),
        };
        assert!(!winner.replayed);
        assert_eq!(
            c.inspect_discovery_cycle_source(s.principal, s.library, true, cycle.id)
                .await
                .unwrap(),
            Some(winner.binding)
        );
        let current = c
            .inspect_discovery_cycle(s.principal, s.library, true, cycle.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current, cycle);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 0, 0, 2));
}
#[test]
fn explicitly_binding_an_empty_interval_cycle_preserves_its_original_occurrence_and_position() {
    use taviolo_runtime::persistence::acquisitions::{
        IntervalCatchUp, IntervalPolicy, IntervalScheduleKey,
    };
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let source = source(&c, s, "interval-source").await;
        let policy = IntervalPolicy::new(
            100,
            NonZeroU32::new(10).unwrap(),
            IntervalCatchUp::All,
            NonZeroU32::new(4).unwrap(),
        )
        .unwrap();
        let schedule = c
            .revise_interval_schedule(
                s.principal,
                s.library,
                true,
                &IntervalScheduleKey::parse("source-interval").unwrap(),
                0,
                policy,
            )
            .await
            .unwrap()
            .schedule;
        let first = c
            .plan_next_interval_cycle(s.principal, s.library, true, schedule.reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        let before = c
            .inspect_interval_schedule(s.principal, s.library, true, schedule.reference)
            .await
            .unwrap()
            .unwrap();
        let input = DiscoveryCycleSourceInput {
            cycle: first.cycle.id,
            source: source.id,
            alias: None,
        };
        let saved = c
            .bind_discovery_cycle_source(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(!saved.replayed);
        let replay = c
            .plan_next_interval_cycle(s.principal, s.library, true, schedule.reference, None, 135)
            .await
            .unwrap()
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.occurrence, first.occurrence);
        assert_eq!(replay.cycle, first.cycle);
        assert_eq!(
            c.inspect_interval_schedule(s.principal, s.library, true, schedule.reference)
                .await
                .unwrap(),
            Some(before)
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(s.principal, s.library, true, first.cycle.id)
                .await
                .unwrap(),
            Some(saved.binding)
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 0, 0, 1));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn native_binding_constraints_reject_replacement_partial_alias_and_retroactive_attribution() {
    use sqlx::{ConnectOptions, Connection};
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let source = source(&c, s, "native-source").await;
        assert_eq!(source.id.get(), 1);
        let cycle = cycle(&c, s, "native-bound").await;
        assert_eq!(cycle.id.get(), 1);
        c.bind_discovery_cycle_source(
            s.principal,
            s.library,
            true,
            DiscoveryCycleSourceInput {
                cycle: cycle.id,
                source: source.id,
                alias: None,
            },
        )
        .await
        .unwrap();
        let closed = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("native-closed").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle;
        assert_eq!(closed.id.get(), 2);
        c.close_discovery_cycle(s.principal, s.library, true, closed.id)
            .await
            .unwrap();
        let admitted = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("native-admitted").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle;
        assert_eq!(admitted.id.get(), 3);
        c.admit_discovery_http_item(
            s.principal,
            s.library,
            true,
            item(admitted.id, 1),
            NonZeroU32::new(16).unwrap(),
        )
        .await
        .unwrap();
        let partial = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("native-partial-alias").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle;
        assert_eq!(partial.id.get(), 4);
        owner.shutdown().await.unwrap();
    });
    let before = counts(root.path());
    assert_eq!(before, (1, 1, 1, 1));
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        for (index,sql) in [
            "DELETE FROM discovery_cycle_sources WHERE cycle_id=1",
            "UPDATE discovery_cycle_sources SET bound_at=0 WHERE cycle_id=1",
            "INSERT OR REPLACE INTO discovery_cycle_sources(cycle_id,source_id,bound_at) VALUES(1,1,0)",
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,bound_at) VALUES(2,1,100)",
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,bound_at) VALUES(3,1,100)",
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,bound_at) VALUES(999,1,100)",
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,alias_id,alias_revision,bound_at) VALUES(4,1,NULL,1,100)",
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,alias_id,alias_revision,bound_at) VALUES(4,1,1,NULL,100)",
            "INSERT INTO discovery_cycle_sources(cycle_id,source_id,bound_at) VALUES(4,1,-1)",
        ].into_iter().enumerate(){assert!(sqlx::query(sql).execute(&mut c).await.is_err(),"native constraint {index}");}
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(counts(root.path()), before);
}

#[test]
#[ignore = "owned cycle-source child, executed by the bounded recovery parent"]
fn cycle_source_committed_child() {
    use taviolo_core::security::{LibraryId, PrincipalId};
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_CYCLE_BINDING_ROOT").unwrap());
    let s = ProvisionedScope {
        principal: PrincipalId(
            std::env::var("TAVIOLO_CYCLE_BINDING_PRINCIPAL")
                .unwrap()
                .parse()
                .unwrap(),
        ),
        library: LibraryId(
            std::env::var("TAVIOLO_CYCLE_BINDING_LIBRARY")
                .unwrap()
                .parse()
                .unwrap(),
        ),
    };
    let owner = open(&root);
    block_on(async {
        let c = owner.client();
        let a = source(&c, s, "child-A").await;
        let b = source(&c, s, "child-B").await;
        assert_eq!((a.id.get(), b.id.get()), (1, 2));
        let key = DiscoverySourceAliasKey::parse("@process").unwrap();
        let first = c
            .revise_discovery_source_alias(
                s.principal,
                s.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: a.namespace.clone(),
                    alias: key.clone(),
                    expected_revision: 0,
                    target: Some(a.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        assert_eq!(first.alias.reference.alias.get(), 1);
        let cycle = cycle(&c, s, "process").await;
        assert_eq!(cycle.id.get(), 1);
        c.bind_discovery_cycle_source(
            s.principal,
            s.library,
            true,
            DiscoveryCycleSourceInput {
                cycle: cycle.id,
                source: a.id,
                alias: Some(first.alias.reference),
            },
        )
        .await
        .unwrap();
        c.revise_discovery_source_alias(
            s.principal,
            s.library,
            true,
            DiscoverySourceAliasInput {
                namespace: a.namespace,
                alias: key,
                expected_revision: 1,
                target: Some(b.id),
                observed_at: 200,
            },
        )
        .await
        .unwrap();
        c.close_discovery_cycle(s.principal, s.library, true, cycle.id)
            .await
            .unwrap();
    });
    std::fs::write(root.join("cycle-binding.pending"), b"CYCLE_BINDING_READY").unwrap();
    std::fs::rename(
        root.join("cycle-binding.pending"),
        root.join("cycle-binding.checkpoint"),
    )
    .unwrap();
    loop {
        std::thread::park();
    }
}
#[test]
fn actual_killed_owner_recovers_original_cycle_source_after_alias_rebinding_and_cycle_closure() {
    use std::{
        num::NonZeroU64,
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_runtime::persistence::{
        OwnershipError, StateAuthority,
        acquisitions::{DiscoverySourceAliasId, DiscoverySourceAliasRef, DiscoverySourceId},
    };
    use wait_timeout::ChildExt;
    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "cycle_source_committed_child",
                "--nocapture",
            ])
            .env("TAVIOLO_CYCLE_BINDING_ROOT", root.path())
            .env("TAVIOLO_CYCLE_BINDING_PRINCIPAL", s.principal.0.to_string())
            .env("TAVIOLO_CYCLE_BINDING_LIBRARY", s.library.0.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !root.path().join("cycle-binding.checkpoint").exists() {
        assert!(
            Instant::now() < deadline,
            "owned cycle binding checkpoint deadline"
        );
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned binding child exited before checkpoint"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read(root.path().join("cycle-binding.checkpoint")).unwrap(),
        b"CYCLE_BINDING_READY"
    );
    assert!(child.0.try_wait().unwrap().is_none());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    child.0.kill().unwrap();
    let status = child
        .0
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .expect("owned cycle binding reap deadline");
    assert!(!status.success());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let cycle = DiscoveryCycleId::from_u64(1).unwrap();
        let source = DiscoverySourceId::from_u64(1).unwrap();
        let alias = DiscoverySourceAliasRef {
            alias: DiscoverySourceAliasId::from_u64(1).unwrap(),
            revision: NonZeroU64::MIN,
        };
        let input = DiscoveryCycleSourceInput {
            cycle,
            source,
            alias: Some(alias),
        };
        let original = c
            .inspect_discovery_cycle_source(s.principal, s.library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((original.source, original.alias), (source, Some(alias)));
        let current = c
            .resolve_discovery_source_alias(
                s.principal,
                s.library,
                true,
                &DiscoverySourceNamespace::parse("fixture-account").unwrap(),
                &DiscoverySourceAliasKey::parse("@process").unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            current.target,
            Some(DiscoverySourceId::from_u64(2).unwrap())
        );
        assert_eq!(current.reference.revision.get(), 2);
        let replay = c
            .bind_discovery_cycle_source(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.binding, original);
        let cycle = c
            .inspect_discovery_cycle(s.principal, s.library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert!(cycle.closed);
        assert_eq!(cycle.admitted, 0);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 0, 0, 2));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn missing_targets_wrong_alias_observations_and_out_of_range_revisions_leave_the_cycle_unbound() {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::acquisitions::{
        DiscoverySourceAliasId, DiscoverySourceAliasRef, DiscoverySourceId,
    };
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let a = source(&c, s, "selected-A").await;
        let b = source(&c, s, "selected-B").await;
        let cycle = cycle(&c, s, "normal-rejections").await;
        let key = DiscoverySourceAliasKey::parse("@selected").unwrap();
        let first = c
            .revise_discovery_source_alias(
                s.principal,
                s.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: a.namespace.clone(),
                    alias: key.clone(),
                    expected_revision: 0,
                    target: Some(b.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        let unbound = c
            .revise_discovery_source_alias(
                s.principal,
                s.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: a.namespace,
                    alias: key,
                    expected_revision: 1,
                    target: None,
                    observed_at: 200,
                },
            )
            .await
            .unwrap();
        let input = DiscoveryCycleSourceInput {
            cycle: cycle.id,
            source: a.id,
            alias: Some(first.alias.reference),
        };
        for invalid in [
            input,
            DiscoveryCycleSourceInput {
                alias: Some(unbound.alias.reference),
                ..input
            },
            DiscoveryCycleSourceInput {
                source: DiscoverySourceId::from_u64(999).unwrap(),
                alias: None,
                ..input
            },
            DiscoveryCycleSourceInput {
                alias: Some(DiscoverySourceAliasRef {
                    alias: DiscoverySourceAliasId::from_u64(999).unwrap(),
                    revision: NonZeroU64::MIN,
                }),
                ..input
            },
        ] {
            assert_eq!(
                c.bind_discovery_cycle_source(s.principal, s.library, true, invalid)
                    .await,
                Err(RequestError::Operation(AcquisitionError::SourceConflict))
            );
            assert_eq!(
                c.inspect_discovery_cycle_source(s.principal, s.library, true, cycle.id)
                    .await
                    .unwrap(),
                None
            );
        }
        assert_eq!(
            c.bind_discovery_cycle_source(
                s.principal,
                s.library,
                true,
                DiscoveryCycleSourceInput {
                    alias: Some(DiscoverySourceAliasRef {
                        revision: NonZeroU64::new(u64::MAX).unwrap(),
                        ..first.alias.reference
                    }),
                    ..input
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::InvalidId))
        );
        assert_eq!(
            c.bind_discovery_cycle_source(
                s.principal,
                s.library,
                true,
                DiscoveryCycleSourceInput {
                    cycle: DiscoveryCycleId::from_u64(999).unwrap(),
                    alias: None,
                    ..input
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CycleNotFound))
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(
                s.principal,
                s.library,
                true,
                DiscoveryCycleId::from_u64(999).unwrap()
            )
            .await
            .unwrap(),
            None
        );
        assert_eq!(
            c.inspect_discovery_cycle_source(s.principal, s.library, false, cycle.id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_discovery_cycle(s.principal, s.library, true, cycle.id)
                .await
                .unwrap(),
            Some(cycle)
        );
        let saved = c
            .bind_discovery_cycle_source(
                s.principal,
                s.library,
                true,
                DiscoveryCycleSourceInput {
                    source: b.id,
                    ..input
                },
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.binding.alias, Some(first.alias.reference));
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 0, 0, 2));
    assert!(!root.path().join("acquisition.key").exists());
}
