//! Genuine43-to-calendar44 preparation, old-data preservation and offline reads.
use super::{StateAuthority, native43_fixture, prepare_database};
use crate::{
    configuration::BootstrapConfig, content::StoredAssetId, execution::native::read_asset,
    persistence::local_authority::ProvisionedScope,
};
use sha2::{Digest, Sha256};
use sqlx::{ConnectOptions, Connection};
use std::path::Path;
use taviolo_core::security::{LibraryId, PrincipalId};

type LegacyRows = Vec<(&'static str, Vec<Vec<String>>)>;
type Schema = Vec<(String, String, String, Option<String>)>;

fn snapshot(root: &Path) -> (LegacyRows, Schema) {
    let authority = StateAuthority::try_acquire(root).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .read_only(true)
                .pragma("trusted_schema", "OFF")
                .pragma("query_only", "ON")
                .connect()
                .await
                .unwrap();
            let rows = native43_fixture::rows(&mut c).await;
            let schema = native43_fixture::schema(&mut c).await;
            c.close().await.unwrap();
            (rows, schema)
        })
}
fn frozen_files(root: &Path) -> Vec<(&'static str, [u8; 32])> {
    [
        "acquisition.key",
        "instance.lock",
        "content-v1/identity",
        "content-v1/objects/52471694fa2f0718ba1e400b4b4850683418fcba5317f2793761f29f1e508009",
    ]
    .into_iter()
    .map(|name| {
        let bytes = std::fs::read(root.join(name)).unwrap();
        (name, Sha256::digest(bytes).into())
    })
    .collect()
}

#[test]
fn genuine43_owned_rows_schema_files_and_offline_asset_survive_calendar44_and_reprepare() {
    let root = tempfile::tempdir().unwrap();
    native43_fixture::restore(root.path());
    let original = snapshot(root.path());
    let files = frozen_files(root.path());
    assert_eq!(original.0.len(), 122);
    let prepared =
        super::sqlite::prepare_with(root.path(), super::migrations::embedded()[..44].to_vec())
            .unwrap();
    assert_eq!(prepared.schema_version, 44);
    let current = snapshot(root.path());
    assert_eq!(
        current.0, original.0,
        "every old row, ledger prefix and sequence is preserved"
    );
    for row in &original.1 {
        assert!(current.1.contains(row), "an existing schema object changed");
    }
    let additions: Vec<_> = current
        .1
        .iter()
        .filter(|r| !original.1.contains(r))
        .collect();
    assert!(!additions.is_empty());
    assert!(
        additions
            .iter()
            .all(|r| r.1.starts_with("calendar_") || r.1.starts_with("sqlite_autoindex_calendar_"))
    );
    let tables: Vec<_> = additions
        .iter()
        .filter(|r| r.0 == "table")
        .map(|r| r.1.as_str())
        .collect();
    assert_eq!(
        tables,
        [
            "calendar_decisions",
            "calendar_positions",
            "calendar_schedule_revisions",
            "calendar_schedules"
        ]
    );
    assert_eq!(frozen_files(root.path()), files);
    assert_eq!(
        super::sqlite::prepare_with(root.path(), super::migrations::embedded()[..44].to_vec())
            .unwrap()
            .schema_version,
        44
    );
    assert_eq!(snapshot(root.path()), current);
    assert_eq!(frozen_files(root.path()), files);
    // The exact43->44 preservation assertions above remain historical.
    // The ordinary current SDK consumer requires the forward45 preparation.
    assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    let config = BootstrapConfig::from_json(
        &serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "state_root": root.path(), "max_parallelism": 2,
        }))
        .unwrap(),
    )
    .unwrap();
    let scope = ProvisionedScope {
        principal: PrincipalId(1),
        library: LibraryId(1),
    };
    let mut output = Vec::new();
    read_asset(
        &config,
        scope,
        StoredAssetId::from_u64(1).unwrap(),
        &mut output,
    )
    .unwrap();
    assert_eq!(output, b"Owned copied-artifact offline acceptance bytes.\n");
    // The normal read opens an owner, so legitimate incarnation observations
    // after this point are separate from the preceding migration-only snapshot.
    drop(StateAuthority::try_acquire(root.path()).unwrap());
    for path in ["content-v1", "content-v1/objects", "content-v1/staging"] {
        assert!(root.path().join(path).is_dir());
    }
}

// A failed actual44 migration must preserve the complete genuine43 state.
fn ledger_count(root: &std::path::Path) -> i64 {
    use sqlx::{ConnectOptions, Connection};
    let authority = super::StateAuthority::try_acquire(root).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .read_only(true)
                .pragma("trusted_schema", "OFF")
                .pragma("query_only", "ON")
                .connect()
                .await
                .unwrap();
            let count = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
                .fetch_one(&mut c)
                .await
                .unwrap();
            c.close().await.unwrap();
            count
        })
}

#[test]
fn genuine43_calendar44_ddl_failure_rolls_back_all_objects_rows_files_and_version() {
    use super::{migrations, sqlite::prepare_with};
    use sqlx::{
        SqlStr,
        migrate::{Migration, MigrationType},
    };
    let root = tempfile::tempdir().unwrap();
    native43_fixture::restore(root.path());
    let original = snapshot(root.path());
    let files = frozen_files(root.path());
    assert_eq!(ledger_count(root.path()), 43);
    let mut broken = migrations::embedded()[..44].to_vec();
    assert_eq!(broken.last().unwrap().version, 44);
    broken.pop();
    broken.push(Migration::new(
        44,
        "calendar fixture rollback".into(),
        MigrationType::Simple,
        SqlStr::from_static(concat!(
            include_str!("../../migrations/0044_calendar_schedules.sql"),
            "\nCREATE TABLE calendar_schedules (id INTEGER);\n"
        )),
        false,
    ));
    assert!(prepare_with(root.path(), broken).is_err());
    assert_eq!(ledger_count(root.path()), 43);
    assert_eq!(snapshot(root.path()), original);
    assert_eq!(frozen_files(root.path()), files);
    assert_eq!(
        super::sqlite::prepare_with(root.path(), super::migrations::embedded()[..44].to_vec())
            .unwrap()
            .schema_version,
        44
    );
    assert_eq!(ledger_count(root.path()), 44);
    assert_eq!(snapshot(root.path()).0, original.0);
    assert_eq!(frozen_files(root.path()), files);
}
