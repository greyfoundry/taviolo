//! Populated accepted45 history survives the ordinary desired-interest migration.
use super::{StateAuthority, native43_fixture, native45_interest_fixture, prepare_database};
use sqlx::{ConnectOptions, Connection};
use std::path::Path;

type Rows = Vec<(&'static str, Vec<Vec<String>>)>;
type Schema = Vec<(String, String, String, Option<String>)>;
type InterestRows = Vec<(i64, i64, i64, i64, i64)>;
type HeaderRows = Vec<(i64, i64, String, i64, i64)>;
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
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    rows: Rows,
    schema: Schema,
    interests: InterestRows,
    headers: HeaderRows,
    edges: Vec<ForeignKey>,
}
fn snapshot(root: &Path) -> Snapshot {
    let guard = StateAuthority::try_acquire(root).unwrap();
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3"))
            .read_only(true).foreign_keys(true).pragma("trusted_schema", "OFF").pragma("query_only", "ON").connect().await.unwrap();
        assert_eq!(sqlx::query_scalar::<_,i64>("PRAGMA foreign_keys").fetch_one(&mut c).await.unwrap(),1);
        assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut c).await.unwrap().is_empty());
        let rows = native45_interest_fixture::rows(&mut c).await;
        let schema = native43_fixture::schema(&mut c).await;
        let interests = sqlx::query_as("SELECT rowid,interest_id,revision,schema_version,library_id FROM recurring_interest_revisions ORDER BY rowid").fetch_all(&mut c).await.unwrap();
        let headers = sqlx::query_as("SELECT rowid,library_id,profile_key,revision,schema_version FROM profile_revision_headers ORDER BY rowid").fetch_all(&mut c).await.unwrap();
        let tables: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name").fetch_all(&mut c).await.unwrap();
        let mut edges = Vec::new();
        for table in tables {
            let links: Vec<ForeignKeyLink> = sqlx::query_as(r#"SELECT id,seq,"table","from","to",on_update,on_delete,"match" FROM pragma_foreign_key_list(?)"#)
                .bind(&table).fetch_all(&mut c).await.unwrap();
            edges.extend(links.into_iter().map(|(id,seq,parent,from,to,update,delete,matching)|
                (table.clone(),id,seq,parent,from,to,update,delete,matching)));
        }
        edges.sort();c.close().await.unwrap();
        Snapshot { rows, schema, interests, headers, edges }
    })
}
fn verify_retained(original: &Snapshot, current: &Snapshot) {
    assert_eq!(
        original.rows, current.rows,
        "every original127 fixed table projection and ledger prefix remains exact"
    );
    assert_eq!(
        original.interests, current.interests,
        "original interest rowids and payload kinds remain exact"
    );
    assert_eq!(
        original.headers, current.headers,
        "all mixed profile header rowids remain exact"
    );
    let mut expected_edges = original.edges.clone();
    expected_edges.extend(super::native47_calendar_source_fixture::declared48_foreign_keys());
    expected_edges.sort();
    assert_eq!(
        expected_edges, current.edges,
        "every original foreign-key tuple/action and all3 declared48 edges remain exact"
    );
    let mutable = [
        "recurring_cycle_policies",
        "recurring_interest_revisions",
        "recurring_interest_revision_insert",
    ];
    for row in &original.schema {
        if !mutable.contains(&row.1.as_str()) {
            assert!(
                current.schema.contains(row),
                "unrelated schema object {} changed",
                row.1
            );
        }
    }
    let mut expected_objects: Vec<_> = original
        .schema
        .iter()
        .map(|r| (r.0.clone(), r.1.clone(), r.2.clone()))
        .collect();
    expected_objects.extend(
        super::native47_calendar_source_fixture::declared48_objects()
            .into_iter()
            .map(|(kind, name, table)| (kind.to_owned(), name.to_owned(), table.to_owned())),
    );
    expected_objects.sort();
    let mut actual_objects: Vec<_> = current
        .schema
        .iter()
        .map(|r| (r.0.clone(), r.1.clone(), r.2.clone()))
        .collect();
    actual_objects.sort();
    assert_eq!(
        actual_objects, expected_objects,
        "all original objects and only the9 declared48 objects, including the unique index"
    );
}
#[test]
fn populated_native45_interest_histories_survive46_commit_reprepare_and_all_foreign_key_actions() {
    let root = tempfile::tempdir().unwrap();
    native45_interest_fixture::restore(root.path());
    let original = snapshot(root.path());
    assert_eq!(original.rows.len(), 127);
    assert_eq!(original.interests.len(), 2);
    assert_eq!(original.headers.len(), 9);
    assert_eq!(
        original
            .rows
            .iter()
            .find(|r| r.0 == "profile_revisions_v4")
            .unwrap()
            .1
            .len(),
        2
    );
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let current = snapshot(root.path());
    verify_retained(&original, &current);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    assert_eq!(snapshot(root.path()), current);
}
#[test]
fn populated_native45_interest46_ddl_failure_rolls_back_all_rows_rowids_schema_and_history() {
    use sqlx::{
        SqlStr,
        migrate::{Migration, MigrationType},
    };
    let root = tempfile::tempdir().unwrap();
    native45_interest_fixture::restore(root.path());
    let original = snapshot(root.path());
    let mut history = super::migrations::embedded()[..46].to_vec();
    assert_eq!(history.last().unwrap().version, 46);
    history.pop();
    history.push(Migration::new(
        46,
        "owned desired interest46 rollback control".into(),
        MigrationType::Simple,
        SqlStr::from_static(concat!(
            include_str!("../../migrations/0046_calendar_recurring_interests.sql"),
            "\nCREATE TABLE recurring_interest_revisions(id INTEGER);\n"
        )),
        false,
    ));
    assert!(super::sqlite::prepare_with(root.path(), history).is_err());
    assert_eq!(snapshot(root.path()), original);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    verify_retained(&original, &snapshot(root.path()));
}

#[test]
fn incomplete_interest_parent_restoration_cannot_commit_or_record46_history() {
    use sqlx::{
        AssertSqlSafe, SqlSafeStr,
        migrate::{Migration, MigrationType},
    };
    let root = tempfile::tempdir().unwrap();
    native45_interest_fixture::restore(root.path());
    let original = snapshot(root.path());
    assert!(
        !original
            .rows
            .iter()
            .find(|r| r.0 == "recurring_cycle_policies")
            .unwrap()
            .1
            .is_empty()
    );
    let sql = include_str!("../../migrations/0046_calendar_recurring_interests.sql");
    let marker = "FROM interest_revisions_v45_copy ORDER BY retained_rowid;";
    assert_eq!(sql.matches(marker).count(), 1);
    let incomplete = sql.replace(
        marker,
        "FROM interest_revisions_v45_copy WHERE 0 ORDER BY retained_rowid;",
    );
    let mut history = super::migrations::embedded()[..46].to_vec();
    assert_eq!(history.last().unwrap().version, 46);
    history.pop();
    history.push(Migration::new(
        46,
        "owned incomplete interest restoration control".into(),
        MigrationType::Simple,
        AssertSqlSafe(incomplete).into_sql_str(),
        false,
    ));
    assert!(super::sqlite::prepare_with(root.path(), history).is_err());
    assert_eq!(snapshot(root.path()), original);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    verify_retained(&original, &snapshot(root.path()));
}

#[test]
fn old45_manifest_refuses46_without_rewriting_the_prepared_history() {
    use super::{DatabaseError, migrations, sqlite::prepare_with};
    use sqlx::migrate::MigrateError;
    let root = tempfile::tempdir().unwrap();
    native45_interest_fixture::restore(root.path());
    let mut old = migrations::embedded()[..46].to_vec();
    assert_eq!(old.pop().unwrap().version, 46);
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let original = snapshot(root.path());
    assert!(matches!(
        prepare_with(root.path(), old),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(46)))
    ));
    assert_eq!(snapshot(root.path()), original);
}

fn copy_cold(from: &Path, to: &Path) {
    let wal = from.join("state.sqlite3-wal");
    assert!(!wal.exists() || wal.metadata().unwrap().len() == 0);
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/native-v45-calendar-interest-base.json"
    ))
    .unwrap();
    for name in fixture["directories"].as_array().unwrap() {
        let name = name.as_str().unwrap();
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let mut builder = builder;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(to.join(name)).unwrap();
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
fn distinct_cold45_and46_copies_restore_their_own_history_native_files_and_calendar_interest_body()
{
    use super::{
        local_profiles::{ProfileKey, ProfileParent},
        recurring_interests::{RecurringInterestKey, RecurringInterestPreferenceInput},
        store::StoreOwner,
    };
    use std::num::NonZeroU16;
    use taviolo_core::{
        policy::discovery::{DiscoveryCadencePreference, DiscoveryPreferencePatch},
        security::{LibraryId, PrincipalId},
        subscriptions::calendars::{
            CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
            CalendarGap, CalendarTime, CalendarZoneRef,
        },
    };
    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }
    let root = tempfile::tempdir().unwrap();
    native45_interest_fixture::restore(root.path());
    let original = snapshot(root.path());
    let backup45 = tempfile::tempdir().unwrap();
    copy_cold(root.path(), backup45.path());
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let stored = block_on(async {
        let c = owner.client();
        let principal = PrincipalId(2);
        let library = LibraryId(2);
        let key = RecurringInterestKey::parse("fixture-interest").unwrap();
        let old = c
            .find_recurring_interest(principal, library, true, &key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old.revision, 2);
        let input = RecurringInterestPreferenceInput {
            source: old.interest.source,
            profile: ProfileParent {
                key: ProfileKey::parse("fixture-child").unwrap(),
                revision: 2,
            },
            enabled: true,
            discovery: DiscoveryPreferencePatch {
                cadence: Some(DiscoveryCadencePreference::Calendar(CalendarDefinition {
                    anchor: CalendarDate::new(2027, 2, 28).unwrap(),
                    time: CalendarTime::new(1, 30, 0).unwrap(),
                    cadence: CalendarCadence::Daily {
                        every: NonZeroU16::new(2).unwrap(),
                    },
                    zone: CalendarZoneRef::new("Owned/ColdCopy", [17; 32]).unwrap(),
                    catch_up: CalendarCatchUp::All,
                    gap: CalendarGap::Reject,
                    fold: CalendarFold::Both,
                })),
                ..Default::default()
            },
        };
        let stored = c
            .revise_recurring_interest_preferences(principal, library, true, &key, 2, &input)
            .await
            .unwrap();
        assert_eq!(
            (stored.snapshot.schema_version, stored.snapshot.revision),
            (2, 3)
        );
        stored.snapshot
    });
    block_on(owner.shutdown()).unwrap();
    let current = snapshot(root.path());
    let backup46 = tempfile::tempdir().unwrap();
    copy_cold(root.path(), backup46.path());
    let restored45 = tempfile::tempdir().unwrap();
    copy_cold(backup45.path(), restored45.path());
    let restored46 = tempfile::tempdir().unwrap();
    copy_cold(backup46.path(), restored46.path());
    assert_ne!(backup45.path(), backup46.path());
    assert_ne!(restored45.path(), restored46.path());
    let history45 = super::migrations::embedded()[..45].to_vec();
    assert_eq!(
        super::sqlite::prepare_with(restored45.path(), history45)
            .unwrap()
            .schema_version,
        45
    );
    assert_eq!(snapshot(restored45.path()), original);
    assert_eq!(
        prepare_database(restored46.path()).unwrap().schema_version,
        48
    );
    assert_eq!(snapshot(restored46.path()), current);
    let owner = StoreOwner::open(restored46.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .inspect_recurring_interest_preferences(
                    PrincipalId(2),
                    LibraryId(2),
                    true,
                    stored.interest.id,
                    3
                )
                .await
                .unwrap(),
            Some(stored)
        );
    });
    block_on(owner.shutdown()).unwrap();
    assert_eq!(snapshot(backup45.path()), original);
    assert_eq!(snapshot(backup46.path()), current);
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/native-v45-calendar-interest-base.json"
    ))
    .unwrap();
    for name in fixture["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|name| name.as_str() != "state.sqlite3")
    {
        let expected = std::fs::read(root.path().join(name)).unwrap();
        for dir in [&backup45, &backup46, &restored45, &restored46] {
            assert!(std::fs::read(dir.path().join(name)).unwrap() == expected);
        }
    }
}
