use std::{
    future::Future,
    num::{NonZeroU16, NonZeroU32},
};
use taviolo_core::security::Action;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, AcquisitionKey, DiscoveryCycleId, DiscoveryCycleKey, DiscoveryHttpItem,
        DiscoveryItemKey, HttpAcquisitionRequest, SourceUri,
    },
    local_authority::{ProvisioningKey, provision_local_scope},
    store::{RequestError, StoreOwner},
};

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn setup(
    root: &std::path::Path,
    name: &str,
) -> taviolo_runtime::persistence::local_authority::ProvisionedScope {
    let scope = provision_local_scope(root, &ProvisioningKey::parse(name).unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    scope
}
fn fixture(root: &std::path::Path, sql: &'static str) {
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

#[test]
fn item_statement_failure_rolls_back_job_input_charge_and_prior_trigger_effects() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path(), "cycle-rollback");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let id = block_on(async {
        let id = owner
            .client()
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("failure").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle
            .id;
        owner.shutdown().await.unwrap();
        id
    });
    fixture(
        root.path(),
        "CREATE TABLE cycle_statement_observations(value INTEGER NOT NULL); CREATE TRIGGER cycle_fixture_failure BEFORE INSERT ON discovery_cycle_items BEGIN INSERT INTO cycle_statement_observations VALUES(1); SELECT RAISE(FAIL,'fixture cycle write failure'); END;",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .admit_discovery_http_item(
                    s.principal,
                    s.library,
                    true,
                    item(id, 1),
                    NonZeroU32::MIN
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Storage))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (0, 0, 0, 0));
    {
        use sqlx::{ConnectOptions, Connection};
        let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .connect()
                .await
                .unwrap();
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM cycle_statement_observations")
                    .fetch_one(&mut c)
                    .await
                    .unwrap(),
                0
            );
            c.close().await.unwrap();
        });
    }
    fixture(root.path(), "DROP TRIGGER cycle_fixture_failure;");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .admit_discovery_http_item(
                    s.principal,
                    s.library,
                    true,
                    item(id, 1),
                    NonZeroU32::MIN
                )
                .await
                .unwrap()
                .ordinal
                .get(),
            1
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 1));
}

#[test]
fn ignored_native_cycle_item_and_close_writes_cannot_acknowledge_missing_effects() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path(), "cycle-ignored");
    fixture(
        root.path(),
        "CREATE TRIGGER cycle_fixture_ignore BEFORE INSERT ON discovery_cycles BEGIN SELECT RAISE(IGNORE); END;",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .open_discovery_cycle(
                    s.principal,
                    s.library,
                    true,
                    &DiscoveryCycleKey::parse("ignored").unwrap(),
                    NonZeroU32::MIN
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        owner.shutdown().await.unwrap();
    });
    fixture(root.path(), "DROP TRIGGER cycle_fixture_ignore;");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let id = block_on(async {
        let id = owner
            .client()
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("ignored").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle
            .id;
        owner.shutdown().await.unwrap();
        id
    });
    fixture(
        root.path(),
        "CREATE TRIGGER cycle_fixture_ignore BEFORE INSERT ON discovery_cycle_items BEGIN SELECT RAISE(IGNORE); END;",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .admit_discovery_http_item(
                    s.principal,
                    s.library,
                    true,
                    item(id, 1),
                    NonZeroU32::MIN
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (0, 0, 0, 0));
    fixture(root.path(), "DROP TRIGGER cycle_fixture_ignore;");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        owner
            .client()
            .admit_discovery_http_item(s.principal, s.library, true, item(id, 1), NonZeroU32::MIN)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    fixture(
        root.path(),
        "CREATE TRIGGER cycle_fixture_ignore BEFORE UPDATE OF closed ON discovery_cycles BEGIN SELECT RAISE(IGNORE); END;",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .close_discovery_cycle(s.principal, s.library, true, id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        assert!(
            !owner
                .client()
                .inspect_discovery_cycle(s.principal, s.library, true, id)
                .await
                .unwrap()
                .unwrap()
                .closed
        );
        owner.shutdown().await.unwrap();
    });
    fixture(root.path(), "DROP TRIGGER cycle_fixture_ignore;");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert!(
            owner
                .client()
                .close_discovery_cycle(s.principal, s.library, true, id)
                .await
                .unwrap()
                .closed
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 1));
}

#[test]
fn cancelled_jobs_keep_the_original_logical_item_charge() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path(), "cycle-cancel");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let id = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("once").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle
            .id;
        let first = c
            .admit_discovery_http_item(s.principal, s.library, true, item(id, 1), NonZeroU32::MIN)
            .await
            .unwrap();
        let stopped = c
            .cancel_acquisition(s.principal, s.library, true, first.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stopped.snapshot.state,
            taviolo_core::jobs::JobState::Cancelled
        );
        assert_eq!(
            c.admit_discovery_http_item(s.principal, s.library, true, item(id, 2), NonZeroU32::MIN)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::CycleBudgetExhausted
            ))
        );
        let replay = c
            .admit_discovery_http_item(s.principal, s.library, true, item(id, 1), NonZeroU32::MIN)
            .await
            .unwrap();
        assert_eq!(replay.record, stopped);
        assert_eq!(replay.ordinal, first.ordinal);
        assert_eq!(replay.cycle.admitted, 1);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 1));
}

#[test]
fn typed_cycle_keys_handles_and_debug_keep_the_existing_bounded_metadata_contract() {
    for value in ["a", "A.Z_0-9", &"z".repeat(64)] {
        assert!(DiscoveryCycleKey::parse(value).is_ok());
        assert!(DiscoveryItemKey::parse(value).is_ok());
    }
    for value in ["", "two words", "é", &"z".repeat(65)] {
        assert!(DiscoveryCycleKey::parse(value).is_err());
        assert!(DiscoveryItemKey::parse(value).is_err());
    }
    for id in [0, u64::MAX] {
        assert_eq!(
            DiscoveryCycleId::from_u64(id),
            Err(AcquisitionError::InvalidId)
        );
    }
    assert_eq!(
        DiscoveryCycleId::from_u64(i64::MAX as u64).unwrap().get(),
        i64::MAX as u64
    );
    assert!(
        !format!("{:?}", DiscoveryCycleKey::parse("private-cycle").unwrap())
            .contains("private-cycle")
    );
    assert!(
        !format!("{:?}", DiscoveryItemKey::parse("private-item").unwrap()).contains("private-item")
    );
    let value = item(DiscoveryCycleId::from_u64(1).unwrap(), 1);
    let debug = format!("{value:?}");
    assert!(
        !debug.contains("fixture.invalid")
            && !debug.contains("cycle-request-1")
            && !debug.contains("item-1")
    );
}

#[test]
fn native_default_connection_preserves_coupled_counts_scope_and_immutable_cycle_receipts() {
    use sqlx::{ConnectOptions, Connection};
    let root = tempfile::tempdir().unwrap();
    let a = setup(root.path(), "cycle-native-a");
    let b = setup(root.path(), "cycle-native-b");
    assert_eq!(
        (a.principal.0, a.library.0, b.principal.0, b.library.0),
        (1, 1, 2, 2)
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let id = c
            .open_discovery_cycle(
                a.principal,
                a.library,
                true,
                &DiscoveryCycleKey::parse("four").unwrap(),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap()
            .cycle
            .id;
        assert_eq!(id.get(), 1);
        for n in 1..=4 {
            assert_eq!(
                c.admit_discovery_http_item(
                    a.principal,
                    a.library,
                    true,
                    item(id, n),
                    NonZeroU32::new(10).unwrap()
                )
                .await
                .unwrap()
                .record
                .id
                .get(),
                u64::from(n)
            );
        }
        assert_eq!(
            c.open_discovery_cycle(
                a.principal,
                a.library,
                true,
                &DiscoveryCycleKey::parse("empty").unwrap(),
                NonZeroU32::new(4).unwrap()
            )
            .await
            .unwrap()
            .cycle
            .id
            .get(),
            2
        );
        for (scope, n) in [(b, 7), (a, 8)] {
            let input = item(id, n);
            c.admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &input.request_key,
                input.request,
                NonZeroU32::new(10).unwrap(),
            )
            .await
            .unwrap();
        }
        owner.shutdown().await.unwrap();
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
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT sqlite_version()")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            "3.54.1"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA trusted_schema")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA recursive_triggers")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            0
        );
        let before:Vec<(i64,String,i64,i64)>=sqlx::query_as("SELECT cycle_id,item_key,ordinal,job_id FROM discovery_cycle_items ORDER BY cycle_id,ordinal").fetch_all(&mut c).await.unwrap();
        for sql in [
            "UPDATE discovery_cycles SET item_limit=9 WHERE id=1",
            "UPDATE discovery_cycles SET admitted=0 WHERE id=1",
            "UPDATE discovery_cycles SET admitted=1 WHERE id=2",
            "DELETE FROM discovery_cycles WHERE id=1",
            "INSERT OR REPLACE INTO discovery_cycles(id,principal_id,library_id,cycle_key,item_limit,created_at) VALUES(2,1,1,'empty',9,1)",
            "INSERT OR REPLACE INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) VALUES(1,1,'empty',9,1)",
            "UPDATE discovery_cycle_items SET item_key='changed' WHERE job_id=1",
            "DELETE FROM discovery_cycle_items WHERE job_id=1",
            "INSERT INTO discovery_cycle_items VALUES(1,'overflow',5,6)",
            "INSERT INTO discovery_cycle_items VALUES(2,'foreign',1,5)",
            "INSERT OR REPLACE INTO discovery_cycle_items VALUES(2,'existing-job',1,1)",
            "INSERT OR REPLACE INTO discovery_cycle_items VALUES(1,'item-1',5,6)",
        ] {
            assert!(
                sqlx::raw_sql(sql).execute(&mut c).await.is_err(),
                "immutable/scoped/count constraint must reject"
            );
        }
        sqlx::query("UPDATE discovery_cycles SET closed=1 WHERE id=2")
            .execute(&mut c)
            .await
            .unwrap();
        for sql in [
            "UPDATE discovery_cycles SET closed=0 WHERE id=2",
            "INSERT INTO discovery_cycle_items VALUES(2,'closed',1,6)",
        ] {
            assert!(sqlx::raw_sql(sql).execute(&mut c).await.is_err());
        }
        assert_eq!(sqlx::query_as::<_,(i64,String,i64,i64)>("SELECT cycle_id,item_key,ordinal,job_id FROM discovery_cycle_items ORDER BY cycle_id,ordinal").fetch_all(&mut c).await.unwrap(),before);
        assert_eq!(
            sqlx::query_as::<_, (i64, i64)>(
                "SELECT admitted,closed FROM discovery_cycles ORDER BY id"
            )
            .fetch_all(&mut c)
            .await
            .unwrap(),
            [(4, 0), (0, 1)]
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("PRAGMA quick_check")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            "ok"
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

#[test]
fn abandoned_admitted_waiter_still_commits_and_owner_shutdown_acknowledges_release() {
    use std::task::{Context, Poll, Waker};
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path(), "cycle-waiter");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let id = block_on(async {
        let c = owner.client();
        let id = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("abandoned").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle
            .id;
        let mut request = Box::pin(c.admit_discovery_http_item(
            s.principal,
            s.library,
            true,
            item(id, 1),
            NonZeroU32::MIN,
        ));
        let mut context = Context::from_waker(Waker::noop());
        assert!(matches!(
            request.as_mut().poll(&mut context),
            Poll::Pending | Poll::Ready(Ok(_))
        ));
        drop(request);
        assert!(StoreOwner::open(root.path(), NonZeroU16::MIN).is_err());
        owner.shutdown().await.unwrap();
        assert!(
            c.inspect_discovery_cycle(s.principal, s.library, true, id)
                .await
                .is_err()
        );
        id
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 1));
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let replay = owner
            .client()
            .admit_discovery_http_item(s.principal, s.library, true, item(id, 1), NonZeroU32::MIN)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.ordinal.get(), 1);
        owner.shutdown().await.unwrap();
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
        let v=sqlx::query_as("SELECT (SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM acquisition_inputs),(SELECT count(*) FROM discovery_cycle_items),(SELECT coalesce(sum(admitted),0) FROM discovery_cycles)").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        v
    })
}

#[test]
fn cycle_open_replay_freezes_the_limit_and_idempotent_close_preserves_history() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path(), "cycle-open");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        let key = DiscoveryCycleKey::parse("weekly").unwrap();
        let first = client
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &key,
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        let admitted = client
            .admit_discovery_http_item(
                s.principal,
                s.library,
                true,
                item(first.cycle.id, 1),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap();
        let replay = client
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &key,
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.cycle, admitted.cycle);
        assert_eq!(
            client
                .open_discovery_cycle(
                    s.principal,
                    s.library,
                    true,
                    &key,
                    NonZeroU32::new(5).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
        let closed = client
            .close_discovery_cycle(s.principal, s.library, true, first.cycle.id)
            .await
            .unwrap();
        assert_eq!(
            client
                .close_discovery_cycle(s.principal, s.library, true, first.cycle.id)
                .await
                .unwrap(),
            closed
        );
        assert_eq!(
            client
                .open_discovery_cycle(
                    s.principal,
                    s.library,
                    true,
                    &key,
                    NonZeroU32::new(4).unwrap()
                )
                .await
                .unwrap()
                .cycle,
            closed
        );
        assert_eq!(
            client
                .admit_discovery_http_item(
                    s.principal,
                    s.library,
                    true,
                    item(first.cycle.id, 2),
                    NonZeroU32::new(8).unwrap()
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::CycleClosed))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 1));
}

#[test]
fn changed_item_input_conflicts_before_closed_or_exhausted_budget_checks() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path(), "cycle-conflict");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let id = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("one").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle
            .id;
        let original = c
            .admit_discovery_http_item(s.principal, s.library, true, item(id, 1), NonZeroU32::MIN)
            .await
            .unwrap();
        c.close_discovery_cycle(s.principal, s.library, true, id)
            .await
            .unwrap();
        for which in 0..4 {
            let mut changed = item(id, 1);
            match which {
                0 => changed.request_key = AcquisitionKey::parse("different-request").unwrap(),
                1 => {
                    changed.request = HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/different".to_owned())
                            .unwrap(),
                        100,
                        2,
                    )
                    .unwrap()
                }
                2 => {
                    changed.request = HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/discovery/1".to_owned())
                            .unwrap(),
                        101,
                        2,
                    )
                    .unwrap()
                }
                _ => {
                    changed.request = HttpAcquisitionRequest::new(
                        SourceUri::from_owned("https://fixture.invalid/discovery/1".to_owned())
                            .unwrap(),
                        100,
                        3,
                    )
                    .unwrap()
                }
            }
            let result = c
                .admit_discovery_http_item(s.principal, s.library, true, changed, NonZeroU32::MIN)
                .await;
            assert!(matches!(
                result,
                Err(RequestError::Operation(
                    AcquisitionError::CycleConflict | AcquisitionError::Conflict
                ))
            ));
        }
        let replay = c
            .admit_discovery_http_item(s.principal, s.library, true, item(id, 1), NonZeroU32::MIN)
            .await
            .unwrap();
        assert_eq!(replay.record, original.record);
        assert_eq!(replay.cycle.admitted, 1);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 1));
}

#[test]
fn queue_pressure_and_existing_job_keys_never_consume_a_new_item_charge() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path(), "cycle-capacity");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let id = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("four").unwrap(),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap()
            .cycle
            .id;
        let first = c
            .admit_discovery_http_item(s.principal, s.library, true, item(id, 1), NonZeroU32::MIN)
            .await
            .unwrap();
        assert_eq!(
            c.admit_discovery_http_item(s.principal, s.library, true, item(id, 2), NonZeroU32::MIN)
                .await,
            Err(RequestError::Operation(AcquisitionError::Capacity))
        );
        let mut duplicate = item(id, 1);
        duplicate.item_key = DiscoveryItemKey::parse("different-item").unwrap();
        assert_eq!(
            c.admit_discovery_http_item(s.principal, s.library, true, duplicate, NonZeroU32::MIN)
                .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
        let second = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("another").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle
            .id;
        assert_eq!(
            c.admit_discovery_http_item(
                s.principal,
                s.library,
                true,
                item(second, 1),
                NonZeroU32::MIN
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
        let manual = item(id, 3);
        c.admit_http_acquisition(
            s.principal,
            s.library,
            true,
            &manual.request_key,
            manual.request,
            NonZeroU32::new(8).unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            c.admit_discovery_http_item(
                s.principal,
                s.library,
                true,
                item(id, 3),
                NonZeroU32::new(8).unwrap()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
        assert_eq!(
            c.inspect_discovery_cycle(s.principal, s.library, true, id)
                .await
                .unwrap()
                .unwrap(),
            first.cycle
        );
        assert_eq!(
            c.inspect_discovery_cycle(s.principal, s.library, true, second)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            0
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (2, 2, 1, 1));
}

#[test]
fn scoped_current_grants_apply_to_metadata_close_and_original_item_replay() {
    let root = tempfile::tempdir().unwrap();
    let a = setup(root.path(), "cycle-scope-a");
    let b = setup(root.path(), "cycle-scope-b");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let id = c
            .open_discovery_cycle(
                a.principal,
                a.library,
                true,
                &DiscoveryCycleKey::parse("shared-name").unwrap(),
                NonZeroU32::MIN,
            )
            .await
            .unwrap()
            .cycle
            .id;
        c.admit_discovery_http_item(a.principal, a.library, true, item(id, 1), NonZeroU32::MIN)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_discovery_cycle(b.principal, b.library, true, id)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.close_discovery_cycle(b.principal, b.library, true, id)
                .await,
            Err(RequestError::Operation(AcquisitionError::CycleNotFound))
        );
        assert_eq!(
            c.admit_discovery_http_item(b.principal, b.library, true, item(id, 1), NonZeroU32::MIN)
                .await,
            Err(RequestError::Operation(AcquisitionError::CycleNotFound))
        );
        assert_eq!(
            c.inspect_discovery_cycle(a.principal, a.library, false, id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.revoke_local_grant(a.principal, a.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.admit_discovery_http_item(a.principal, a.library, true, item(id, 1), NonZeroU32::MIN)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_discovery_cycle(a.principal, a.library, true, id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.close_discovery_cycle(a.principal, a.library, true, id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        let unknown = DiscoveryCycleId::from_u64(999).unwrap();
        assert_eq!(
            c.inspect_discovery_cycle(b.principal, b.library, true, unknown)
                .await
                .unwrap(),
            None
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 1));
}
fn item(
    cycle: taviolo_runtime::persistence::acquisitions::DiscoveryCycleId,
    index: u32,
) -> DiscoveryHttpItem {
    DiscoveryHttpItem {
        cycle,
        item_key: DiscoveryItemKey::parse(&format!("item-{index}")).unwrap(),
        request_key: AcquisitionKey::parse(&format!("cycle-request-{index}")).unwrap(),
        request: HttpAcquisitionRequest::new(
            SourceUri::from_owned(format!("https://fixture.invalid/discovery/{index}")).unwrap(),
            100,
            2,
        )
        .unwrap(),
    }
}

#[test]
fn six_items_four_admissions_survive_restart_and_replay_without_refilling() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("cycle-restart").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (cycle, first) = block_on(async {
        let client = owner.client();
        client
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let opened = client
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("six-four").unwrap(),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap();
        assert!(!opened.replayed);
        assert_eq!(opened.cycle.admitted, 0);
        let first = client
            .admit_discovery_http_item(
                scope.principal,
                scope.library,
                true,
                item(opened.cycle.id, 1),
                NonZeroU32::new(10).unwrap(),
            )
            .await
            .unwrap();
        let second = client
            .admit_discovery_http_item(
                scope.principal,
                scope.library,
                true,
                item(opened.cycle.id, 2),
                NonZeroU32::new(10).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(second.cycle.admitted, 2);
        owner.shutdown().await.unwrap();
        (opened.cycle.id, first)
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        let current = client
            .inspect_discovery_cycle(scope.principal, scope.library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.admitted, 2);
        for index in 3..=4 {
            let admission = client
                .admit_discovery_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    item(cycle, index),
                    NonZeroU32::new(10).unwrap(),
                )
                .await
                .unwrap();
            assert!(!admission.replayed);
            assert_eq!(admission.ordinal.get(), index);
        }
        for index in 5..=6 {
            assert_eq!(
                client
                    .admit_discovery_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        item(cycle, index),
                        NonZeroU32::new(10).unwrap()
                    )
                    .await,
                Err(RequestError::Operation(
                    AcquisitionError::CycleBudgetExhausted
                ))
            );
        }
        let closed = client
            .close_discovery_cycle(scope.principal, scope.library, true, cycle)
            .await
            .unwrap();
        assert!(closed.closed);
        assert_eq!(closed.admitted, 4);
        let replay = client
            .admit_discovery_http_item(
                scope.principal,
                scope.library,
                true,
                item(cycle, 1),
                NonZeroU32::MIN,
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, first.record);
        assert_eq!(replay.ordinal, first.ordinal);
        assert_eq!(replay.cycle, closed);
        let queue = client
            .list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                std::num::NonZeroU8::new(8).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(queue.entries.len(), 4);
        owner.shutdown().await.unwrap();
    });
}
