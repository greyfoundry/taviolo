//! Actual accepted47 bytes retain complete history through additive source ownership48.
use super::{
    StateAuthority, migrations, native43_fixture, native47_calendar_source_fixture as fixture,
    prepare_database, sqlite::prepare_with,
};
use sqlx::{ConnectOptions, Connection, Row};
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
    ledger: Vec<Vec<String>>,
    policies: Vec<(i64, i64, i64)>,
    interests: Vec<(i64, i64, i64)>,
    headers: Vec<(i64, i64, String, i64)>,
}
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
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
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_all(&mut c)
                .await
                .unwrap()
                .is_empty()
        );
        let rows = fixture::rows(&mut c).await;
        let schema = native43_fixture::schema(&mut c).await;
        let policies = sqlx::query_as(
            "SELECT rowid,cycle_id,schema_version FROM recurring_cycle_policies ORDER BY rowid",
        )
        .fetch_all(&mut c)
        .await
        .unwrap();
        let interests = sqlx::query_as(
            "SELECT rowid,interest_id,revision FROM recurring_interest_revisions ORDER BY rowid",
        )
        .fetch_all(&mut c)
        .await
        .unwrap();
        let headers=sqlx::query_as("SELECT rowid,library_id,profile_key,revision FROM profile_revision_headers ORDER BY rowid").fetch_all(&mut c).await.unwrap();
        let ledger=sqlx::query("SELECT quote(version),quote(description),quote(installed_on),quote(success),quote(checksum),quote(execution_time) FROM _sqlx_migrations ORDER BY version").fetch_all(&mut c).await.unwrap().into_iter().map(|r|(0..r.columns().len()).map(|i|r.try_get::<String,_>(i).unwrap()).collect()).collect();
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        let mut edges = Vec::new();
        for table in tables {
            let links:Vec<Link>=sqlx::query_as(r#"SELECT id,seq,"table","from","to",on_update,on_delete,"match" FROM pragma_foreign_key_list(?)"#).bind(&table).fetch_all(&mut c).await.unwrap();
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
            ledger,
            policies,
            interests,
            headers,
        }
    })
}
fn retained(old: &Snapshot, new: &Snapshot) {
    assert_eq!(old.rows.len(), 127);
    assert_eq!(old.ledger.len(), 47);
    assert_eq!(new.ledger.len(), 48);
    assert_eq!(new.ledger[..47], old.ledger);
    assert_eq!(new.ledger[47][0], "48");
    assert_eq!(new.ledger[47][3], "1");
    assert_eq!(
        new.rows, old.rows,
        "every original47 table/column/row and complete47 ledger prefix"
    );
    assert_eq!(new.policies, old.policies);
    assert_eq!(new.interests, old.interests);
    assert_eq!(new.headers, old.headers);
    for row in &old.schema {
        assert!(
            new.schema.contains(row),
            "old native SQL changed: {}",
            row.1
        );
    }
    let added: Vec<_> = new
        .schema
        .iter()
        .filter(|x| !old.schema.contains(x))
        .map(|x| (x.0.as_str(), x.1.as_str(), x.2.as_str()))
        .collect();
    assert_eq!(added, fixture::declared48_objects());
    let mut expected = old.edges.clone();
    expected.extend(fixture::declared48_foreign_keys());
    expected.sort();
    assert_eq!(new.edges, expected);
}
fn fixed_files(root: &Path) -> Vec<(String, Vec<u8>)> {
    let d: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/native-v47-calendar-source-base.json"
    ))
    .unwrap();
    d["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|x| x.as_str() != "state.sqlite3")
        .map(|x| (x.clone(), std::fs::read(root.join(x)).unwrap()))
        .collect()
}
#[test]
fn genuine47_all127_tables_mixed_policy_kinds_rowids_schemas_and_full_ledger_survive48_reprepare() {
    let root = tempfile::tempdir().unwrap();
    fixture::restore(root.path());
    let old = snapshot(root.path());
    let files = fixed_files(root.path());
    assert_eq!(old.policies, [(1, 1, 1), (4, 4, 2)]);
    assert_eq!(old.interests.len(), 6);
    assert_eq!(old.headers.len(), 9);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let new = snapshot(root.path());
    retained(&old, &new);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    assert_eq!(snapshot(root.path()), new);
    assert_eq!(fixed_files(root.path()), files);
}
#[test]
fn source_ownership48_ddl_failure_rolls_back_all47_rows_rowids_schema_and_history_before_exact_retry()
 {
    use sqlx::{
        SqlStr,
        migrate::{Migration, MigrationType},
    };
    let root = tempfile::tempdir().unwrap();
    fixture::restore(root.path());
    let old = snapshot(root.path());
    let files = fixed_files(root.path());
    let mut history = migrations::embedded()[..48].to_vec();
    assert_eq!(history.pop().unwrap().version, 48);
    history.push(Migration::new(
        48,
        "owned source48 rollback control".into(),
        MigrationType::Simple,
        SqlStr::from_static(concat!(
            include_str!("../../migrations/0048_calendar_source_ownership.sql"),
            "\nCREATE TABLE recurring_calendar_source_bindings(id INTEGER);\n"
        )),
        false,
    ));
    assert!(prepare_with(root.path(), history).is_err());
    assert_eq!(snapshot(root.path()), old);
    assert_eq!(fixed_files(root.path()), files);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    retained(&old, &snapshot(root.path()));
}
fn copy_closed(from: &Path, to: &Path) {
    assert!(
        !from.join("state.sqlite3-wal").exists()
            || from.join("state.sqlite3-wal").metadata().unwrap().len() == 0
    );
    let d: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/native-v47-calendar-source-base.json"
    ))
    .unwrap();
    for dir in d["directories"].as_array().unwrap() {
        let b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let mut b = b;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            b.mode(0o700);
        }
        b.create(to.join(dir.as_str().unwrap())).unwrap();
    }
    for key in d["files"].as_object().unwrap().keys() {
        assert!(from.join(key).is_file() && !from.join(key).is_symlink());
        std::fs::copy(from.join(key), to.join(key)).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(to.join(key))
            .unwrap()
            .sync_all()
            .unwrap();
        assert!(std::fs::read(from.join(key)).unwrap() == std::fs::read(to.join(key)).unwrap());
    }
}
#[test]
fn separate_cold47_and48_backups_keep_exact_history_and_old47_manifest_refuses48_without_writing() {
    use super::DatabaseError;
    use sqlx::migrate::MigrateError;
    let root = tempfile::tempdir().unwrap();
    fixture::restore(root.path());
    let old = snapshot(root.path());
    let backup47 = tempfile::tempdir().unwrap();
    copy_closed(root.path(), backup47.path());
    let restored47 = tempfile::tempdir().unwrap();
    copy_closed(backup47.path(), restored47.path());
    let manifest47 = migrations::embedded()[..47].to_vec();
    assert_eq!(
        prepare_with(restored47.path(), manifest47.clone())
            .unwrap()
            .schema_version,
        47
    );
    assert_eq!(snapshot(restored47.path()), old);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let current = snapshot(root.path());
    retained(&old, &current);
    let backup48 = tempfile::tempdir().unwrap();
    copy_closed(root.path(), backup48.path());
    let restored48 = tempfile::tempdir().unwrap();
    copy_closed(backup48.path(), restored48.path());
    let bytes = std::fs::read(restored48.path().join("state.sqlite3")).unwrap();
    assert!(matches!(
        prepare_with(restored48.path(), manifest47),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(48)))
    ));
    assert!(std::fs::read(restored48.path().join("state.sqlite3")).unwrap() == bytes);
    assert_eq!(snapshot(restored48.path()), current);
    assert_eq!(snapshot(backup47.path()), old);
    assert_eq!(snapshot(backup48.path()), current);
    let expected = fixed_files(root.path());
    for dir in [&backup47, &restored47, &backup48, &restored48] {
        assert_eq!(fixed_files(dir.path()), expected);
    }
}
#[test]
fn upgraded48_sdk_observes_original_kind1_and_kind2_policies_without_initializing_or_rewriting_material()
 {
    use super::{acquisitions::DiscoveryCycleId, store::StoreOwner};
    use std::num::NonZeroU16;
    use taviolo_core::security::{LibraryId, PrincipalId};
    let root = tempfile::tempdir().unwrap();
    fixture::restore(root.path());
    prepare_database(root.path()).unwrap();
    let before = snapshot(root.path());
    let files = fixed_files(root.path());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        for (cycle, kind) in [(1, 1), (4, 2)] {
            let record = c
                .inspect_recurring_cycle_preferences(
                    PrincipalId(2),
                    LibraryId(2),
                    true,
                    DiscoveryCycleId::from_u64(cycle).unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(record.schema_version, kind);
            assert_eq!(record.cycle.get(), cycle);
        }
        owner.shutdown().await.unwrap();
    });
    assert_eq!(snapshot(root.path()), before);
    assert_eq!(fixed_files(root.path()), files);
}
