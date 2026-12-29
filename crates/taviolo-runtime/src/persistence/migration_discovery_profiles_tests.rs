//! Native upgrade evidence for the composite desired-profile format.
use super::tests::{block_on, fixture_bytes, migration, native_v10_fixture};
use super::*;
use crate::persistence::sqlite::prepare_with;
use crate::persistence::{StateAuthority, prepare_database};
use sqlx::{ConnectOptions, Connection};

type PriorRows = Vec<(String, Vec<String>)>;
type V18Fixture = (tempfile::TempDir, serde_json::Value, Vec<String>, PriorRows);
type StoredDiscoveryFields = (
    i64,
    i64,
    i64,
    i64,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    i64,
    String,
    i64,
);

fn family_history() -> Vec<Migration> {
    let mut history = embedded()[..18].to_vec();
    history.push(Migration::new(
        19,
        "discovery profile family".into(),
        MigrationType::Simple,
        SqlStr::from_static(include_str!("../../migrations/0019_discovery_profiles.sql")),
        false,
    ));
    history
}

async fn all_prior_rows(c: &mut SqliteConnection, tables: &[String]) -> Vec<(String, Vec<String>)> {
    let mut result = Vec::new();
    for table in tables {
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                .bind(table)
                .fetch_all(&mut *c)
                .await
                .unwrap();
        let values = columns
            .iter()
            .map(|n| format!("quote(\"{}\")", n.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join("||'|'||");
        let filter = if table == "_sqlx_migrations" {
            "WHERE version<=18"
        } else {
            ""
        };
        let query = format!(
            "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
            table.replace('"', "\"\"")
        );
        let rows = sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
            .build_query_scalar()
            .fetch_all(&mut *c)
            .await
            .unwrap();
        result.push((table.clone(), rows));
    }
    result
}

pub(super) fn v18_fixture() -> V18Fixture {
    let root = tempfile::tempdir().unwrap();
    let fixture = native_v10_fixture(root.path());
    let prior = embedded()[..18].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        18
    );
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let (tables, before) = block_on(async {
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
        let mut tx = c.begin().await.unwrap();
        sqlx::raw_sql("INSERT INTO local_profile_revisions SELECT library_id,'family-root',1,1,5 FROM acquisition_jobs WHERE id=1;
          INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parallelism,parent_key,parent_revision) SELECT library_id,'family-root',2,NULL,NULL,NULL FROM acquisition_jobs WHERE id=1;
          INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parallelism,parent_key,parent_revision) SELECT library_id,'family-child',1,3,'family-root',2 FROM acquisition_jobs WHERE id=1;
          INSERT INTO interval_schedules(principal_id,library_id,schedule_key) SELECT principal_id,library_id,'family-interval' FROM acquisition_jobs WHERE id=1;
          INSERT INTO interval_schedule_revisions(schedule_id,revision,anchor,seconds,catch_up,item_limit) SELECT id,1,100,10,0,4 FROM interval_schedules WHERE schedule_key='family-interval';
          INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) SELECT principal_id,library_id,'sc.'||id||'.1.0',4,100 FROM interval_schedules WHERE schedule_key='family-interval';
          INSERT INTO interval_occurrences(schedule_id,revision,tick,previous_tick,observed_at,scheduled_for,skipped_due,cycle_id) SELECT h.id,1,0,-1,135,100,0,c.id FROM interval_schedules h JOIN discovery_cycles c ON c.cycle_key='sc.'||h.id||'.1.0' AND c.principal_id=h.principal_id AND c.library_id=h.library_id WHERE h.schedule_key='family-interval';
          INSERT INTO discovery_sources(principal_id,library_id,namespace_key,identifier,created_at) SELECT principal_id,library_id,'family-provider','item-A',100 FROM acquisition_jobs WHERE id=1;
          INSERT INTO discovery_sources(principal_id,library_id,namespace_key,identifier,created_at) SELECT principal_id,library_id,'family-provider','item-B',100 FROM acquisition_jobs WHERE id=1;
          INSERT INTO discovery_source_aliases(principal_id,library_id,namespace_key,alias_key) SELECT principal_id,library_id,'family-provider','@creator' FROM acquisition_jobs WHERE id=1;
          INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,1,1,100),(1,2,2,200),(1,3,NULL,300);
          INSERT INTO discovery_cycle_sources(cycle_id,source_id,alias_id,alias_revision,bound_at) SELECT c.id,1,1,1,160 FROM discovery_cycles c WHERE c.cycle_key GLOB 'sc.*';
          INSERT INTO discovery_page_heads(cycle_id) SELECT cycle_id FROM discovery_cycle_sources;
          WITH items(ordinal,item,eligibility) AS (VALUES(1,'observed-one',1),(2,'observed-two',2),(3,'observed-three',0),(4,'observed-four',1),(5,'observed-five',1),(6,'observed-six',1))
          INSERT INTO discovery_page_entries(cycle_id,sequence,ordinal,item_key,eligibility) SELECT s.cycle_id,1,i.ordinal,i.item,i.eligibility FROM discovery_cycle_sources s CROSS JOIN items i;
          INSERT INTO discovery_pages(cycle_id,sequence,page_key,observed_at,page_end,item_count) SELECT cycle_id,1,'prior-page',170,1,6 FROM discovery_cycle_sources;
          INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) SELECT cycle_id,'observed-one',1,1 FROM discovery_cycle_sources;
          UPDATE discovery_cycles SET closed=1;
")
            .execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
                .fetch_all(&mut c)
                .await
                .unwrap();
        let before = all_prior_rows(&mut c, &tables).await;
        c.close().await.unwrap();
        (tables, before)
    });
    drop(guard);
    (root, fixture, tables, before)
}

#[test]
fn v18_discovery_profile_upgrade_preserves_old_native_rows_and_keeps_foreign_keys_enabled() {
    let (root, fixture, tables, before) = v18_fixture();
    assert_eq!(
        prepare_with(root.path(), family_history())
            .unwrap()
            .schema_version,
        19
    );
    assert_eq!(
        prepare_with(root.path(), family_history())
            .unwrap()
            .schema_version,
        19
    );
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        assert_eq!(all_prior_rows(&mut c, &tables).await, before);
        let fk: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert_eq!(fk, 1);
        let kinds: i64 = sqlx::query_scalar("SELECT count(*) FROM profile_revisions_v3")
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert_eq!(kinds, 0);
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_optional(&mut c)
                .await
                .unwrap()
                .is_none()
        );
        c.close().await.unwrap();
    });
    drop(guard);
    for (name, value) in fixture["files"].as_object().unwrap() {
        if name != "state.sqlite3" {
            assert!(
                std::fs::read(root.path().join(name)).unwrap()
                    == fixture_bytes(value.as_str().unwrap())
            );
        }
    }
}

#[test]
fn failed_v19_upgrade_rolls_back_rebuilt_tables_triggers_rows_and_ledger_before_retry() {
    let (root, _, tables, before) = v18_fixture();
    let mut failing = embedded()[..18].to_vec();
    failing.push(migration(
        19,
        concat!(
            include_str!("../../migrations/0019_discovery_profiles.sql"),
            "\nINSERT INTO absent_family_upgrade_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            19
        )))
    ));
    assert_eq!(
        prepare_with(root.path(), embedded()[..18].to_vec())
            .unwrap()
            .schema_version,
        18
    );
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        assert_eq!(all_prior_rows(&mut c, &tables).await, before);
        let new_objects: i64 = sqlx::query_scalar("SELECT count(*) FROM sqlite_schema WHERE name IN ('profile_revisions_v3','profile_headers_next','profile_v2_next') OR name GLOB 'profile_v3_*'").fetch_one(&mut c).await.unwrap();
        assert_eq!(new_objects, 0);
        // Both original body/header triggers and exact parent FK remain usable.
        sqlx::query("INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parent_key,parent_revision) SELECT library_id,'post-rollback',1,'family-child',1 FROM acquisition_jobs WHERE id=1")
            .execute(&mut c).await.unwrap();
        let kind: i64 = sqlx::query_scalar(
            "SELECT schema_version FROM profile_revision_headers WHERE profile_key='post-rollback'",
        )
        .fetch_one(&mut c)
        .await
        .unwrap();
        assert_eq!(kind, 2);
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(
        prepare_with(root.path(), family_history())
            .unwrap()
            .schema_version,
        19
    );
    assert!(matches!(
        prepare_with(root.path(), embedded()[..18].to_vec()),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(19)))
    ));
}

#[test]
fn older_profile_apis_refuse_composite_edits_and_reads_but_keep_exact_old_receipts() {
    use crate::persistence::local_profiles as p;
    use crate::persistence::store::{RequestError, StoreOwner};
    use std::num::NonZeroU16;
    let (root, _, _, _) = v18_fixture();
    prepare_with(root.path(), family_history()).unwrap();
    prepare_database(root.path()).unwrap(); // Public consumers require the current manifest.
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    let lib = block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        let lib: i64 = sqlx::query_scalar("SELECT library_id FROM acquisition_jobs WHERE id=1")
            .fetch_one(&mut c)
            .await
            .unwrap();
        sqlx::query("INSERT INTO profile_revisions_v3(library_id,profile_key,revision,recurring_item_limit,backfill_kind) VALUES(?,'family-root',3,4,0)")
            .bind(lib).execute(&mut c).await.unwrap();
        c.close().await.unwrap();
        p::LibraryId(lib as u128)
    });
    drop(guard);
    let key = p::ProfileKey::parse("family-root").unwrap();
    let context = p::ProfileResolutionContext {
        default_parallelism: 2,
        group_parallelism: None,
        operation_parallelism: None,
        operator_ceiling: 8,
    };
    let empty = p::BehaviorProfileInput::default();
    assert_eq!(
        p::explain_behavior_profile(root.path(), lib, &key, 3, context),
        Err(p::ProfileStoreError::UnsupportedSchema)
    );
    assert_eq!(
        p::explain_local_profile(root.path(), lib, &key, 3, None, 8),
        Err(p::ProfileStoreError::UnsupportedSchema)
    );
    assert_eq!(
        p::revise_behavior_profile(root.path(), lib, &key, 3, &empty),
        Err(p::ProfileStoreError::UnsupportedSchema)
    );
    assert_eq!(
        p::revise_local_profile(root.path(), lib, &key, 3, 5),
        Err(p::ProfileStoreError::UnsupportedSchema)
    );
    assert_eq!(
        p::revise_local_profile(root.path(), lib, &key, 0, 5)
            .unwrap()
            .revision,
        1
    );
    assert_eq!(
        p::explain_local_profile(root.path(), lib, &key, 1, None, 8)
            .unwrap()
            .effective_parallelism
            .get(),
        5
    );
    let replay = p::revise_behavior_profile(root.path(), lib, &key, 1, &empty).unwrap();
    assert_eq!(
        (replay.revision, replay.schema_version, replay.parallelism),
        (2, 2, None)
    );
    assert_eq!(
        p::explain_behavior_profile(root.path(), lib, &key, 2, context)
            .unwrap()
            .effective_parallelism
            .get(),
        2
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        assert_eq!(
            client.explain_behavior_profile(lib, &key, 3, context).await,
            Err(RequestError::Operation(
                p::ProfileStoreError::UnsupportedSchema
            ))
        );
        assert_eq!(
            client.revise_behavior_profile(lib, &key, 3, &empty).await,
            Err(RequestError::Operation(
                p::ProfileStoreError::UnsupportedSchema
            ))
        );
        assert_eq!(
            client
                .revise_behavior_profile(lib, &key, 1, &empty)
                .await
                .unwrap(),
            replay
        );
        owner.shutdown().await.unwrap();
    });
    // Refusals and lower-kind retries did not replace or append any composite row.
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let state: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT max(revision) FROM profile_revision_headers WHERE profile_key='family-root'),recurring_item_limit,backfill_kind FROM profile_revisions_v3 WHERE profile_key='family-root'")
            .fetch_one(&mut c).await.unwrap();
        assert_eq!(state, (3, 4, 0));
        c.close().await.unwrap();
    });
}

#[test]
fn composite_profile_format_keeps_atomic_choices_exact_u32_values_and_sparse_omission() {
    let (root, _, _, _) = v18_fixture();
    prepare_with(root.path(), family_history()).unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let lib: i64 = sqlx::query_scalar("SELECT library_id FROM acquisition_jobs WHERE id=1")
            .fetch_one(&mut c)
            .await
            .unwrap();
        for (key, kind, admission, selection) in [
            ("omit", None, None, None),
            ("disabled", Some(0), None, None),
            ("all", Some(1), Some(4294967295_i64), None),
            ("recent", Some(2), Some(2), Some(32)),
            ("independent", Some(2), Some(32), Some(2)),
        ] {
            sqlx::query("INSERT INTO profile_revisions_v3(library_id,profile_key,revision,parallelism,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,parent_key,parent_revision) VALUES(?,?,1,65535,4294967295,1,4294967295,?,?,?,1,'family-child',1)")
                .bind(lib).bind(key).bind(kind).bind(admission).bind(selection).execute(&mut c).await.unwrap();
            let row: StoredDiscoveryFields = sqlx::query_as("SELECT parallelism,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,parent_key,parent_revision FROM profile_revisions_v3 WHERE library_id=? AND profile_key=?")
                .bind(lib).bind(key).fetch_one(&mut c).await.unwrap();
            assert_eq!(
                row,
                (
                    65535,
                    4294967295,
                    1,
                    4294967295,
                    kind,
                    admission,
                    selection,
                    1,
                    "family-child".to_owned(),
                    1
                )
            );
        }
        sqlx::query("INSERT INTO profile_revisions_v3(library_id,profile_key,revision) VALUES(?,'empty-composite',1)").bind(lib).execute(&mut c).await.unwrap();
        let omitted: i64 = sqlx::query_scalar("SELECT count(*) FROM profile_revisions_v3 WHERE profile_key='empty-composite' AND parallelism IS NULL AND poll_seconds IS NULL AND poll_catch_up IS NULL AND recurring_item_limit IS NULL AND backfill_kind IS NULL AND backfill_admission_limit IS NULL AND backfill_selection_limit IS NULL AND candidate_order IS NULL AND parent_key IS NULL AND parent_revision IS NULL").fetch_one(&mut c).await.unwrap();
        assert_eq!(omitted, 1);
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_optional(&mut c)
                .await
                .unwrap()
                .is_none()
        );
        c.close().await.unwrap();
    });
}

#[test]
fn composite_constraints_refuse_partial_variants_invalid_scalars_or_parent_and_immutable_edits() {
    let (root, _, _, _) = v18_fixture();
    prepare_with(root.path(), family_history()).unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let lib: i64 = sqlx::query_scalar("SELECT library_id FROM acquisition_jobs WHERE id=1")
            .fetch_one(&mut c)
            .await
            .unwrap();
        for (columns, values) in [
            ("poll_seconds", "1"),
            ("poll_catch_up", "0"),
            ("poll_seconds,poll_catch_up", "0,0"),
            ("poll_seconds,poll_catch_up", "4294967296,0"),
            ("poll_seconds,poll_catch_up", "1,2"),
            ("poll_seconds,poll_catch_up", "1,-1"),
            ("recurring_item_limit", "0"),
            ("recurring_item_limit", "4294967296"),
            ("backfill_admission_limit", "1"),
            ("backfill_selection_limit", "1"),
            ("backfill_kind,backfill_admission_limit", "0,1"),
            ("backfill_kind,backfill_selection_limit", "0,1"),
            ("backfill_kind", "1"),
            (
                "backfill_kind,backfill_admission_limit,backfill_selection_limit",
                "1,1,1",
            ),
            ("backfill_kind,backfill_admission_limit", "2,1"),
            ("backfill_kind,backfill_selection_limit", "2,1"),
            (
                "backfill_kind,backfill_admission_limit,backfill_selection_limit",
                "2,0,1",
            ),
            (
                "backfill_kind,backfill_admission_limit,backfill_selection_limit",
                "2,1,0",
            ),
            ("backfill_kind,backfill_admission_limit", "1,4294967296"),
            (
                "backfill_kind,backfill_admission_limit,backfill_selection_limit",
                "2,1,4294967296",
            ),
            ("backfill_kind", "-1"),
            ("backfill_kind", "3"),
            ("candidate_order", "-1"),
            ("candidate_order", "2"),
            ("parallelism", "0"),
            ("parallelism", "65536"),
            ("parent_key", "'family-child'"),
            ("parent_revision", "1"),
            ("parent_key,parent_revision", "'missing',1"),
            ("parent_key,parent_revision", "'family-root',99"),
            ("parent_key,parent_revision", "'invalid-row',1"),
            ("parent_key,parent_revision", "'family-root',0"),
            ("schema_version", "2"),
        ] {
            let query = format!(
                "INSERT INTO profile_revisions_v3(library_id,profile_key,revision,{columns}) VALUES({lib},'invalid-row',1,{values})"
            );
            assert!(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                    .build()
                    .execute(&mut c)
                    .await
                    .is_err(),
                "invalid format accepted: {columns}, {values}"
            );
            let counts: (i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM profile_revisions_v3),(SELECT count(*) FROM profile_revision_headers WHERE profile_key='invalid-row')").fetch_one(&mut c).await.unwrap();
            assert_eq!(counts, (0, 0));
        }
        // A parent identity in another library cannot satisfy the composite FK.
        let other: i64 =
            sqlx::query_scalar("INSERT INTO authority_libraries DEFAULT VALUES RETURNING id")
                .fetch_one(&mut c)
                .await
                .unwrap();
        sqlx::query("INSERT INTO profile_revisions_v2(library_id,profile_key,revision) VALUES(?,'other-only',1)").bind(other).execute(&mut c).await.unwrap();
        assert!(sqlx::query("INSERT INTO profile_revisions_v3(library_id,profile_key,revision,parent_key,parent_revision) VALUES(?,'cross-library',1,'other-only',1)").bind(lib).execute(&mut c).await.is_err());
        sqlx::query("INSERT INTO profile_revisions_v3(library_id,profile_key,revision,backfill_kind) VALUES(?,'family-root',3,0)").bind(lib).execute(&mut c).await.unwrap();
        for query in [
            "UPDATE profile_revisions_v3 SET backfill_kind=NULL",
            "DELETE FROM profile_revisions_v3",
            "INSERT OR REPLACE INTO profile_revisions_v3(library_id,profile_key,revision) SELECT library_id,profile_key,revision FROM profile_revisions_v3",
            "INSERT INTO profile_revisions_v2(library_id,profile_key,revision) SELECT library_id,'family-root',4 FROM profile_revisions_v3",
            "UPDATE profile_revision_headers SET schema_version=2 WHERE schema_version=3",
            "DELETE FROM profile_revision_headers WHERE schema_version=3",
            "INSERT INTO profile_revision_headers(library_id,profile_key,revision,schema_version) SELECT library_id,'unbound',1,3 FROM profile_revisions_v3",
            "INSERT INTO profile_revisions_v3(library_id,profile_key,revision) SELECT library_id,'family-root',5 FROM profile_revisions_v3",
        ] {
            assert!(sqlx::raw_sql(query).execute(&mut c).await.is_err());
        }
        let unchanged: (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*),max(revision),min(backfill_kind) FROM profile_revisions_v3",
        )
        .fetch_one(&mut c)
        .await
        .unwrap();
        assert_eq!(unchanged, (1, 3, 0));
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_optional(&mut c)
                .await
                .unwrap()
                .is_none()
        );
        c.close().await.unwrap();
    });
}

#[test]
#[ignore = "owned child process for the profile-format crash test"]
fn composite_profile_upgrade_crash_child() {
    use std::io::{Read, Write};
    let root = std::path::PathBuf::from(
        std::env::var_os("TAVIOLO_PROFILE_FORMAT_FIXTURE").expect("owned fixture"),
    );
    assert_eq!(
        std::fs::read(root.join("profile-format-fixture")).unwrap(),
        b"owned synthetic migration boundary"
    );
    let phase = std::env::var("TAVIOLO_PROFILE_FORMAT_PHASE").unwrap();
    assert!(matches!(phase.as_str(), "before-commit" | "after-commit"));
    let guard = StateAuthority::try_acquire(&root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .synchronous(sqlx::sqlite::SqliteSynchronous::Full)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_millis(1_000))
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        sqlx::raw_sql(include_str!("../../migrations/0019_discovery_profiles.sql"))
            .execute(&mut *tx)
            .await
            .unwrap();
        let format = family_history().pop().unwrap();
        sqlx::query("INSERT INTO _sqlx_migrations(version,description,success,checksum,execution_time) VALUES(19,'discovery profile family',1,?,0)")
            .bind(format.checksum.as_ref()).execute(&mut *tx).await.unwrap();
        let fk: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(fk, 1);
        if phase == "after-commit" {
            tx.commit().await.unwrap();
            std::io::stdout()
                .write_all(b"\nPROFILE-FORMAT-AFTER-COMMIT\n")
                .unwrap();
            std::io::stdout().flush().unwrap();
            let _ = std::io::stdin().read(&mut [0]).unwrap();
        } else {
            std::io::stdout()
                .write_all(b"\nPROFILE-FORMAT-BEFORE-COMMIT\n")
                .unwrap();
            std::io::stdout().flush().unwrap();
            let _ = std::io::stdin().read(&mut [0]).unwrap();
            // The parent must kill us with this transaction and owner still live.
            tx.rollback().await.unwrap();
        }
        c.close().await.unwrap();
    });
    panic!("fixture child must be killed at its acknowledged boundary");
}

#[test]
fn actual_process_kill_recovers_profile_format_before_and_after_coupled_schema_ledger_commit() {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;
    for phase in ["before-commit", "after-commit"] {
        let (root, fixture, tables, before) = v18_fixture();
        std::fs::write(
            root.path().join("profile-format-fixture"),
            b"owned synthetic migration boundary",
        )
        .unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "persistence::migrations::discovery_profiles::composite_profile_upgrade_crash_child", "--ignored", "--nocapture", "--test-threads=1"])
            .env("TAVIOLO_PROFILE_FORMAT_FIXTURE", root.path())
            .env("TAVIOLO_PROFILE_FORMAT_PHASE", phase)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (sender, receiver) = mpsc::sync_channel(1);
        let expected = if phase == "before-commit" {
            "PROFILE-FORMAT-BEFORE-COMMIT"
        } else {
            "PROFILE-FORMAT-AFTER-COMMIT"
        };
        let reader = std::thread::spawn(move || {
            let mut input = BufReader::new(stdout.take(16_384));
            let mut line = String::new();
            for _ in 0..64 {
                line.clear();
                if input.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                if line.trim_end() == expected {
                    let _ = sender.send(());
                    return;
                }
            }
        });
        let error_reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stderr.take(16_384).read_to_end(&mut bytes).unwrap();
            bytes
        });
        let reached = receiver.recv_timeout(Duration::from_secs(20));
        // Always kill and reap, including an early failure/deadline, before assertions.
        let killed = child.kill();
        let status = child.wait().unwrap();
        reader.join().unwrap();
        let errors = error_reader.join().unwrap();
        assert!(
            reached.is_ok(),
            "owned child did not acknowledge {phase}: {}",
            String::from_utf8_lossy(&errors)
        );
        assert!(killed.is_ok() && !status.success());
        if phase == "before-commit" {
            assert_eq!(
                prepare_with(root.path(), embedded()[..18].to_vec())
                    .unwrap()
                    .schema_version,
                18
            );
        } else {
            assert_eq!(prepare_database(root.path()).unwrap().schema_version, 29);
            assert!(matches!(
                prepare_with(root.path(), embedded()[..18].to_vec()),
                Err(DatabaseError::Migration(MigrateError::VersionMissing(19)))
            ));
        }
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            assert_eq!(all_prior_rows(&mut c, &tables).await, before);
            assert!(
                sqlx::query("PRAGMA foreign_key_check")
                    .fetch_optional(&mut c)
                    .await
                    .unwrap()
                    .is_none()
            );
            let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
                .fetch_one(&mut c)
                .await
                .unwrap();
            assert_eq!(integrity, "ok");
            c.close().await.unwrap();
        });
        drop(guard);
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 29);
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
    }
}
