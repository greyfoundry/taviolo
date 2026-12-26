use sqlx::migrate::{MigrateError, Migration, MigrationType, Migrator};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{ConnectOptions, Connection, SqlStr, SqliteConnection};
use std::path::Path;
use std::time::Duration;
use taviolo_runtime::persistence::StateAuthority;

const SOURCE_ID: &str =
    "2026-10-16 14:45:20 555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76";

fn options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(Duration::from_millis(1_000))
        .pragma("trusted_schema", "OFF")
        .pragma("wal_autocheckpoint", "1000")
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

async fn scalar(connection: &mut SqliteConnection, sql: &'static str) -> i64 {
    sqlx::query_scalar::<_, i64>(sql)
        .fetch_one(connection)
        .await
        .unwrap()
}

fn migration(version: i64, sql: &'static str) -> Migration {
    Migration::new(
        version,
        format!("fixture {version}").into(),
        MigrationType::Simple,
        SqlStr::from_static(sql),
        false,
    )
}

#[test]
fn native_sqlite_contract() {
    let root = tempfile::tempdir().unwrap();
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    let path = authority.root().join("native-fixture.sqlite3");
    block_on(async {
        for _ in 0..3 {
            let mut connection = options(&path).connect().await.unwrap();
            let version: String = sqlx::query_scalar("SELECT sqlite_version()")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            let source: String = sqlx::query_scalar("SELECT sqlite_source_id()")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            assert_eq!(version, "3.54.1");
            assert_eq!(source, SOURCE_ID);
            let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            assert_eq!(journal.to_ascii_lowercase(), "wal");
            for (pragma, expected) in [
                ("PRAGMA foreign_keys", 1),
                ("PRAGMA synchronous", 2),
                ("PRAGMA busy_timeout", 1_000),
                ("PRAGMA trusted_schema", 0),
                ("PRAGMA wal_autocheckpoint", 1_000),
            ] {
                assert_eq!(scalar(&mut connection, pragma).await, expected, "{pragma}");
            }
            let compile_options: Vec<String> = sqlx::query_scalar("PRAGMA compile_options")
                .fetch_all(&mut connection)
                .await
                .unwrap();
            assert!(compile_options.iter().any(|option| option == "ENABLE_FTS5"));
            assert!(
                compile_options
                    .iter()
                    .any(|option| option == "THREADSAFE=1")
            );
            sqlx::raw_sql(
                "CREATE VIRTUAL TABLE temp.fts_probe USING fts5(body);
                 INSERT INTO temp.fts_probe(body) VALUES ('native provenance');",
            )
            .execute(&mut connection)
            .await
            .unwrap();
            assert_eq!(
                scalar(
                    &mut connection,
                    "SELECT count(*) FROM temp.fts_probe WHERE fts_probe MATCH 'provenance'",
                )
                .await,
                1
            );
            let error = sqlx::query("SELECT load_extension('fixture-must-not-be-loaded')")
                .execute(&mut connection)
                .await
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .to_ascii_lowercase()
                    .contains("not authorized")
            );
            connection.close().await.unwrap();
            assert!(matches!(
                StateAuthority::try_acquire(root.path()),
                Err(taviolo_runtime::persistence::OwnershipError::AlreadyOwned)
            ));
        }
    });
    drop(authority);
    let _next = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn migration_transactions_and_history_are_checked() {
    const FIRST: &str = "CREATE TABLE parent(id INTEGER PRIMARY KEY);
        CREATE TABLE child(id INTEGER PRIMARY KEY, parent_id INTEGER NOT NULL REFERENCES parent(id));
        INSERT INTO parent(id) VALUES (1);";
    const FAILING: &str = "CREATE TABLE partial(id INTEGER PRIMARY KEY);
        INSERT INTO partial VALUES (1);
        INSERT INTO absent_table VALUES (1);";
    let root = tempfile::tempdir().unwrap();
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    let path = authority.root().join("migration-fixture.sqlite3");
    block_on(async {
        let mut connection = options(&path).connect().await.unwrap();
        let first = Migrator::with_migrations(vec![migration(1, FIRST)]);
        first.run(&mut connection).await.unwrap();
        first.run(&mut connection).await.unwrap();
        assert_eq!(
            scalar(&mut connection, "SELECT count(*) FROM _sqlx_migrations").await,
            1
        );
        let foreign_key = sqlx::query("INSERT INTO child(id,parent_id) VALUES (1,999)")
            .execute(&mut connection)
            .await;
        assert!(foreign_key.is_err());
        let failing = Migrator::with_migrations(vec![migration(1, FIRST), migration(2, FAILING)]);
        assert!(failing.run(&mut connection).await.is_err());
        assert_eq!(
            scalar(
                &mut connection,
                "SELECT count(*) FROM sqlite_schema WHERE name='partial'",
            )
            .await,
            0
        );
        assert_eq!(
            scalar(&mut connection, "SELECT count(*) FROM _sqlx_migrations").await,
            1
        );
        let changed = Migrator::with_migrations(vec![migration(1, "SELECT 1;")]);
        assert!(matches!(
            changed.run(&mut connection).await,
            Err(MigrateError::VersionMismatch(1))
        ));
        let older = Migrator::with_migrations(vec![]);
        assert!(matches!(
            older.run(&mut connection).await,
            Err(MigrateError::VersionMissing(1))
        ));
        let check: String = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(check, "ok");
        connection.close().await.unwrap();
        let mut reopened = options(&path).connect().await.unwrap();
        first.run(&mut reopened).await.unwrap();
        assert_eq!(
            scalar(&mut reopened, "SELECT count(*) FROM parent").await,
            1
        );
        reopened.close().await.unwrap();
    });
}
