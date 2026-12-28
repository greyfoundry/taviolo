use super::*;
use sqlx::{ConnectOptions, Connection};
use taviolo_runtime::persistence::{
    StateAuthority, acquisitions::AcquisitionError, store::RequestError,
};

fn raw(root: &Path, sql: &str) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
}
fn counts(root: &Path) -> (Vec<i64>, Vec<(String, i64)>) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let mut result = Vec::new();
        for table in [
            "catalogue_items",
            "catalogue_item_identities",
            "catalogue_source_items",
            "recurring_pages",
            "recurring_observations",
            "recurring_identity_heads",
            "recurring_candidates",
            "discovery_pages",
            "discovery_page_entries",
            "recurring_selections",
            "recurring_item_charges",
            "discovery_cycle_items",
            "acquisition_state",
            "acquisition_jobs",
            "acquisition_inputs",
            "recurring_source_modes",
            "recurring_source_pages",
            "recurring_source_items",
            "recurring_source_charges",
        ] {
            result.push(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(format!("SELECT count(*) FROM {table}"))
                    .build_query_scalar()
                    .fetch_one(&mut c)
                    .await
                    .unwrap(),
            );
        }
        result.push(
            sqlx::query_scalar("SELECT sum(admitted) FROM discovery_cycles")
                .fetch_one(&mut c)
                .await
                .unwrap(),
        );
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
        (result, sequences)
    })
}
fn source_intent(
    cycle: DiscoveryCycleId,
    representation: taviolo_runtime::persistence::acquisitions::SourceRepresentationRef,
) -> RecurringSourceHttpItem {
    RecurringSourceHttpItem {
        cycle,
        representation,
        request_key: AcquisitionKey::parse("source-fault-original").unwrap(),
        max_bytes: 1024,
        max_attempts: 2,
    }
}

#[test]
fn failed_or_ignored_source_companion_writes_rollback_the_entire_page_or_charge_and_retry_cleanly()
{
    for table in [
        "recurring_source_modes",
        "recurring_source_pages",
        "recurring_source_items",
        "recurring_source_charges",
        "recurring_item_charges",
    ] {
        for ignore in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let (scope, owner, _, cycle) = fixture(root.path());
            let admitting = table.ends_with("charges");
            let reference = if admitting {
                Some(
                    block_on(owner.client().record_recurring_source_page(
                        scope.principal,
                        scope.library,
                        true,
                        input(cycle, "source-fault-page", 0, "first", 123),
                    ))
                    .unwrap()
                    .record
                    .items[0]
                        .representations[0],
                )
            } else {
                None
            };
            block_on(owner.shutdown()).unwrap();
            let before = counts(root.path());
            let action = if ignore {
                "IGNORE"
            } else {
                "ABORT,'owned source write fixture'"
            };
            raw(
                root.path(),
                &format!(
                    "CREATE TRIGGER owned_source_write_fixture BEFORE INSERT ON {table} BEGIN SELECT RAISE({action}); END;"
                ),
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                let result = if let Some(reference) = reference {
                    c.admit_recurring_source_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        source_intent(cycle, reference),
                        limits(),
                    )
                    .await
                    .map(|_| ())
                } else {
                    c.record_recurring_source_page(
                        scope.principal,
                        scope.library,
                        true,
                        input(cycle, "source-fault-page", 0, "first", 123),
                    )
                    .await
                    .map(|_| ())
                };
                assert!(
                    matches!(
                        result,
                        Err(RequestError::Operation(
                            AcquisitionError::Storage | AcquisitionError::Integrity
                        ))
                    ),
                    "{table} ignored={ignore}: {result:?}"
                );
            });
            block_on(owner.shutdown()).unwrap();
            assert_eq!(counts(root.path()), before, "{table} ignored={ignore}");
            raw(root.path(), "DROP TRIGGER owned_source_write_fixture;");
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                if let Some(reference) = reference {
                    let saved = c
                        .admit_recurring_source_http_item(
                            scope.principal,
                            scope.library,
                            true,
                            source_intent(cycle, reference),
                            limits(),
                        )
                        .await
                        .unwrap();
                    assert!(!saved.admission.replayed);
                    assert_eq!(saved.admission.charge.ordinal.get(), 1);
                } else {
                    let saved = c
                        .record_recurring_source_page(
                            scope.principal,
                            scope.library,
                            true,
                            input(cycle, "source-fault-page", 0, "first", 123),
                        )
                        .await
                        .unwrap();
                    assert!(!saved.replayed);
                    assert_eq!(saved.record.page.observations[0].item.get(), 1);
                }
            });
            block_on(owner.shutdown()).unwrap();
        }
    }
}

#[test]
fn uncertain_source_page_or_charge_commit_recovers_on_replaced_connection_and_after_reopen() {
    for admitting in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner, _, cycle) = fixture(root.path());
        let reference = if admitting {
            Some(
                block_on(owner.client().record_recurring_source_page(
                    scope.principal,
                    scope.library,
                    true,
                    input(cycle, "source-uncertain-page", 0, "first", 123),
                ))
                .unwrap()
                .record
                .items[0]
                    .representations[0],
            )
        } else {
            None
        };
        block_on(owner.shutdown()).unwrap();
        let before = counts(root.path());
        let table = if admitting {
            "recurring_source_charges"
        } else {
            "recurring_source_pages"
        };
        raw(
            root.path(),
            &format!(
                "CREATE TABLE owned_source_commit_fixture(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER owned_source_uncertain AFTER INSERT ON {table} BEGIN INSERT INTO owned_source_commit_fixture VALUES(9223372036854775807); END;"
            ),
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            let result = if let Some(reference) = reference {
                c.admit_recurring_source_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    source_intent(cycle, reference),
                    limits(),
                )
                .await
                .map(|_| ())
            } else {
                c.record_recurring_source_page(
                    scope.principal,
                    scope.library,
                    true,
                    input(cycle, "source-uncertain-page", 0, "first", 123),
                )
                .await
                .map(|_| ())
            };
            assert_eq!(
                result,
                Err(RequestError::Operation(AcquisitionError::OutcomeUnknown))
            );
            // The existing owner retires the uncertain connection, then accepts reads
            // on a replacement; it does not invalidate the entire StoreClient.
            assert_eq!(
                c.inspect_discovery_cycle(scope.principal, scope.library, true, cycle)
                    .await
                    .unwrap()
                    .unwrap()
                    .admitted,
                0
            );
        });
        block_on(owner.shutdown()).unwrap();
        assert_eq!(counts(root.path()), before);
        raw(root.path(), "DROP TRIGGER owned_source_uncertain;");
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            if let Some(reference) = reference {
                assert!(
                    !c.admit_recurring_source_http_item(
                        scope.principal,
                        scope.library,
                        true,
                        source_intent(cycle, reference),
                        limits()
                    )
                    .await
                    .unwrap()
                    .admission
                    .replayed
                );
            } else {
                assert!(
                    !c.record_recurring_source_page(
                        scope.principal,
                        scope.library,
                        true,
                        input(cycle, "source-uncertain-page", 0, "first", 123)
                    )
                    .await
                    .unwrap()
                    .replayed
                );
            }
        });
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
#[ignore = "owned committed source fixture invoked and killed by bounded parent test"]
fn source_material_committed_child() {
    use std::io::Write;
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_OWNED_SOURCE_ROOT").unwrap());
    let (scope, owner, interest, cycle) = fixture(&root);
    let page = block_on(owner.client().record_recurring_source_page(
        scope.principal,
        scope.library,
        true,
        input(cycle, "killed-source-page", 0, "first", 123),
    ))
    .unwrap();
    let reference = page.record.items[0].representations[0];
    block_on(owner.client().admit_recurring_source_http_item(
        scope.principal,
        scope.library,
        true,
        source_intent(cycle, reference),
        limits(),
    ))
    .unwrap();
    let mut marker = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(root.join("source-checkpoint-pending"))
        .unwrap();
    marker
        .write_all(
            &serde_json::to_vec(&[
                scope.principal.0 as u64,
                scope.library.0 as u64,
                interest.get(),
                cycle.get(),
            ])
            .unwrap(),
        )
        .unwrap();
    marker.sync_all().unwrap();
    drop(marker);
    std::fs::rename(
        root.join("source-checkpoint-pending"),
        root.join("source-checkpoint"),
    )
    .unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

#[test]
fn actual_killed_owner_reopens_complete_source_material_and_exact_original_charge() {
    use std::{
        num::NonZeroU64,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_core::security::{LibraryId, PrincipalId};
    use taviolo_runtime::persistence::acquisitions::{
        DiscoveryPageRef, RecurringObservationRef, SourceRepresentationRef,
    };
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let mut child = Child(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recovery::source_material_committed_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAVIOLO_OWNED_SOURCE_ROOT", root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let marker = root.path().join("source-checkpoint");
    while !marker.exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned child exited before checkpoint"
        );
        assert!(
            Instant::now() < deadline,
            "owned source checkpoint deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // The child publishes a complete, fsynced bounded marker before parking.
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let data = std::fs::read(marker).unwrap();
    assert!(data.len() <= 256);
    let [p, l, _, cycle]: [u64; 4] = serde_json::from_slice(&data).unwrap();
    let cycle = DiscoveryCycleId::from_u64(cycle).unwrap();
    let reference = SourceRepresentationRef {
        observation: RecurringObservationRef {
            page: DiscoveryPageRef {
                cycle,
                sequence: NonZeroU64::MIN,
            },
            ordinal: NonZeroU16::MIN,
        },
        ordinal: NonZeroU8::MIN,
    };
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let principal = PrincipalId(u128::from(p));
        let library = LibraryId(u128::from(l));
        let page = c
            .record_recurring_source_page(
                principal,
                library,
                true,
                input(cycle, "killed-source-page", 0, "first", 123),
            )
            .await
            .unwrap();
        assert!(page.replayed);
        let saved = c
            .admit_recurring_source_http_item(
                principal,
                library,
                true,
                source_intent(cycle, reference),
                limits(),
            )
            .await
            .unwrap();
        assert!(saved.admission.replayed);
        assert_eq!(saved.admission.charge.ordinal.get(), 1);
        let resolved = c
            .resolve_recurring_source_representation(principal, library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.source.expose_secret(),
            input(cycle, "killed-source-page", 0, "first", 123).items[0].representations[0]
                .source
                .expose_secret()
        );
    });
    block_on(owner.shutdown()).unwrap();
    assert_eq!(counts(root.path()).0.last(), Some(&1));
}
