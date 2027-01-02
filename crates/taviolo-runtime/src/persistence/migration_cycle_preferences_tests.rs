//! Genuine accepted46 state retains every old policy, dependent row and native file.
use super::{
    StateAuthority, migrations, native43_fixture, native46_cycle_fixture, prepare_database,
    sqlite::prepare_with,
};
use sqlx::{ConnectOptions, Connection};
use std::path::Path;

type Schema = Vec<(String, String, String, Option<String>)>;
type Edge = (
    String,
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
);
type Link = (
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
);
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    rows: Vec<(&'static str, Vec<Vec<String>>)>,
    schema: Schema,
    edges: Vec<Edge>,
    policy_rowids: Vec<(i64, i64, i64)>,
}
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
fn prepare47(root: &Path) -> Result<super::DatabaseReport, super::DatabaseError> {
    prepare_with(root, migrations::embedded()[..47].to_vec())
}
fn snapshot(root: &Path) -> Snapshot {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .pragma("query_only", "ON")
            .connect()
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            1
        );
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        let rows = native46_cycle_fixture::rows(&mut c).await;
        let schema = native43_fixture::schema(&mut c).await;
        let policy_rowids = sqlx::query_as(
            "SELECT rowid,cycle_id,schema_version FROM recurring_cycle_policies ORDER BY rowid",
        )
        .fetch_all(&mut c)
        .await
        .unwrap();
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        let mut edges = Vec::new();
        for table in tables {
            let links: Vec<Link> = sqlx::query_as(r#"SELECT id,seq,"table","from","to",on_update,on_delete,"match" FROM pragma_foreign_key_list(?)"#)
                .bind(&table).fetch_all(&mut c).await.unwrap();
            edges.extend(links.into_iter().map(
                |(id, seq, parent, from, to, update, delete, matching)| {
                    (
                        table.clone(),
                        id,
                        seq,
                        parent,
                        from,
                        to,
                        update,
                        delete,
                        matching,
                    )
                },
            ));
        }
        edges.sort();
        c.close().await.unwrap();
        Snapshot {
            rows,
            schema,
            edges,
            policy_rowids,
        }
    })
}
fn verify_retained(original: &Snapshot, current: &Snapshot) {
    assert_eq!(original.rows.len(), 127);
    assert_eq!(
        original.rows, current.rows,
        "all original46 columns, rows and ledger prefix remain exact"
    );
    assert_eq!(
        original.edges, current.edges,
        "all foreign key bindings and actions remain exact"
    );
    assert_eq!(original.policy_rowids, current.policy_rowids);
    let mut expected = original.schema.clone();
    let table = expected
        .iter_mut()
        .find(|r| r.0 == "table" && r.1 == "recurring_cycle_policies")
        .unwrap();
    let sql = table.3.as_ref().unwrap();
    assert_eq!(sql.matches("CHECK(schema_version=1)").count(), 1);
    table.3 = Some(sql.replace("CHECK(schema_version=1)", "CHECK(schema_version IN(1,2))"));
    assert_eq!(
        current.schema, expected,
        "only the declared stored-kind constraint changes; every trigger/index and all other SQL stay exact"
    );
    let children: Vec<_> = original
        .edges
        .iter()
        .filter(|e| e.3 == "recurring_cycle_policies")
        .collect();
    assert_eq!(children.len(), 9);
    assert!(children.iter().all(|e| e.7 == "RESTRICT"));
}
#[test]
fn accepted46_cycle_policies_and_all_nine_restrict_children_survive47_and_reprepare() {
    let root = tempfile::tempdir().unwrap();
    native46_cycle_fixture::restore(root.path());
    let original = snapshot(root.path());
    assert_eq!(original.policy_rowids, [(1, 1, 1)]);
    assert_eq!(prepare47(root.path()).unwrap().schema_version, 47);
    let current = snapshot(root.path());
    verify_retained(&original, &current);
    assert_eq!(prepare47(root.path()).unwrap().schema_version, 47);
    assert_eq!(snapshot(root.path()), current);
}
#[test]
fn accepted46_cycle47_ddl_failure_rolls_back_every_row_rowid_schema_and_ledger_entry() {
    use sqlx::{
        SqlStr,
        migrate::{Migration, MigrationType},
    };
    let root = tempfile::tempdir().unwrap();
    native46_cycle_fixture::restore(root.path());
    let original = snapshot(root.path());
    let mut history = migrations::embedded()[..47].to_vec();
    assert_eq!(history.pop().unwrap().version, 47);
    history.push(Migration::new(
        47,
        "owned cycle47 rollback control".into(),
        MigrationType::Simple,
        SqlStr::from_static(concat!(
            include_str!("../../migrations/0047_calendar_cycle_preferences.sql"),
            "\nCREATE TABLE recurring_cycle_policies(id INTEGER);\n"
        )),
        false,
    ));
    assert!(prepare_with(root.path(), history).is_err());
    assert_eq!(snapshot(root.path()), original);
    assert_eq!(prepare47(root.path()).unwrap().schema_version, 47);
    verify_retained(&original, &snapshot(root.path()));
}
#[test]
fn incomplete_cycle_parent_restoration_cannot_commit_or_record47_history() {
    use sqlx::{
        AssertSqlSafe, SqlSafeStr,
        migrate::{Migration, MigrationType},
    };
    let root = tempfile::tempdir().unwrap();
    native46_cycle_fixture::restore(root.path());
    let original = snapshot(root.path());
    let sql = include_str!("../../migrations/0047_calendar_cycle_preferences.sql");
    let marker = "FROM cycle_policies_v46_copy ORDER BY cycle_id;";
    assert_eq!(sql.matches(marker).count(), 1);
    let incomplete = sql.replace(
        marker,
        "FROM cycle_policies_v46_copy WHERE 0 ORDER BY cycle_id;",
    );
    let mut history = migrations::embedded()[..47].to_vec();
    assert_eq!(history.pop().unwrap().version, 47);
    history.push(Migration::new(
        47,
        "owned incomplete cycle restoration".into(),
        MigrationType::Simple,
        AssertSqlSafe(incomplete).into_sql_str(),
        false,
    ));
    assert!(prepare_with(root.path(), history).is_err());
    assert_eq!(snapshot(root.path()), original);
    assert_eq!(prepare47(root.path()).unwrap().schema_version, 47);
    verify_retained(&original, &snapshot(root.path()));
}
fn copy_closed(from: &Path, to: &Path) {
    assert!(
        !from.join("state.sqlite3-wal").exists()
            || from.join("state.sqlite3-wal").metadata().unwrap().len() == 0
    );
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/native-v46-cycle-preference-base.json"
    ))
    .unwrap();
    for name in fixture["directories"].as_array().unwrap() {
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let mut builder = builder;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(to.join(name.as_str().unwrap())).unwrap();
    }
    for name in fixture["files"].as_object().unwrap().keys() {
        let source = from.join(name);
        let target = to.join(name);
        assert!(source.is_file() && !source.is_symlink());
        std::fs::copy(&source, &target).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .unwrap()
            .sync_all()
            .unwrap();
        assert!(std::fs::read(&source).unwrap() == std::fs::read(&target).unwrap());
    }
}
#[test]
fn separate_cold46_and47_copies_retain_legacy_kind_and_old46_reader_refuses47_without_changes() {
    use super::{DatabaseError, acquisitions::DiscoveryCycleId, store::StoreOwner};
    use sqlx::migrate::MigrateError;
    use std::num::NonZeroU16;
    use taviolo_core::security::{LibraryId, PrincipalId};
    let root = tempfile::tempdir().unwrap();
    native46_cycle_fixture::restore(root.path());
    let original = snapshot(root.path());
    let backup46 = tempfile::tempdir().unwrap();
    copy_closed(root.path(), backup46.path());
    let restored46 = tempfile::tempdir().unwrap();
    copy_closed(backup46.path(), restored46.path());
    let old = migrations::embedded()[..46].to_vec();
    assert_eq!(
        prepare_with(restored46.path(), old.clone())
            .unwrap()
            .schema_version,
        46
    );
    assert_eq!(snapshot(restored46.path()), original);
    assert_eq!(prepare47(root.path()).unwrap().schema_version, 47);
    let current = snapshot(root.path());
    verify_retained(&original, &current);
    let backup47 = tempfile::tempdir().unwrap();
    copy_closed(root.path(), backup47.path());
    let restored47 = tempfile::tempdir().unwrap();
    copy_closed(backup47.path(), restored47.path());
    assert!(matches!(
        prepare_with(restored47.path(), old),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(47)))
    ));
    assert_eq!(snapshot(restored47.path()), current);
    // The preceding comparisons are exact47; the current SDK explicitly prepares48.
    assert_eq!(
        prepare_database(restored47.path()).unwrap().schema_version,
        48
    );
    let latest = snapshot(restored47.path());
    assert_eq!(latest.rows, current.rows);
    assert_eq!(latest.policy_rowids, current.policy_rowids);
    let owner = StoreOwner::open(restored47.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let cycle = DiscoveryCycleId::from_u64(1).unwrap();
        let old = c
            .inspect_recurring_cycle_policy(PrincipalId(2), LibraryId(2), true, cycle)
            .await
            .unwrap()
            .unwrap();
        let observed = c
            .inspect_recurring_cycle_preferences(PrincipalId(2), LibraryId(2), true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.schema_version, 1);
        assert_eq!(observed.cycle, old.cycle);
        assert_eq!(observed.interest.schema_version, 1);
        assert_eq!(observed.interest.revision, old.interest.revision);
        assert_eq!(observed.recorded_at, old.recorded_at);
        assert_eq!(observed.binding, old.binding);
        assert!(!observed.context.discovery_bounds.calendar_allowed);
        assert_eq!(
            c.bind_recurring_cycle_preferences(
                PrincipalId(2),
                LibraryId(2),
                true,
                super::acquisitions::RecurringCyclePreferenceInput {
                    cycle,
                    interest: observed.interest.interest.id,
                    revision: observed.interest.revision,
                    purpose: observed.purpose,
                    alias: observed.binding.alias,
                    context: observed.context,
                }
            )
            .await,
            Err(super::store::RequestError::Operation(
                super::acquisitions::AcquisitionError::RecurringPolicyConflict
            ))
        );
    });
    block_on(owner.shutdown()).unwrap();
    assert_eq!(snapshot(restored47.path()), latest);
    assert_eq!(snapshot(backup46.path()), original);
    assert_eq!(snapshot(backup47.path()), current);
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/native-v46-cycle-preference-base.json"
    ))
    .unwrap();
    for name in fixture["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|s| s.as_str() != "state.sqlite3")
    {
        let expected = std::fs::read(root.path().join(name)).unwrap();
        for dir in [&backup46, &backup47, &restored46, &restored47] {
            assert!(std::fs::read(dir.path().join(name)).unwrap() == expected);
        }
    }
}
