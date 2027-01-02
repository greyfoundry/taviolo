//! Populated accepted44 history must survive the forward preference format.
use super::{StateAuthority, native43_fixture, native44_profile_fixture, prepare_database};
use sqlx::{ConnectOptions, Connection};
use std::path::Path;

type Rows = Vec<(&'static str, Vec<Vec<String>>)>;
type Schema = Vec<(String, String, String, Option<String>)>;
type HeaderRows = Vec<(i64, i64, String, i64, i64)>;
fn snapshot(root: &Path) -> (Rows, Schema, HeaderRows) {
    let guard = StateAuthority::try_acquire(root).unwrap();
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3")).read_only(true)
            .foreign_keys(true).pragma("trusted_schema", "OFF").pragma("query_only", "ON")
            .connect().await.unwrap();
        assert_eq!(sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys").fetch_one(&mut c).await.unwrap(), 1);
        let rows = native44_profile_fixture::rows(&mut c).await;
        let schema = native43_fixture::schema(&mut c).await;
        let headers = sqlx::query_as("SELECT rowid,library_id,profile_key,revision,schema_version FROM profile_revision_headers ORDER BY rowid").fetch_all(&mut c).await.unwrap();
        assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut c).await.unwrap().is_empty());
        c.close().await.unwrap();
        (rows, schema, headers)
    })
}
fn counts(rows: &Rows, name: &str) -> usize {
    rows.iter().find(|r| r.0 == name).unwrap().1.len()
}

type ForeignKeyLink = (
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
);

type ForeignKey = (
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

fn foreign_keys(root: &Path) -> Vec<ForeignKey> {
    let guard = StateAuthority::try_acquire(root).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .pragma("query_only", "ON")
                .connect()
                .await
                .unwrap();
            let tables: Vec<String> = sqlx::query_scalar(
                "SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name",
            )
            .fetch_all(&mut c)
            .await
            .unwrap();
            let mut edges = Vec::new();
            for table in tables {
                let links: Vec<ForeignKeyLink> =
                    sqlx::query_as(r#"SELECT id,seq,"table","from","to",on_update,on_delete,"match" FROM pragma_foreign_key_list(?)"#)
                        .bind(&table)
                        .fetch_all(&mut c)
                        .await
                        .unwrap();
                edges.extend(
                    links
                        .into_iter()
                        .map(|(id,seq,parent,from,to,update,delete,matching)| (table.clone(),id,seq,parent,from,to,update,delete,matching)),
                );
            }
            edges.sort();
            c.close().await.unwrap();
            edges
        })
}
fn descendants(edges: &[ForeignKey]) -> std::collections::BTreeSet<String> {
    let mut seen = std::collections::BTreeSet::from(["profile_revision_headers".to_owned()]);
    loop {
        let added: Vec<_> = edges
            .iter()
            .filter(|edge| seen.contains(&edge.3))
            .map(|edge| edge.0.clone())
            .collect();
        let size = seen.len();
        seen.extend(added);
        if seen.len() == size {
            break;
        }
    }
    seen.remove("profile_revision_headers");
    seen
}

#[test]
fn populated_native44_histories_survive_preferences45_commit_and_reprepare() {
    let root = tempfile::tempdir().unwrap();
    native44_profile_fixture::restore(root.path());
    let original = snapshot(root.path());
    assert_eq!(original.0.len(), 126);
    assert_eq!(counts(&original.0, "profile_revision_headers"), 7);
    assert_eq!(counts(&original.0, "profile_revisions_v2"), 1);
    assert_eq!(counts(&original.0, "profile_revisions_v3"), 3);
    assert_eq!(counts(&original.0, "recurring_interest_revisions"), 2);
    assert_eq!(counts(&original.0, "recurring_cycle_policies"), 1);
    assert_eq!(counts(&original.0, "calendar_schedule_revisions"), 2);
    assert_eq!(counts(&original.0, "calendar_decisions"), 3);
    let old_edges = foreign_keys(root.path());
    let direct: std::collections::BTreeSet<_> = old_edges
        .iter()
        .filter(|edge| edge.3 == "profile_revision_headers")
        .map(|edge| edge.0.as_str())
        .collect();
    assert_eq!(
        direct,
        std::collections::BTreeSet::from([
            "profile_revisions_v2",
            "profile_revisions_v3",
            "recurring_interest_revisions"
        ])
    );
    assert_eq!(descendants(&old_edges).len(), 59);
    assert!(
        old_edges
            .iter()
            .filter(|edge| edge.3 == "profile_revision_headers")
            .all(|edge| edge.7 == "RESTRICT")
    );
    println!(
        "Bundled SQLite confirms3 direct RESTRICT links and59 transitive profile-header descendants; every existing FK action remains part of the preservation check."
    );
    let prepared = prepare_database(root.path()).unwrap();
    assert_eq!(prepared.schema_version, 48);
    let current = snapshot(root.path());
    let new_edges = foreign_keys(root.path());
    assert_eq!(descendants(&new_edges).len(), 60);
    let retained_edges: Vec<_> = new_edges
        .into_iter()
        .filter(|edge| edge.0 != "profile_revisions_v4")
        .collect();
    let mut expected_edges = old_edges;
    expected_edges.extend(super::native47_calendar_source_fixture::declared48_foreign_keys());
    expected_edges.sort();
    assert_eq!(
        retained_edges, expected_edges,
        "every original foreign-key binding/action and all3 declared48 edges remain exact"
    );

    for ((name, expected), (actual_name, actual)) in original.0.iter().zip(&current.0) {
        assert_eq!(name, actual_name);
        assert!(expected == actual, "old native44 rows changed in {name}");
    }
    assert_eq!(
        current.2, original.2,
        "exact header identities and row positions must survive"
    );
    for row in &original.1 {
        if ![
            "profile_revision_headers",
            "profile_header_insert",
            "recurring_cycle_policies",
            "recurring_interest_revisions",
            "recurring_interest_revision_insert",
        ]
        .contains(&row.1.as_str())
        {
            assert!(
                current.1.contains(row),
                "an unrelated native44 schema object changed: {}",
                row.1
            );
        }
    }
    let added_tables: Vec<_> = current
        .1
        .iter()
        .filter(|row| {
            row.0 == "table"
                && !original
                    .1
                    .iter()
                    .any(|old| old.0 == "table" && old.1 == row.1)
        })
        .map(|row| row.1.as_str())
        .collect();
    assert_eq!(
        added_tables,
        ["profile_revisions_v4", "recurring_calendar_source_bindings"]
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    assert!(
        snapshot(root.path()) == current,
        "reprepare must preserve all old rows, schema and header identities"
    );
}

fn ledger_version(root: &Path) -> i64 {
    let guard = StateAuthority::try_acquire(root).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .pragma("trusted_schema", "OFF")
                .pragma("query_only", "ON")
                .connect()
                .await
                .unwrap();
            let version = sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
                .fetch_one(&mut c)
                .await
                .unwrap();
            c.close().await.unwrap();
            version
        })
}

#[test]
fn populated_native44_forward45_ddl_failure_restores_every_row_schema_and_header_identity() {
    use super::{migrations, sqlite::prepare_with};
    use sqlx::{
        SqlStr,
        migrate::{Migration, MigrationType},
    };
    let root = tempfile::tempdir().unwrap();
    native44_profile_fixture::restore(root.path());
    let original = snapshot(root.path());
    let old_edges = foreign_keys(root.path());
    let mut history = migrations::embedded()[..45].to_vec();
    assert_eq!(history.last().unwrap().version, 45);
    history.pop();
    history.push(Migration::new(
        45,
        "owned preference45 rollback control".into(),
        MigrationType::Simple,
        SqlStr::from_static(concat!(
            include_str!("../../migrations/0045_calendar_discovery_profiles.sql"),
            "\nCREATE TABLE profile_revision_headers (id INTEGER);\n"
        )),
        false,
    ));
    assert!(prepare_with(root.path(), history).is_err());
    assert_eq!(ledger_version(root.path()), 44);
    assert!(
        snapshot(root.path()) == original,
        "all native44 state must be restored after actual45 DDL failure"
    );
    assert_eq!(foreign_keys(root.path()), old_edges);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    assert!(
        snapshot(root.path()).0 == original.0,
        "correct preparation must still preserve all old rows"
    );
}

#[test]
fn incomplete_parent_restoration_cannot_commit_or_record_forward45_history() {
    use super::{migrations, sqlite::prepare_with};
    use sqlx::migrate::{Migration, MigrationType};
    let root = tempfile::tempdir().unwrap();
    native44_profile_fixture::restore(root.path());
    let original = snapshot(root.path());
    // This owned migration-failure control omits the exact ancestor referenced
    // by both an old schema2 and schema3 body. The commit must enforce those
    // references and roll the entire migration back, including its ledger row.
    let sql = include_str!("../../migrations/0045_calendar_discovery_profiles.sql");
    let copy = " FROM profile_revision_headers;";
    assert_eq!(sql.matches(copy).count(), 1);
    // Both SQL inputs below are fixed owned test literals, without external data.
    use sqlx::{AssertSqlSafe, SqlSafeStr};
    let incomplete = sql.replacen(
        copy,
        " FROM profile_revision_headers WHERE NOT(profile_key='fixture-ancestor' AND revision=1);",
        1,
    );
    let mut history = migrations::embedded()[..45].to_vec();
    history.pop();
    history.push(Migration::new(
        45,
        "owned incomplete ancestor restoration".into(),
        MigrationType::Simple,
        AssertSqlSafe(incomplete).into_sql_str(),
        false,
    ));
    assert!(prepare_with(root.path(), history).is_err());
    assert_eq!(
        ledger_version(root.path()),
        44,
        "the incomplete migration must never commit its history"
    );
    assert!(
        snapshot(root.path()) == original,
        "the failed commit must restore the complete original schema and all rows"
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
}

#[test]
fn old44_manifest_refuses45_without_changing_prepared_history() {
    use super::{DatabaseError, migrations, sqlite::prepare_with};
    use sqlx::migrate::MigrateError;
    let root = tempfile::tempdir().unwrap();
    native44_profile_fixture::restore(root.path());
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let prepared = snapshot(root.path());
    let old = migrations::embedded()[..44].to_vec();
    assert!(matches!(
        prepare_with(root.path(), old),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(45)))
    ));
    assert_eq!(ledger_version(root.path()), 48);
    assert!(
        snapshot(root.path()) == prepared,
        "an old manifest must leave all prepared state exact"
    );
}

// These are cold owned fixture copies after every native operation has closed;
// they do not implement a live backup service or restored-incarnation protocol.
fn copy_closed_fixture(from: &Path, to: &Path) {
    let guard = StateAuthority::try_acquire(from).unwrap();
    assert_eq!(std::fs::read_dir(to).unwrap().count(), 0);
    let wal = from.join("state.sqlite3-wal");
    assert!(
        !wal.exists() || wal.metadata().unwrap().len() == 0,
        "cold copy requires a fully checkpointed closed owner"
    );
    for name in ["content-v1", "content-v1/objects", "content-v1/staging"] {
        let source = from.join(name);
        assert!(!source.is_symlink());
        std::fs::create_dir(to.join(name)).unwrap();
        std::fs::set_permissions(to.join(name), source.metadata().unwrap().permissions()).unwrap();
    }
    for name in [
        "state.sqlite3",
        "acquisition.key",
        "instance.lock",
        "content-v1/identity",
        "content-v1/objects/52471694fa2f0718ba1e400b4b4850683418fcba5317f2793761f29f1e508009",
    ] {
        let source = from.join(name);
        assert!(source.is_file() && !source.is_symlink());
        std::fs::copy(&source, to.join(name)).unwrap();
        if name == "instance.lock" {
            // Windows byte-range locks reject a second read handle while the
            // authority guard is held. Zero lengths prove exact empty-file
            // identity without opening the guarded lock through another handle.
            assert_eq!(source.metadata().unwrap().len(), 0);
            assert_eq!(to.join(name).metadata().unwrap().len(), 0);
        } else {
            assert!(
                std::fs::read(&source).unwrap() == std::fs::read(to.join(name)).unwrap(),
                "cold fixture copy must be byte exact"
            );
        }
    }
    drop(guard);
}
fn preference_bodies(root: &Path) -> Vec<String> {
    let guard = StateAuthority::try_acquire(root).unwrap();
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
        let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).read_only(true).pragma("trusted_schema","OFF").pragma("query_only","ON").connect().await.unwrap();
        let rows=sqlx::query_scalar("SELECT json_array(library_id,profile_key,revision,schema_version,parallelism,cadence_kind,poll_seconds,poll_catch_up,calendar_definition,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,parent_key,parent_revision) FROM profile_revisions_v4 ORDER BY library_id,profile_key,revision").fetch_all(&mut c).await.unwrap();
        c.close().await.unwrap();rows
    })
}
#[test]
fn distinct_cold44_and45_fixture_backups_restore_their_own_complete_history_and_files() {
    use super::{local_profiles::*, migrations, sqlite::prepare_with};
    use std::num::NonZeroU16;
    use taviolo_core::{
        policy::discovery::{DiscoveryCadencePreference, DiscoveryPreferencePatch},
        subscriptions::calendars::*,
    };
    let root = tempfile::tempdir().unwrap();
    native44_profile_fixture::restore(root.path());
    let original = snapshot(root.path());
    let backup44 = tempfile::tempdir().unwrap();
    copy_closed_fixture(root.path(), backup44.path());
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let desired = DiscoveryPreferenceProfileInput {
        parallelism: NonZeroU16::new(3),
        parent: Some(ProfileParent {
            key: ProfileKey::parse("fixture-ancestor").unwrap(),
            revision: 1,
        }),
        discovery: DiscoveryPreferencePatch {
            cadence: Some(DiscoveryCadencePreference::Calendar(CalendarDefinition {
                anchor: CalendarDate::new(2027, 2, 28).unwrap(),
                time: CalendarTime::new(1, 30, 0).unwrap(),
                cadence: CalendarCadence::Daily {
                    every: NonZeroU16::new(2).unwrap(),
                },
                zone: CalendarZoneRef::new("Owned/BackupFixture", [17; 32]).unwrap(),
                catch_up: CalendarCatchUp::All,
                gap: CalendarGap::Reject,
                fold: CalendarFold::Both,
            })),
            ..Default::default()
        },
    };
    let stored = revise_discovery_preference_profile(
        root.path(),
        LibraryId(2),
        &ProfileKey::parse("fixture-cold-preference").unwrap(),
        0,
        &desired,
    )
    .unwrap();
    assert_eq!((stored.schema_version, stored.revision), (4, 1));
    let current = snapshot(root.path());
    let body = preference_bodies(root.path());
    assert_eq!(body.len(), 1);
    let backup45 = tempfile::tempdir().unwrap();
    copy_closed_fixture(root.path(), backup45.path());
    let restored44 = tempfile::tempdir().unwrap();
    copy_closed_fixture(backup44.path(), restored44.path());
    assert_eq!(
        prepare_with(restored44.path(), migrations::embedded()[..44].to_vec())
            .unwrap()
            .schema_version,
        44
    );
    assert!(
        snapshot(restored44.path()) == original,
        "the original44 backup must restore its own original schema, rows and header identities"
    );
    let restored45 = tempfile::tempdir().unwrap();
    copy_closed_fixture(backup45.path(), restored45.path());
    assert_eq!(
        prepare_database(restored45.path()).unwrap().schema_version,
        48
    );
    assert!(
        snapshot(restored45.path()) == current,
        "the separate45 backup must retain every old history row and new header identity"
    );
    assert_eq!(
        preference_bodies(restored45.path()),
        body,
        "the new calendar-capable body must be restored exactly"
    );
    for name in [
        "acquisition.key",
        "instance.lock",
        "content-v1/identity",
        "content-v1/objects/52471694fa2f0718ba1e400b4b4850683418fcba5317f2793761f29f1e508009",
    ] {
        let expected = std::fs::read(root.path().join(name)).unwrap();
        for directory in [&backup44, &backup45, &restored44, &restored45] {
            assert!(
                std::fs::read(directory.path().join(name)).unwrap() == expected,
                "native files must survive both distinct restores exactly"
            );
        }
    }
    assert_eq!(ledger_version(backup44.path()), 44);
    assert_eq!(ledger_version(backup45.path()), 48);
}
