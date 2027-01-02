//! The embedded format history and read-only admission checks.

use super::sqlite::DatabaseError;
use sqlx::migrate::{MigrateError, Migration, MigrationType, Migrator};
use sqlx::{SqlStr, SqliteConnection};

const APPLICATION_ID: i64 = 1_413_568_073;

pub(super) fn embedded() -> Vec<Migration> {
    vec![
        Migration::new(
            1,
            "database identity".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0001_database_identity.sql")),
            false,
        ),
        Migration::new(
            2,
            "local authority".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0002_local_authority.sql")),
            false,
        ),
        Migration::new(
            3,
            "local profiles".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0003_local_profiles.sql")),
            false,
        ),
        Migration::new(
            4,
            "password credentials".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0004_password_credentials.sql"
            )),
            false,
        ),
        Migration::new(
            5,
            "local sessions".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0005_local_sessions.sql")),
            false,
        ),
        Migration::new(
            6,
            "acquisition admission".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0006_acquisition_admission.sql"
            )),
            false,
        ),
        Migration::new(
            7,
            "acquisition attempts".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0007_acquisition_attempts.sql"
            )),
            false,
        ),
        Migration::new(
            8,
            "verified content".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0008_verified_content.sql")),
            false,
        ),
        Migration::new(
            9,
            "native partial retirement".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0009_native_partial_retirement.sql"
            )),
            false,
        ),
        Migration::new(
            10,
            "native partial cleanup".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0010_native_partial_cleanup.sql"
            )),
            false,
        ),
        Migration::new(
            11,
            "source cooldowns".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0011_source_cooldowns.sql")),
            false,
        ),
        Migration::new(
            12,
            "scoped queue index".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0012_scoped_queue_index.sql")),
            false,
        ),
        Migration::new(
            13,
            "profile inheritance".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0013_profile_inheritance.sql"
            )),
            false,
        ),
        Migration::new(
            14,
            "discovery cycles".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0014_discovery_cycles.sql")),
            false,
        ),
        Migration::new(
            15,
            "interval occurrences".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0015_interval_occurrences.sql"
            )),
            false,
        ),
        Migration::new(
            16,
            "discovery source identities".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0016_discovery_source_identities.sql"
            )),
            false,
        ),
        Migration::new(
            17,
            "discovery cycle sources".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0017_discovery_cycle_sources.sql"
            )),
            false,
        ),
        Migration::new(
            18,
            "discovery page observations".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0018_discovery_pages.sql")),
            false,
        ),
        Migration::new(
            19,
            "discovery profile family".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0019_discovery_profiles.sql")),
            false,
        ),
        Migration::new(
            20,
            "catalogue logical item identities".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0020_catalogue_items.sql")),
            false,
        ),
        Migration::new(
            21,
            "recurring interest desired policy revisions".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0021_recurring_interests.sql"
            )),
            false,
        ),
        Migration::new(
            22,
            "recurring cycle policy snapshots".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0022_recurring_cycle_policies.sql"
            )),
            false,
        ),
        Migration::new(
            23,
            "compound recurring pending history".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0023_recurring_pending.sql")),
            false,
        ),
        Migration::new(
            24,
            "complete recurring source material".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0024_recurring_source_material.sql"
            )),
            false,
        ),
        Migration::new(
            25,
            "declared feed source configuration".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0025_feed_source_configuration.sql"
            )),
            false,
        ),
        Migration::new(
            26,
            "configured recurring feed runs".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0026_recurring_feed_runs.sql"
            )),
            false,
        ),
        Migration::new(
            27,
            "managed feed admission and pending drain".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0027_managed_feed_drain.sql")),
            false,
        ),
        Migration::new(
            28,
            "declared OPDS2 source configuration".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0028_opds2_source_configuration.sql"
            )),
            false,
        ),
        Migration::new(
            29,
            "complete supplied OPDS2 catalog custody".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0029_opds2_catalog_custody.sql"
            )),
            false,
        ),
        Migration::new(
            30,
            "OPDS2 canonical projection and original link admission".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0030_opds2_canonical_admission.sql"
            )),
            false,
        ),
        Migration::new(
            31,
            "Configured OPDS2 run ownership".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0031_owned_opds2_runs.sql")),
            false,
        ),
        Migration::new(
            32,
            "Owned OPDS2 HTTP observations".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0032_owned_opds2_observations.sql"
            )),
            false,
        ),
        Migration::new(
            33,
            "Explicit original OPDS2 collection selection".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0033_opds2_collection_selection.sql"
            )),
            false,
        ),
        Migration::new(
            34,
            "Explicit OPDS2 existing source identity reviews".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0034_opds2_reviewed_identities.sql"
            )),
            false,
        ),
        Migration::new(
            35,
            "opds12 source configuration".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0035_opds12_source_configuration.sql"
            )),
            false,
        ),
        Migration::new(
            36,
            "OPDS1.2 document custody".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0036_opds12_document_custody.sql"
            )),
            false,
        ),
        Migration::new(
            37,
            "owned OPDS1.2 runs".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0037_owned_opds12_runs.sql")),
            false,
        ),
        Migration::new(
            38,
            "owned OPDS 1.2 observations".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0038_owned_opds12_observations.sql"
            )),
            false,
        ),
        Migration::new(
            39,
            "OPDS 1.2 canonical projection".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0039_opds12_canonical_projection.sql"
            )),
            false,
        ),
        Migration::new(
            40,
            "OPDS 1.2 canonical admission".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0040_opds12_canonical_admission.sql"
            )),
            false,
        ),
        Migration::new(
            41,
            "OPDS 1.2 reviewed identities".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0041_opds12_reviewed_identities.sql"
            )),
            false,
        ),
        Migration::new(
            42,
            "OPDS 1.2 native pending drain".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0042_opds12_pending_drain.sql"
            )),
            false,
        ),
        Migration::new(
            43,
            "Scoped source run ready indexes".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0043_source_run_ready_indexes.sql"
            )),
            false,
        ),
        Migration::new(
            44,
            "Retained calendar schedules and decisions".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!("../../migrations/0044_calendar_schedules.sql")),
            false,
        ),
        Migration::new(
            45,
            "Calendar-capable immutable discovery preferences".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0045_calendar_discovery_profiles.sql"
            )),
            false,
        ),
        Migration::new(
            46,
            "Calendar-capable immutable recurring interest preferences".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0046_calendar_recurring_interests.sql"
            )),
            false,
        ),
        Migration::new(
            47,
            "Calendar-capable immutable cycle policy observations".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0047_calendar_cycle_preferences.sql"
            )),
            false,
        ),
        Migration::new(
            48,
            "Configured calendar source ownership".into(),
            MigrationType::Simple,
            SqlStr::from_static(include_str!(
                "../../migrations/0048_calendar_source_ownership.sql"
            )),
            false,
        ),
    ]
}

pub(super) fn validate(history: &[Migration]) -> Result<(), DatabaseError> {
    let mut previous = 0;
    if history
        .first()
        .is_none_or(|migration| migration.version != 1)
    {
        return Err(DatabaseError::Integrity);
    }
    for migration in history {
        if migration.version <= previous
            || migration.migration_type != MigrationType::Simple
            || migration.no_tx
            || migration
                .sql
                .as_str()
                .trim_start()
                .starts_with("-- no-transaction")
        {
            return Err(DatabaseError::Integrity);
        }
        previous = migration.version;
    }
    Ok(())
}

pub(super) async fn preflight(
    connection: &mut SqliteConnection,
    manifest: &Migrator,
) -> Result<i64, DatabaseError> {
    let identity: i64 = sqlx::query_scalar("PRAGMA application_id")
        .fetch_one(&mut *connection)
        .await?;
    if identity != 0 && identity != APPLICATION_ID {
        return Err(DatabaseError::ForeignDatabase);
    }
    let objects: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM main.sqlite_schema WHERE name NOT GLOB 'sqlite_*'",
    )
    .fetch_one(&mut *connection)
    .await?;
    if identity == 0 && objects == 0 {
        return Ok(0);
    }
    let kind: Option<String> =
        sqlx::query_scalar("SELECT type FROM main.sqlite_schema WHERE name='_sqlx_migrations'")
            .fetch_optional(&mut *connection)
            .await?;
    if identity == 0 && (objects != 1 || kind.as_deref() != Some("table")) {
        return Err(DatabaseError::ForeignDatabase);
    }
    if kind.as_deref() != Some("table") {
        return Err(DatabaseError::Integrity);
    }
    check_ledger_shape(connection).await?;
    if identity == 0 {
        let nonempty = sqlx::query("SELECT 1 FROM _sqlx_migrations LIMIT 1")
            .fetch_optional(&mut *connection)
            .await?
            .is_some();
        return if nonempty {
            Err(DatabaseError::ForeignDatabase)
        } else {
            Ok(0)
        };
    }
    check_history(connection, manifest).await
}

async fn check_ledger_shape(connection: &mut SqliteConnection) -> Result<(), DatabaseError> {
    // Match the pinned driver's ledger, including constraints, not just columns.
    const EXPECTED: &str = "CREATE TABLE _sqlx_migrations (
        version BIGINT PRIMARY KEY,
        description TEXT NOT NULL,
        installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
        success BOOLEAN NOT NULL,
        checksum BLOB NOT NULL,
        execution_time BIGINT NOT NULL
    )";
    let definition: String = sqlx::query_scalar(
        "SELECT sql FROM main.sqlite_schema WHERE name='_sqlx_migrations' AND type='table'",
    )
    .fetch_one(&mut *connection)
    .await?;
    let normalized = |sql: &str| {
        sql.split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_end_matches(';')
            .to_ascii_lowercase()
    };
    if normalized(&definition) != normalized(EXPECTED) {
        return Err(DatabaseError::Integrity);
    }
    let attachments: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM main.sqlite_schema WHERE tbl_name='_sqlx_migrations'
         AND name<>'_sqlx_migrations' AND name NOT GLOB 'sqlite_*'",
    )
    .fetch_one(connection)
    .await?;
    if attachments != 0 {
        return Err(DatabaseError::Integrity);
    }
    Ok(())
}

async fn check_history(
    connection: &mut SqliteConnection,
    manifest: &Migrator,
) -> Result<i64, DatabaseError> {
    let known: Vec<_> = manifest.iter().collect();
    let limit = i64::try_from(known.len()).map_err(|_| DatabaseError::Integrity)? + 1;
    let rows: Vec<(i64, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT version, success, checksum FROM _sqlx_migrations ORDER BY version LIMIT ?",
    )
    .bind(limit)
    .fetch_all(connection)
    .await?;
    if rows.is_empty() {
        return Err(DatabaseError::Integrity);
    }
    for (index, (version, success, checksum)) in rows.iter().enumerate() {
        if *success == 0 {
            return Err(MigrateError::Dirty(*version).into());
        }
        if *success != 1 {
            return Err(DatabaseError::Integrity);
        }
        let migration = known
            .iter()
            .find(|migration| migration.version == *version)
            .ok_or(MigrateError::VersionMissing(*version))?;
        if known
            .get(index)
            .is_none_or(|entry| entry.version != *version)
        {
            return Err(DatabaseError::Integrity);
        }
        if migration.checksum.as_ref() != checksum {
            return Err(MigrateError::VersionMismatch(*version).into());
        }
    }
    Ok(rows.last().expect("nonempty history").0)
}

pub(super) async fn postcheck(
    connection: &mut SqliteConnection,
    manifest: &Migrator,
) -> Result<i64, DatabaseError> {
    let version = preflight(connection, manifest).await?;
    let identity: i64 = sqlx::query_scalar("PRAGMA application_id")
        .fetch_one(&mut *connection)
        .await?;
    if identity != APPLICATION_ID || Some(version) != manifest.iter().last().map(|m| m.version) {
        return Err(DatabaseError::Integrity);
    }
    let integrity: Vec<String> = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_all(&mut *connection)
        .await?;
    let foreign_key = sqlx::query("PRAGMA foreign_key_check")
        .fetch_optional(connection)
        .await?;
    if integrity != ["ok"] || foreign_key.is_some() {
        return Err(DatabaseError::Integrity);
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::sqlite::prepare_with;
    use crate::persistence::{DatabaseError, StateAuthority, prepare_database};
    use sqlx::migrate::{MigrateError, Migration, MigrationType};
    use sqlx::{ConnectOptions, Connection, SqlStr};

    pub(super) fn migration(version: i64, sql: &'static str) -> Migration {
        Migration::new(
            version,
            "fixture".into(),
            MigrationType::Simple,
            SqlStr::from_static(sql),
            false,
        )
    }

    pub(super) fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    pub(super) fn fixture_bytes(value: &str) -> Vec<u8> {
        assert_eq!(value.len() % 2, 0);
        let digit = |b: u8| match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            _ => panic!("noncanonical fixture hex"),
        };
        value
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (digit(pair[0]) << 4) | digit(pair[1]))
            .collect()
    }

    pub(super) fn native_v10_fixture(root: &std::path::Path) -> serde_json::Value {
        use std::io::Write;
        let text = include_str!("../../tests/fixtures/native-v10.json");
        assert!(text.len() < 2_000_000);
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(fixture["format"], "taviolo-native-v10-fixture");
        assert_eq!(
            fixture["source_commit"],
            "a3fe4faddd401b3c5a7f2cf8916c96d4c39136a2"
        );
        assert_eq!(fixture["synthetic_key_material"], true);
        let files = fixture["files"].as_object().unwrap();
        assert_eq!(files.len(), 5);
        let hex = |value: &str, size: usize| {
            value.len() == size && value.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
        };
        for (name, value) in files {
            let parts = name.split('/').collect::<Vec<_>>();
            assert!(!name.contains('\\'));
            assert!(
                std::path::Path::new(name)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
            );
            assert!(match parts.as_slice() {
                ["state.sqlite3"] | ["acquisition.key"] | ["content-v1", "identity"] => true,
                ["content-v1", "objects", leaf] => hex(leaf, 64),
                ["content-v1", "staging", leaf] =>
                    leaf.strip_suffix(".part").is_some_and(|id| hex(id, 32)),
                _ => false,
            });
            let path = root.join(name);
            let mut directory = std::fs::DirBuilder::new();
            directory.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                directory.mode(0o700);
            }
            directory.create(path.parent().unwrap()).unwrap();
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(path).unwrap();
            file.write_all(&fixture_bytes(value.as_str().unwrap()))
                .unwrap();
            file.sync_all().unwrap();
        }
        fixture
    }

    async fn v10_records(c: &mut SqliteConnection) -> serde_json::Value {
        let ledger:Vec<(i64,String,String,bool,String,i64)>=sqlx::query_as("SELECT version,description,CAST(installed_on AS TEXT),success,hex(checksum),execution_time FROM _sqlx_migrations WHERE version<=10 ORDER BY version").fetch_all(&mut *c).await.unwrap();
        let state:Vec<(String,String,String,i64,i64,i64,i64)>=sqlx::query_as("SELECT hex(material_id),hex(execution_incarnation),hex(key_check),pending_jobs,active_attempts,reserved_bytes,retained_bytes FROM acquisition_state ORDER BY id").fetch_all(&mut *c).await.unwrap();
        type Intent = (
            i64,
            i64,
            i64,
            i64,
            String,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
        );
        let jobs:Vec<Intent>=sqlx::query_as("SELECT id,state_id,principal_id,library_id,request_key,max_bytes,max_attempts,attempts,phase,not_before,cancel_requested,created_at FROM acquisition_jobs ORDER BY id").fetch_all(&mut *c).await.unwrap();
        let inputs: Vec<(i64, String)> =
            sqlx::query_as("SELECT job_id,hex(ciphertext) FROM acquisition_inputs ORDER BY job_id")
                .fetch_all(&mut *c)
                .await
                .unwrap();
        let roots: Vec<(i64, String, String, i64)> =
            sqlx::query_as("SELECT id,name,hex(identity),kind FROM storage_roots ORDER BY id")
                .fetch_all(&mut *c)
                .await
                .unwrap();
        let blobs: Vec<(i64, String, i64)> =
            sqlx::query_as("SELECT id,hex(sha256),byte_length FROM content_blobs ORDER BY id")
                .fetch_all(&mut *c)
                .await
                .unwrap();
        let locations:Vec<(i64,i64,i64)>=sqlx::query_as("SELECT blob_id,storage_id,verified_at FROM content_locations ORDER BY blob_id,storage_id").fetch_all(&mut *c).await.unwrap();
        let assets: Vec<(i64, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT id,library_id,created_by,blob_id,verified_at FROM assets ORDER BY id",
        )
        .fetch_all(&mut *c)
        .await
        .unwrap();
        type Stage = (
            String,
            i64,
            String,
            i64,
            String,
            i64,
            i64,
            String,
            Option<i64>,
        );
        let stages:Vec<Stage>=sqlx::query_as("SELECT hex(id),job_id,hex(incarnation),generation,hex(owner),storage_id,phase,hex(sha256),byte_length FROM acquisition_stages ORDER BY job_id,generation").fetch_all(&mut *c).await.unwrap();
        let results: Vec<(i64, String, i64)> = sqlx::query_as(
            "SELECT job_id,hex(stage_id),asset_id FROM acquisition_results ORDER BY job_id",
        )
        .fetch_all(&mut *c)
        .await
        .unwrap();
        type Stopped = (
            i64,
            i64,
            String,
            String,
            i64,
            String,
            i64,
            i64,
            i64,
            i64,
            i64,
        );
        let retired:Vec<Stopped>=sqlx::query_as("SELECT job_id,generation,hex(incarnation),hex(owner),storage_id,hex(stage_id),reservation_bytes,disposition,retry_at,result_phase,observed_at FROM native_stopped_attempts ORDER BY job_id,generation").fetch_all(&mut *c).await.unwrap();
        let intents: Vec<(String, i64)> = sqlx::query_as(
            "SELECT hex(stage_id),requested_at FROM native_cleanup_intents ORDER BY stage_id",
        )
        .fetch_all(&mut *c)
        .await
        .unwrap();
        let confirmations: Vec<(String, i64)> = sqlx::query_as(
            "SELECT hex(stage_id),observed_at FROM native_cleanup_confirmations ORDER BY stage_id",
        )
        .fetch_all(&mut *c)
        .await
        .unwrap();
        serde_json::json!({"ledger":ledger,"state":state,"jobs":jobs,"inputs":inputs,"roots":roots,"blobs":blobs,"locations":locations,"assets":assets,"stages":stages,"results":results,"retired":retired,"intents":intents,"confirmations":confirmations})
    }

    #[test]
    fn genuine_v10_content_source_and_cleanup_snapshot_survives_v11_without_rewriting_history() {
        use crate::{
            content::{LocalContent, NativeCleanupState, RetiredStageId, StoredAssetId},
            credentials::PrincipalId,
            persistence::{
                acquisitions::AcquisitionCapacity, local_profiles::LibraryId, store::StoreOwner,
            },
        };
        use std::num::{NonZeroU8, NonZeroU16};
        let root = tempfile::tempdir().unwrap();
        let fixture = native_v10_fixture(root.path());
        assert_eq!(fixture["expected"]["pending_jobs"], 1);
        assert_eq!(fixture["expected"]["active_attempts"], 0);
        assert_eq!(fixture["expected"]["reserved_bytes"], 0);
        assert_eq!(fixture["expected"]["retained_bytes"], 100);
        let old = embedded().into_iter().take(10).collect::<Vec<_>>();
        assert_eq!(
            prepare_with(root.path(), old.clone())
                .unwrap()
                .schema_version,
            10
        );
        let key = std::fs::read(root.path().join("acquisition.key")).unwrap();
        let identity = std::fs::read(root.path().join("content-v1/identity")).unwrap();
        let before = {
            let authority = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(authority.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let rows = v10_records(&mut c).await;
                assert_eq!(rows["jobs"].as_array().unwrap().len(), 4);
                assert_eq!(rows["assets"].as_array().unwrap().len(), 1);
                assert_eq!(rows["retired"].as_array().unwrap().len(), 2);
                assert_eq!(rows["intents"].as_array().unwrap().len(), 2);
                assert_eq!(rows["confirmations"].as_array().unwrap().len(), 1);
                assert_eq!(rows["ledger"].as_array().unwrap().len(), 10);
                c.close().await.unwrap();
                rows
            })
        };
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        {
            let authority = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(authority.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                assert_eq!(v10_records(&mut c).await, before);
                let count:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM source_cooldown_keys)+(SELECT count(*) FROM source_cooldowns)+(SELECT count(*) FROM source_cooldown_observations)").fetch_one(&mut c).await.unwrap();
                assert_eq!(count, 0);
                let versions: Vec<i64> =
                    sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
                        .fetch_all(&mut c)
                        .await
                        .unwrap();
                assert_eq!(versions, (1..=48).collect::<Vec<_>>());
                c.close().await.unwrap();
            });
        }
        assert!(std::fs::read(root.path().join("acquisition.key")).unwrap() == key);
        assert!(std::fs::read(root.path().join("content-v1/identity")).unwrap() == identity);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
        let mut reader = content
            .open_asset(
                PrincipalId(1),
                LibraryId(1),
                StoredAssetId::from_u64(1).unwrap(),
                true,
            )
            .unwrap();
        let mut bytes = Vec::new();
        while let Some(chunk) = reader.next_chunk().unwrap() {
            bytes.extend_from_slice(chunk.bytes());
        }
        assert_eq!(
            bytes,
            fixture_bytes(fixture["expected"]["asset_bytes"].as_str().unwrap())
        );
        drop(reader);
        let partial =
            RetiredStageId::parse(fixture["expected"]["retained_stage"].as_str().unwrap()).unwrap();
        let history = content
            .retired_partials(None, NonZeroU8::new(8).unwrap())
            .unwrap();
        assert_eq!(history.entries.len(), 2);
        let pending = history
            .entries
            .iter()
            .find(|entry| entry.id == partial)
            .unwrap();
        assert_eq!(pending.cleanup, NativeCleanupState::Pending);
        assert_eq!(pending.retained_reservation_bytes, 100);
        let path = root
            .path()
            .join("content-v1/staging")
            .join(format!("{partial}.part"));
        assert_eq!(
            std::fs::read(&path).unwrap(),
            fixture_bytes(fixture["expected"]["retained_prefix"].as_str().unwrap())
        );
        assert_eq!(
            content
                .cleanup_retired_partial(partial)
                .unwrap()
                .released_reservation_bytes,
            100
        );
        assert!(!path.exists());
        content
            .verify_asset(
                PrincipalId(1),
                LibraryId(1),
                StoredAssetId::from_u64(1).unwrap(),
                true,
            )
            .unwrap();
        let claim = block_on(owner.client().claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
            NonZeroU16::new(600).unwrap(),
        ))
        .unwrap()
        .unwrap();
        assert_eq!(claim.record.id.get(), 4);
        assert!(claim.source.expose_secret().ends_with("/never-requested"));
        assert!(
            block_on(owner.client().list_source_cooldowns(None, NonZeroU8::MIN))
                .unwrap()
                .entries
                .is_empty()
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
        assert!(matches!(
            prepare_with(root.path(), old),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(11)))
        ));
    }

    #[test]
    fn v1_upgrades_to_local_authority_without_rewriting_identity_history() {
        let root = tempfile::tempdir().unwrap();
        let identity = embedded()[0].clone();
        prepare_with(root.path(), vec![identity.clone()]).unwrap();
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        let authority = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let checksum: Vec<u8> =
                sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version=1")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
            assert_eq!(checksum, identity.checksum.as_ref());
            let tables: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name GLOB 'authority_*'",
            )
            .fetch_one(&mut connection)
            .await
            .unwrap();
            assert_eq!(tables, 4);
            connection.close().await.unwrap();
        });
        drop(authority);
        assert!(matches!(
            prepare_with(root.path(), vec![identity]),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(2)))
        ));
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    }

    #[test]
    fn an_old_v2_manifest_refuses_the_profile_upgrade() {
        let root = tempfile::tempdir().unwrap();
        let old_history = embedded()[..2].to_vec();
        assert_eq!(
            prepare_with(root.path(), old_history.clone())
                .unwrap()
                .schema_version,
            2
        );
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert!(matches!(
            prepare_with(root.path(), old_history),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(3)))
        ));
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    fn v3_upgrades_credentials_without_rewriting_profiles_or_prior_history() {
        let root = tempfile::tempdir().unwrap();
        let history = embedded()[..3].to_vec();
        let original: Vec<_> = history
            .iter()
            .map(|entry| entry.checksum.to_vec())
            .collect();
        prepare_with(root.path(), history.clone()).unwrap();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .connect()
                .await
                .unwrap();
            sqlx::raw_sql("INSERT INTO authority_principals DEFAULT VALUES; INSERT INTO authority_libraries DEFAULT VALUES; INSERT INTO authority_grants VALUES(1,1,1); INSERT INTO authority_provisioning VALUES('preserved',1,1); INSERT INTO local_profile_revisions VALUES(1,'preserved',1,1,3);").execute(&mut connection).await.unwrap();
            connection.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            crate::persistence::store::StoreOwner::open(
                root.path(),
                std::num::NonZeroU16::new(1).unwrap()
            ),
            Err(crate::persistence::store::StoreError::Integrity)
        ));
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let checksums: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT checksum FROM _sqlx_migrations WHERE version<=3 ORDER BY version",
            )
            .fetch_all(&mut connection)
            .await
            .unwrap();
            assert_eq!(checksums, original);
            let parallelism: i64 = sqlx::query_scalar("SELECT parallelism FROM local_profile_revisions WHERE library_id=1 AND profile_key='preserved' AND revision=1").fetch_one(&mut connection).await.unwrap();
            assert_eq!(parallelism, 3);
            let credential_count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM local_password_credentials")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
            assert_eq!(credential_count, 0);
            connection.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            prepare_with(root.path(), history),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(4)))
        ));
    }

    #[test]
    fn embedded_history_preserves_identity_and_adds_authority_and_profiles() {
        let history = embedded();
        validate(&history).unwrap();
        assert_eq!(history.len(), 48);
        assert_eq!(history[0].version, 1);
        assert_eq!(history[1].version, 2);
        assert_eq!(history[2].version, 3);
        assert_eq!(history[3].version, 4);
        assert_eq!(history[4].version, 5);
        assert_eq!(history[5].version, 6);
        assert_eq!(history[6].version, 7);
        assert_eq!(history[7].version, 8);
        assert_eq!(history[8].version, 9);
        assert_eq!(history[9].version, 10);
        assert_eq!(history[10].version, 11);
        assert_eq!(history[11].version, 12);
        assert_eq!(history[12].version, 13);
        assert_eq!(history[13].version, 14);
        assert_eq!(history[14].version, 15);
        assert_eq!(history[15].version, 16);
        assert_eq!(history[16].version, 17);
        assert_eq!(history[17].version, 18);
        assert_eq!(history[18].version, 19);
        assert_eq!(history[19].version, 20);
        assert_eq!(history[20].version, 21);
        assert_eq!(history[21].version, 22);
        assert_eq!(history[22].version, 23);
        assert_eq!(history[23].version, 24);
        assert_eq!(history[24].version, 25);
        assert_eq!(history[25].version, 26);
        assert_eq!(history[26].version, 27);
        assert_eq!(history[27].version, 28);
        assert_eq!(history[28].version, 29);
        assert_eq!(history[29].version, 30);
        assert_eq!(history[30].version, 31);
        assert_eq!(history[31].version, 32);
        assert_eq!(history[32].version, 33);
        assert_eq!(history[33].version, 34);
        assert_eq!(history[34].version, 35);
        assert_eq!(history[35].version, 36);
        assert_eq!(history[36].version, 37);
        assert_eq!(history[37].version, 38);
        assert_eq!(history[38].version, 39);
        assert_eq!(history[39].version, 40);
        assert_eq!(history[40].version, 41);
        assert_eq!(history[41].version, 42);
        assert_eq!(history[42].version, 43);
        assert_eq!(history[43].version, 44);
        assert_eq!(history[44].version, 45);
        assert!(
            history
                .iter()
                .all(|entry| !entry.no_tx && !entry.sql.as_str().contains('\r'))
        );
        assert!(
            history[0]
                .sql
                .as_str()
                .contains("PRAGMA application_id = 1413568073;")
        );
    }

    #[test]
    fn v4_upgrades_sessions_without_rewriting_credentials_or_prior_history() {
        let root = tempfile::tempdir().unwrap();
        let history = embedded()[..4].to_vec();
        assert_eq!(
            prepare_with(root.path(), history.clone())
                .unwrap()
                .schema_version,
            4
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            sqlx::raw_sql("INSERT INTO authority_principals VALUES(1); INSERT INTO local_password_credentials VALUES(1,'preserved',1,1,'synthetic verifier placeholder for SQL-only fixtures');").execute(&mut connection).await.unwrap();
            connection.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            crate::persistence::store::StoreOwner::open(
                root.path(),
                std::num::NonZeroU16::new(1).unwrap()
            ),
            Err(crate::persistence::store::StoreError::Integrity)
        ));
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let checksums: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT checksum FROM _sqlx_migrations WHERE version<=4 ORDER BY version",
            )
            .fetch_all(&mut connection)
            .await
            .unwrap();
            assert_eq!(
                checksums,
                history
                    .iter()
                    .map(|entry| entry.checksum.to_vec())
                    .collect::<Vec<_>>()
            );
            let credential:(String,i64,String)=sqlx::query_as("SELECT login_name,revision,password_hash FROM local_password_credentials WHERE principal_id=1").fetch_one(&mut connection).await.unwrap();
            assert_eq!(
                credential,
                (
                    "preserved".into(),
                    1,
                    "synthetic verifier placeholder for SQL-only fixtures".into()
                )
            );
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM local_authenticated_sessions")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
            assert_eq!(count, 0);
            connection.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            prepare_with(root.path(), history),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(5)))
        ));
    }

    #[test]
    fn v6_adds_leases_without_rewriting_source_key_ciphertext_intent_or_history() {
        use crate::persistence::store::StoreOwner;
        use crate::persistence::{acquisitions as acq, local_authority as authority};
        use std::num::{NonZeroU16, NonZeroU32};
        use taviolo_core::security::Action;
        use zeroize::Zeroizing;
        let root = tempfile::tempdir().unwrap();
        let history = embedded()[..6].to_vec();
        assert_eq!(
            prepare_with(root.path(), history.clone())
                .unwrap()
                .schema_version,
            6
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let (scope, record, ciphertext) = block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut connection,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("legacy").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!("expected legacy scope")
            };
            authority::apply(
                &mut connection,
                authority::AuthorityOperation::grant(
                    scope.principal,
                    scope.library,
                    Action::CreateJob,
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let mut runtime = acq::SourceRuntime::new(guard.root());
            let acq::AcquisitionOutcome::Admitted(admitted) = acq::apply(
                &mut connection,
                &mut runtime,
                acq::AcquisitionOperation::Admit {
                    principal: scope.principal,
                    library: scope.library,
                    operator_permits: true,
                    key: acq::AcquisitionKey::parse("legacy").unwrap(),
                    request: acq::HttpAcquisitionRequest::new(
                        acq::SourceUri::from_owned(
                            "https://fixture.invalid/legacy?token=synthetic".into(),
                        )
                        .unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    max_pending: NonZeroU32::new(8).unwrap(),
                },
            )
            .await
            .unwrap() else {
                panic!("expected legacy intent")
            };
            let ciphertext: Vec<u8> =
                sqlx::query_scalar("SELECT ciphertext FROM acquisition_inputs WHERE job_id=1")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
            drop(runtime);
            connection.close().await.unwrap();
            (scope, admitted.record, ciphertext)
        });
        drop(guard);
        let key = Zeroizing::new(std::fs::read(root.path().join("acquisition.key")).unwrap());
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert!(
            std::fs::read(root.path().join("acquisition.key"))
                .unwrap()
                .as_slice()
                == key.as_slice()
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let saved: Vec<u8> =
                sqlx::query_scalar("SELECT ciphertext FROM acquisition_inputs WHERE job_id=1")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
            assert_eq!(saved, ciphertext);
            let checksums: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT checksum FROM _sqlx_migrations WHERE version<=6 ORDER BY version",
            )
            .fetch_all(&mut connection)
            .await
            .unwrap();
            assert_eq!(
                checksums,
                history
                    .iter()
                    .map(|entry| entry.checksum.to_vec())
                    .collect::<Vec<_>>()
            );
            connection.close().await.unwrap();
        });
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let replay = owner
                .client()
                .admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &acq::AcquisitionKey::parse("legacy").unwrap(),
                    acq::HttpAcquisitionRequest::new(
                        acq::SourceUri::from_owned(
                            "https://fixture.invalid/legacy?token=synthetic".into(),
                        )
                        .unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(8).unwrap(),
                )
                .await
                .unwrap();
            assert!(replay.replayed);
            assert_eq!(replay.record, record);
            let claim = owner
                .client()
                .claim_http_acquisition(
                    true,
                    acq::AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
                    NonZeroU16::new(60).unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(claim.record.id, record.id);
            assert_eq!(claim.record.snapshot.attempts, 1);
            assert_eq!(
                claim.source.expose_secret(),
                "https://fixture.invalid/legacy?token=synthetic"
            );
            owner.shutdown().await.unwrap();
        });
        assert!(matches!(
            prepare_with(root.path(), history),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(7)))
        ));
    }

    #[test]
    fn v7_preserves_live_claim_key_input_counters_and_history_when_adding_content() {
        use crate::persistence::store::StoreOwner;
        use crate::persistence::{acquisitions as acq, local_authority as authority};
        use std::num::{NonZeroU16, NonZeroU32};
        use taviolo_core::security::Action;
        use zeroize::Zeroizing;

        async fn snapshot(
            c: &mut SqliteConnection,
        ) -> (String, String, String, Vec<u8>, Vec<Vec<u8>>) {
            let state = sqlx::query_scalar("SELECT hex(material_id)||':'||hex(execution_incarnation)||':'||hex(key_check)||':'||pending_jobs||':'||active_attempts||':'||reserved_bytes FROM acquisition_state WHERE id=1").fetch_one(&mut *c).await.unwrap();
            let job = sqlx::query_scalar("SELECT id||':'||state_id||':'||principal_id||':'||library_id||':'||request_key||':'||max_bytes||':'||max_attempts||':'||attempts||':'||phase||':'||not_before||':'||cancel_requested||':'||created_at FROM acquisition_jobs WHERE id=1").fetch_one(&mut *c).await.unwrap();
            let attempt = sqlx::query_scalar("SELECT job_id||':'||generation||':'||hex(owner)||':'||observed_at||':'||lease_until||':'||reservation_bytes FROM acquisition_attempts WHERE job_id=1").fetch_one(&mut *c).await.unwrap();
            let input =
                sqlx::query_scalar("SELECT ciphertext FROM acquisition_inputs WHERE job_id=1")
                    .fetch_one(&mut *c)
                    .await
                    .unwrap();
            let history = sqlx::query_scalar(
                "SELECT checksum FROM _sqlx_migrations WHERE version<=7 ORDER BY version",
            )
            .fetch_all(c)
            .await
            .unwrap();
            (state, job, attempt, input, history)
        }
        let root = tempfile::tempdir().unwrap();
        let history = embedded()[..7].to_vec();
        assert_eq!(
            prepare_with(root.path(), history.clone())
                .unwrap()
                .schema_version,
            7
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let (claim, saved) = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut c,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("native-upgrade").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!("expected scope")
            };
            authority::apply(
                &mut c,
                authority::AuthorityOperation::grant(
                    scope.principal,
                    scope.library,
                    Action::CreateJob,
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let mut runtime = acq::SourceRuntime::new(guard.root());
            acq::apply(
                &mut c,
                &mut runtime,
                acq::AcquisitionOperation::Admit {
                    principal: scope.principal,
                    library: scope.library,
                    operator_permits: true,
                    key: acq::AcquisitionKey::parse("native-upgrade").unwrap(),
                    request: acq::HttpAcquisitionRequest::new(
                        acq::SourceUri::from_owned(
                            "https://fixture.invalid/native-upgrade?token=synthetic".into(),
                        )
                        .unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    max_pending: NonZeroU32::new(8).unwrap(),
                },
            )
            .await
            .unwrap();
            // Seed the historical v7 shape directly. The current claimer needs
            // the retained-byte accounting introduced by migration9.
            let incarnation: Vec<u8> = sqlx::query_scalar(
                "SELECT execution_incarnation FROM acquisition_state WHERE id=1",
            )
            .fetch_one(&mut c)
            .await
            .unwrap();
            let owner = std::num::NonZeroU128::new(0x252525).unwrap();
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            let mut transaction = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
            assert_eq!(
                sqlx::query(
                    "UPDATE acquisition_jobs SET phase=1,attempts=1 WHERE id=1 AND phase=0"
                )
                .execute(&mut *transaction)
                .await
                .unwrap()
                .rows_affected(),
                1
            );
            sqlx::query("INSERT INTO acquisition_attempts(job_id,generation,owner,observed_at,lease_until,reservation_bytes) VALUES(1,1,?,?,?,100)").bind(owner.get().to_be_bytes().as_slice()).bind(now).bind(now+600).execute(&mut *transaction).await.unwrap();
            transaction.commit().await.unwrap();
            let lease = acq::AcquisitionLease::for_migration_fixture(
                taviolo_core::jobs::AttemptKey {
                    job: std::num::NonZeroU128::new(1).unwrap(),
                    incarnation: std::num::NonZeroU128::new(u128::from_be_bytes(
                        incarnation.try_into().unwrap(),
                    ))
                    .unwrap(),
                    generation: NonZeroU32::new(1).unwrap(),
                },
                owner,
            );
            let acq::AcquisitionOutcome::Record(Some(record)) = acq::apply(
                &mut c,
                &mut runtime,
                acq::AcquisitionOperation::Inspect {
                    principal: scope.principal,
                    library: scope.library,
                    operator_permits: true,
                    id: acq::AcquisitionId::from_u64(1).unwrap(),
                },
            )
            .await
            .unwrap() else {
                panic!("expected historical v7 claim record");
            };
            let claim = acq::AcquisitionClaim {
                record,
                lease,
                lease_until: now + 600,
                source: acq::SourceUri::from_owned(
                    "https://fixture.invalid/native-upgrade?token=synthetic".into(),
                )
                .unwrap(),
            };
            let saved = snapshot(&mut c).await;
            c.close().await.unwrap();
            (claim, saved)
        });
        drop(guard);
        let key = Zeroizing::new(std::fs::read(root.path().join("acquisition.key")).unwrap());
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert!(
            std::fs::read(root.path().join("acquisition.key"))
                .unwrap()
                .as_slice()
                == key.as_slice()
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            assert_eq!(snapshot(&mut c).await, saved);
            assert_eq!(
                saved.4,
                history
                    .iter()
                    .map(|m| m.checksum.to_vec())
                    .collect::<Vec<_>>()
            );
            let rows: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM storage_roots)+(SELECT count(*) FROM content_blobs)+(SELECT count(*) FROM content_locations)+(SELECT count(*) FROM assets)+(SELECT count(*) FROM acquisition_stages)+(SELECT count(*) FROM acquisition_results)").fetch_one(&mut c).await.unwrap();
            assert_eq!(rows, 0);
            c.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            prepare_with(root.path(), history),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(8)))
        ));
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            let record = owner
                .client()
                .inspect_acquisition(
                    claim.record.principal,
                    claim.record.library,
                    true,
                    claim.record.id,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(record, claim.record);
            assert!(matches!(
                owner
                    .client()
                    .renew_acquisition_lease(claim.lease, true, NonZeroU16::new(600).unwrap())
                    .await,
                Err(crate::persistence::store::RequestError::Operation(
                    acq::AcquisitionError::StaleAttempt
                ))
            ));
            owner.shutdown().await.unwrap();
        });
    }

    #[test]
    fn v5_adds_acquisition_without_rewriting_credentials_sessions_or_history() {
        let root = tempfile::tempdir().unwrap();
        let history = embedded()[..5].to_vec();
        assert_eq!(
            prepare_with(root.path(), history.clone())
                .unwrap()
                .schema_version,
            5
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            sqlx::raw_sql("INSERT INTO authority_principals VALUES(1); INSERT INTO authority_libraries VALUES(1); INSERT INTO authority_grants VALUES(1,1,1); INSERT INTO local_password_credentials VALUES(1,'preserved',1,1,'synthetic-sql-only-verifier-long-enough'); INSERT INTO local_authenticated_sessions VALUES('AAAAAAAAAAAAAAAAAAAAAA',1,1,0,3600);")
                .execute(&mut connection).await.unwrap();
            connection.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            crate::persistence::store::StoreOwner::open(
                root.path(),
                std::num::NonZeroU16::new(1).unwrap()
            ),
            Err(crate::persistence::store::StoreError::Integrity)
        ));
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert!(!root.path().join("acquisition.key").exists());
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let checksums: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT checksum FROM _sqlx_migrations WHERE version<=5 ORDER BY version",
            )
            .fetch_all(&mut connection)
            .await
            .unwrap();
            assert_eq!(
                checksums,
                history
                    .iter()
                    .map(|entry| entry.checksum.to_vec())
                    .collect::<Vec<_>>()
            );
            let verifier: String = sqlx::query_scalar(
                "SELECT password_hash FROM local_password_credentials WHERE principal_id=1",
            )
            .fetch_one(&mut connection)
            .await
            .unwrap();
            assert_eq!(verifier, "synthetic-sql-only-verifier-long-enough");
            let session: (String, i64) = sqlx::query_as("SELECT session_id,expires_at FROM local_authenticated_sessions WHERE principal_id=1").fetch_one(&mut connection).await.unwrap();
            assert_eq!(session, ("AAAAAAAAAAAAAAAAAAAAAA".into(), 3600));
            let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM acquisition_jobs")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            assert_eq!(jobs, 0);
            connection.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            prepare_with(root.path(), history),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(6)))
        ));
    }

    #[test]
    fn v8_upgrade_preserves_claims_prepared_and_stored_metadata_and_source_material() {
        use crate::persistence::{acquisitions as acq, local_authority as authority};
        use std::num::NonZeroU32;
        use taviolo_core::security::Action;
        use zeroize::Zeroizing;
        async fn snapshot(c: &mut SqliteConnection) -> Vec<Option<String>> {
            let mut result = Vec::new();
            // Explicit historical columns exclude only the new v9 accounting column.
            for query in [
                "SELECT group_concat(id||':'||hex(material_id)||':'||hex(execution_incarnation)||':'||hex(key_check)||':'||pending_jobs||':'||active_attempts||':'||reserved_bytes) FROM acquisition_state",
                "SELECT group_concat(v) FROM(SELECT id||':'||state_id||':'||principal_id||':'||library_id||':'||request_key||':'||max_bytes||':'||max_attempts||':'||attempts||':'||phase||':'||not_before||':'||cancel_requested||':'||created_at v FROM acquisition_jobs ORDER BY id)",
                "SELECT group_concat(v) FROM(SELECT job_id||':'||hex(ciphertext) v FROM acquisition_inputs ORDER BY job_id)",
                "SELECT group_concat(v) FROM(SELECT job_id||':'||generation||':'||hex(owner)||':'||observed_at||':'||lease_until||':'||reservation_bytes v FROM acquisition_attempts ORDER BY job_id)",
                "SELECT group_concat(v) FROM(SELECT hex(id)||':'||job_id||':'||hex(incarnation)||':'||generation||':'||hex(owner)||':'||storage_id||':'||phase||':'||quote(sha256)||':'||quote(byte_length) v FROM acquisition_stages ORDER BY job_id)",
                "SELECT group_concat(id||':'||name||':'||hex(identity)||':'||kind) FROM storage_roots",
                "SELECT group_concat(id||':'||hex(sha256)||':'||byte_length) FROM content_blobs",
                "SELECT group_concat(blob_id||':'||storage_id||':'||verified_at) FROM content_locations",
                "SELECT group_concat(id||':'||library_id||':'||created_by||':'||blob_id||':'||verified_at) FROM assets",
                "SELECT group_concat(job_id||':'||hex(stage_id)||':'||asset_id) FROM acquisition_results",
                "SELECT group_concat(v) FROM(SELECT version||':'||hex(checksum)||':'||success v FROM _sqlx_migrations WHERE version<=8 ORDER BY version)",
            ] {
                result.push(sqlx::query_scalar(query).fetch_one(&mut *c).await.unwrap());
            }
            result
        }
        let root = tempfile::tempdir().unwrap();
        let history = embedded()[..8].to_vec();
        assert_eq!(
            prepare_with(root.path(), history.clone())
                .unwrap()
                .schema_version,
            8
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let before = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut c,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("v8-retirement").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!("scope");
            };
            authority::apply(
                &mut c,
                authority::AuthorityOperation::grant(
                    scope.principal,
                    scope.library,
                    Action::CreateJob,
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let mut runtime = acq::SourceRuntime::new(guard.root());
            for key in ["prepared", "stored", "streaming"] {
                acq::apply(
                    &mut c,
                    &mut runtime,
                    acq::AcquisitionOperation::Admit {
                        principal: scope.principal,
                        library: scope.library,
                        operator_permits: true,
                        key: acq::AcquisitionKey::parse(key).unwrap(),
                        request: acq::HttpAcquisitionRequest::new(
                            acq::SourceUri::from_owned(
                                "https://fixture.invalid/historical-v8?token=synthetic".into(),
                            )
                            .unwrap(),
                            100,
                            3,
                        )
                        .unwrap(),
                        max_pending: NonZeroU32::new(8).unwrap(),
                    },
                )
                .await
                .unwrap();
            }
            // Valid v8 SQL fixture metadata, not a claim of physical file verification.
            sqlx::raw_sql("UPDATE acquisition_jobs SET phase=1,attempts=1;
                INSERT INTO acquisition_attempts SELECT id,1,X'11111111111111111111111111111111',1,600,100 FROM acquisition_jobs;
                INSERT INTO storage_roots VALUES(1,'native-local',X'12121212121212121212121212121212',1);
                INSERT INTO acquisition_stages SELECT CASE id WHEN 1 THEN X'22222222222222222222222222222222' WHEN 2 THEN X'33333333333333333333333333333333' ELSE X'44444444444444444444444444444444' END,id,(SELECT execution_incarnation FROM acquisition_state),1,X'11111111111111111111111111111111',1,0,NULL,NULL FROM acquisition_jobs;
                UPDATE acquisition_stages SET phase=1,sha256=X'5555555555555555555555555555555555555555555555555555555555555555',byte_length=8 WHERE job_id IN(1,2);
                INSERT INTO content_blobs VALUES(1,X'5555555555555555555555555555555555555555555555555555555555555555',8);
                INSERT INTO content_locations VALUES(1,1,1);
                INSERT INTO assets VALUES(1,1,1,1,1);
                INSERT INTO acquisition_results VALUES(2,X'33333333333333333333333333333333',1);
                UPDATE acquisition_stages SET phase=2 WHERE job_id=2;
                DELETE FROM acquisition_attempts WHERE job_id=2;
                UPDATE acquisition_jobs SET phase=4 WHERE id=2;")
                .execute(&mut c).await.unwrap();
            let before = snapshot(&mut c).await;
            c.close().await.unwrap();
            before
        });
        drop(guard);
        let key = Zeroizing::new(std::fs::read(root.path().join("acquisition.key")).unwrap());
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert!(
            std::fs::read(root.path().join("acquisition.key"))
                .unwrap()
                .as_slice()
                == key.as_slice()
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            assert_eq!(snapshot(&mut c).await, before);
            let accounting:(i64,i64,i64,i64)=sqlx::query_as("SELECT active_attempts,reserved_bytes,retained_bytes,(SELECT count(*) FROM native_stopped_attempts) FROM acquisition_state").fetch_one(&mut c).await.unwrap();
            assert_eq!(accounting, (2, 200, 0, 0));
            c.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            prepare_with(root.path(), history),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(9)))
        ));
    }

    #[test]
    fn v9_cleanup_upgrade_preserves_retired_receipts_source_material_and_history() {
        use crate::persistence::{acquisitions as acq, local_authority as authority};
        use std::num::NonZeroU32;
        use taviolo_core::security::Action;
        let root = tempfile::tempdir().unwrap();
        let history = embedded()[..9].to_vec();
        assert_eq!(
            prepare_with(root.path(), history.clone())
                .unwrap()
                .schema_version,
            9
        );
        async fn snapshot(c: &mut SqliteConnection) -> Vec<Option<String>> {
            let mut values = Vec::new();
            for q in [
                "SELECT group_concat(id||':'||hex(material_id)||':'||hex(execution_incarnation)||':'||hex(key_check)||':'||pending_jobs||':'||active_attempts||':'||reserved_bytes||':'||retained_bytes) FROM acquisition_state",
                "SELECT group_concat(id||':'||request_key||':'||attempts||':'||phase) FROM acquisition_jobs",
                "SELECT group_concat(job_id||':'||hex(ciphertext)) FROM acquisition_inputs",
                "SELECT group_concat(hex(id)||':'||job_id||':'||hex(incarnation)||':'||generation||':'||hex(owner)||':'||storage_id||':'||phase) FROM acquisition_stages",
                "SELECT group_concat(job_id||':'||generation||':'||hex(incarnation)||':'||hex(owner)||':'||storage_id||':'||hex(stage_id)||':'||reservation_bytes||':'||disposition||':'||retry_at||':'||result_phase||':'||observed_at) FROM native_stopped_attempts",
                "SELECT group_concat(id||':'||hex(identity)) FROM storage_roots",
                "SELECT group_concat(v) FROM (SELECT version||':'||hex(checksum)||':'||success v FROM _sqlx_migrations WHERE version<=9 ORDER BY version)",
            ] {
                values.push(sqlx::query_scalar(q).fetch_one(&mut *c).await.unwrap());
            }
            values
        }
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let before = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut c,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("v9-cleanup").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!()
            };
            authority::apply(
                &mut c,
                authority::AuthorityOperation::grant(
                    scope.principal,
                    scope.library,
                    Action::CreateJob,
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let mut runtime = acq::SourceRuntime::new(guard.root());
            acq::apply(
                &mut c,
                &mut runtime,
                acq::AcquisitionOperation::Admit {
                    principal: scope.principal,
                    library: scope.library,
                    operator_permits: true,
                    key: acq::AcquisitionKey::parse("archived").unwrap(),
                    request: acq::HttpAcquisitionRequest::new(
                        acq::SourceUri::from_owned("https://fixture.invalid/v9".into()).unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    max_pending: NonZeroU32::new(8).unwrap(),
                },
            )
            .await
            .unwrap();
            sqlx::raw_sql("UPDATE acquisition_jobs SET phase=1,attempts=1;
                INSERT INTO acquisition_attempts SELECT id,1,X'11111111111111111111111111111111',1,600,100 FROM acquisition_jobs;
                INSERT INTO storage_roots VALUES(1,'native-local',X'12121212121212121212121212121212',1);
                INSERT INTO acquisition_stages SELECT X'22222222222222222222222222222222',id,(SELECT execution_incarnation FROM acquisition_state),1,X'11111111111111111111111111111111',1,0,NULL,NULL FROM acquisition_jobs;
                INSERT INTO native_stopped_attempts SELECT job_id,generation,incarnation,owner,storage_id,id,100,0,0,6,1 FROM acquisition_stages;
                DELETE FROM acquisition_attempts; UPDATE acquisition_jobs SET phase=6;") .execute(&mut c).await.unwrap();
            let values = snapshot(&mut c).await;
            c.close().await.unwrap();
            values
        });
        drop(guard);
        let key =
            zeroize::Zeroizing::new(std::fs::read(root.path().join("acquisition.key")).unwrap());
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert!(
            std::fs::read(root.path().join("acquisition.key"))
                .unwrap()
                .as_slice()
                == key.as_slice()
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            assert_eq!(snapshot(&mut c).await, before);
            let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM native_cleanup_intents),(SELECT count(*) FROM native_cleanup_confirmations)").fetch_one(&mut c).await.unwrap();
            assert_eq!(counts, (0, 0));
            c.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            prepare_with(root.path(), history),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(10)))
        ));
    }

    #[test]
    fn queue_index_upgrade_preserves_prior_native_content_and_rolls_back_failed_ddl() {
        let root = tempfile::tempdir().unwrap();
        let fixture = native_v10_fixture(root.path());
        let prior = embedded()[..11].to_vec();
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            11
        );
        async fn observation(root: &std::path::Path) -> serde_json::Value {
            let authority = StateAuthority::try_acquire(root).unwrap();
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let records = v10_records(&mut connection).await;
            let ledger: Vec<(i64,String,String,bool,String,i64)> = sqlx::query_as(
                "SELECT version,description,CAST(installed_on AS TEXT),success,hex(checksum),execution_time FROM _sqlx_migrations WHERE version<=11 ORDER BY version")
                .fetch_all(&mut connection).await.unwrap();
            let schema: Vec<(String,String,String)> = sqlx::query_as(
                "SELECT type,name,sql FROM sqlite_schema WHERE sql IS NOT NULL AND name<>'acquisition_jobs_scope_id' ORDER BY type,name")
                .fetch_all(&mut connection).await.unwrap();
            connection.close().await.unwrap();
            serde_json::json!({"records":records,"ledger":ledger,"schema":schema})
        }
        let before = block_on(observation(root.path()));
        let mut failing = prior.clone();
        failing.push(migration(12,
            "CREATE INDEX acquisition_jobs_scope_id ON acquisition_jobs(principal_id,library_id,id);
             INSERT INTO missing_queue_upgrade_fixture VALUES(1);"));
        assert!(matches!(
            prepare_with(root.path(), failing),
            Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
                _,
                12
            )))
        ));
        assert_eq!(block_on(observation(root.path())), before);
        // The failed index and ledger append must both be absent, so retrying
        // the actual migration can create the same index and succeed.
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            11
        );
        assert_eq!(
            prepare_with(root.path(), embedded()[..12].to_vec())
                .unwrap()
                .schema_version,
            12
        );
        assert_eq!(block_on(observation(root.path())), before);
        assert_eq!(
            prepare_with(root.path(), embedded()[..12].to_vec())
                .unwrap()
                .schema_version,
            12
        );
        assert_eq!(block_on(observation(root.path())), before);
        assert!(matches!(
            prepare_with(root.path(), prior),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(12)))
        ));
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
        assert_eq!(block_on(observation(root.path())), before);
    }

    #[test]
    fn v12_profiles_upgrade_atomically_without_rewriting_native_history_or_legacy_payloads() {
        use crate::persistence::{local_authority as authority, local_profiles as profiles};
        let root = tempfile::tempdir().unwrap();
        let fixture = native_v10_fixture(root.path());
        let prior = embedded()[..12].to_vec();
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            12
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let (library, before) = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            let mut libraries = Vec::new();
            for name in ["inheritance-a", "inheritance-b"] {
                let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                    &mut c,
                    authority::AuthorityOperation::Provision(
                        authority::ProvisioningKey::parse(name).unwrap(),
                    ),
                )
                .await
                .unwrap() else {
                    panic!()
                };
                libraries.push(scope.library);
            }
            for (library, key, revision, value) in [
                (libraries[0], "parent", 1, 5),
                (libraries[0], "parent", 2, 7),
                (libraries[0], "child", 1, 3),
                (libraries[1], "parent", 1, 9),
            ] {
                sqlx::query("INSERT INTO local_profile_revisions VALUES(?,?,?,1,?)")
                    .bind(library.0 as i64)
                    .bind(key)
                    .bind(revision)
                    .bind(value)
                    .execute(&mut c)
                    .await
                    .unwrap();
            }
            let before = profile_upgrade_records(&mut c).await;
            c.close().await.unwrap();
            (libraries[0], before)
        });
        drop(guard);
        let mut failing = prior.clone();
        failing.push(migration(
            13,
            concat!(
                include_str!("../../migrations/0013_profile_inheritance.sql"),
                "\nINSERT INTO absent_profile_migration_fixture VALUES(1);"
            ),
        ));
        assert!(matches!(
            prepare_with(root.path(), failing),
            Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
                _,
                13
            )))
        ));
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            12
        );
        let observe = || {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let records = profile_upgrade_records(&mut c).await;
                c.close().await.unwrap();
                records
            })
        };
        assert_eq!(observe(), before);
        assert_eq!(
            prepare_with(root.path(), embedded()[..13].to_vec())
                .unwrap()
                .schema_version,
            13
        );
        assert_eq!(observe(), before);
        assert_eq!(
            prepare_with(root.path(), embedded()[..13].to_vec())
                .unwrap()
                .schema_version,
            13
        );
        assert_eq!(observe(), before);
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let headers:Vec<(i64,String,i64,i64)>=sqlx::query_as("SELECT library_id,profile_key,revision,schema_version FROM profile_revision_headers ORDER BY library_id,profile_key,revision").fetch_all(&mut c).await.unwrap();
            let expected: Vec<_> = before["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| serde_json::json!([row[0], row[1], row[2], row[3]]))
                .collect();
            assert_eq!(
                serde_json::to_value(headers).unwrap(),
                serde_json::Value::Array(expected)
            );
            c.close().await.unwrap();
        });
        drop(guard);
        assert!(matches!(
            prepare_with(root.path(), prior),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(13)))
        ));
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
        // Public consumers require the current manifest after the historical13 proof.
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        let child = profiles::ProfileKey::parse("child").unwrap();
        let input = profiles::BehaviorProfileInput {
            parallelism: None,
            parent: Some(profiles::ProfileParent {
                key: profiles::ProfileKey::parse("parent").unwrap(),
                revision: 1,
            }),
        };
        let saved =
            profiles::revise_behavior_profile(root.path(), library, &child, 1, &input).unwrap();
        assert_eq!(saved.revision, 2);
        assert_eq!(
            profiles::revise_local_profile(root.path(), library, &child, 0, 3)
                .unwrap()
                .revision,
            1
        );
        let explained = profiles::explain_behavior_profile(
            root.path(),
            library,
            &child,
            2,
            profiles::ProfileResolutionContext {
                default_parallelism: 1,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
        )
        .unwrap();
        assert_eq!(explained.effective_parallelism.get(), 5);
        assert_eq!(explained.lineage.len(), 2);
    }

    #[test]
    fn v13_cycles_upgrade_atomically_preserves_all_prior_rows_files_and_profile_consumers() {
        use crate::persistence::acquisitions::{
            AcquisitionKey, DiscoveryCycleKey, DiscoveryHttpItem, DiscoveryItemKey,
            HttpAcquisitionRequest, SourceUri,
        };
        use crate::persistence::store::StoreOwner;
        use crate::persistence::{local_authority as authority, local_profiles as profiles};
        use std::num::{NonZeroU16, NonZeroU32};
        let root = tempfile::tempdir().unwrap();
        let fixture = native_v10_fixture(root.path());
        let prior = embedded()[..13].to_vec();
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            13
        );
        let parent = profiles::ProfileKey::parse("cycle-parent").unwrap();
        let child = profiles::ProfileKey::parse("cycle-child").unwrap();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let (scope, tables, before) = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut c,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("cycle-migration").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!("scope fixture")
            };
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise(scope.library, &parent, 0, 5).unwrap(),
            )
            .await
            .unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise_behavior(
                    scope.library,
                    &child,
                    0,
                    &profiles::BehaviorProfileInput {
                        parallelism: None,
                        parent: Some(profiles::ProfileParent {
                            key: parent.clone(),
                            revision: 1,
                        }),
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let tables:Vec<String>=sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name").fetch_all(&mut c).await.unwrap();
            assert!(tables.len() < 64);
            let before = prior_cycle_upgrade_rows(&mut c, &tables).await;
            c.close().await.unwrap();
            (scope, tables, before)
        });
        drop(guard);
        let mut failing = prior.clone();
        failing.push(migration(
            14,
            concat!(
                include_str!("../../migrations/0014_discovery_cycles.sql"),
                "\nINSERT INTO absent_cycle_migration_fixture VALUES(1);"
            ),
        ));
        assert!(matches!(
            prepare_with(root.path(), failing),
            Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
                _,
                14
            )))
        ));
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            13
        );
        let observe = || {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let rows = prior_cycle_upgrade_rows(&mut c, &tables).await;
                c.close().await.unwrap();
                rows
            })
        };
        assert_eq!(observe(), before);
        {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                assert_eq!(
                    sqlx::query_scalar::<_, i64>(
                        "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'discovery_*'"
                    )
                    .fetch_one(&mut c)
                    .await
                    .unwrap(),
                    0
                );
                c.close().await.unwrap();
            });
        }
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert!(matches!(
            prepare_with(root.path(), prior),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(14)))
        ));
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
        assert_eq!(
            profiles::explain_local_profile(root.path(), scope.library, &parent, 1, None, 8)
                .unwrap()
                .effective_parallelism
                .get(),
            5
        );
        assert_eq!(
            profiles::explain_behavior_profile(
                root.path(),
                scope.library,
                &child,
                1,
                profiles::ProfileResolutionContext {
                    default_parallelism: 1,
                    group_parallelism: None,
                    operation_parallelism: None,
                    operator_ceiling: 8
                }
            )
            .unwrap()
            .effective_parallelism
            .get(),
            5
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            c.grant_local_action(
                scope.principal,
                scope.library,
                taviolo_core::security::Action::CreateJob,
            )
            .await
            .unwrap();
            let cycle = c
                .open_discovery_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoveryCycleKey::parse("upgraded-cycle").unwrap(),
                    NonZeroU32::MIN,
                )
                .await
                .unwrap()
                .cycle
                .id;
            let result = c
                .admit_discovery_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoveryHttpItem {
                        cycle,
                        item_key: DiscoveryItemKey::parse("upgraded-item").unwrap(),
                        request_key: AcquisitionKey::parse("upgraded-cycle-request").unwrap(),
                        request: HttpAcquisitionRequest::new(
                            SourceUri::from_owned(
                                "https://fixture.invalid/migration-cycle".to_owned(),
                            )
                            .unwrap(),
                            100,
                            2,
                        )
                        .unwrap(),
                    },
                    NonZeroU32::new(32).unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(result.cycle.admitted, 1);
            assert_eq!(result.ordinal.get(), 1);
            owner.shutdown().await.unwrap();
        });
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
    }

    // Owned synthetic migration fixture only, never a public generic SQL API.
    async fn prior_cycle_upgrade_rows(
        c: &mut SqliteConnection,
        tables: &[String],
    ) -> Vec<(String, Vec<String>)> {
        let mut result = Vec::new();
        for table in tables {
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                    .bind(table)
                    .fetch_all(&mut *c)
                    .await
                    .unwrap();
            assert!(!columns.is_empty() && columns.len() < 64);
            let values = columns
                .iter()
                .map(|name| format!("quote(\"{}\")", name.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join("||'|'||");
            let predicate = if table == "_sqlx_migrations" {
                "WHERE version<=13"
            } else {
                ""
            };
            let query = format!(
                "SELECT {values} FROM \"{}\" {predicate} ORDER BY 1",
                table.replace('"', "\"\"")
            );
            let mut builder = sqlx::QueryBuilder::<sqlx::Sqlite>::new(query);
            let rows: Vec<String> = builder
                .build_query_scalar()
                .fetch_all(&mut *c)
                .await
                .unwrap();
            assert!(rows.len() < 256);
            result.push((table.clone(), rows));
        }
        let sequences: Vec<(String, i64)> = sqlx::query_as(
            "SELECT name,seq FROM sqlite_sequence WHERE name<>'discovery_cycles' ORDER BY name",
        )
        .fetch_all(c)
        .await
        .unwrap();
        result.push((
            "prior-sequences".to_owned(),
            sequences
                .into_iter()
                .map(|(name, seq)| format!("{name}:{seq}"))
                .collect(),
        ));
        result
    }

    async fn profile_upgrade_records(c: &mut SqliteConnection) -> serde_json::Value {
        let native = v10_records(c).await;
        let profiles:Vec<(i64,String,i64,i64,i64)>=sqlx::query_as("SELECT library_id,profile_key,revision,schema_version,parallelism FROM local_profile_revisions ORDER BY library_id,profile_key,revision").fetch_all(&mut *c).await.unwrap();
        let ledger:Vec<(i64,String,String,bool,String,i64)>=sqlx::query_as("SELECT version,description,CAST(installed_on AS TEXT),success,hex(checksum),execution_time FROM _sqlx_migrations WHERE version<=12 ORDER BY version").fetch_all(&mut *c).await.unwrap();
        serde_json::json!({"native":native,"profiles":profiles,"ledger":ledger})
    }

    #[test]
    fn invalid_manifest_is_refused_before_open() {
        let mut no_tx = migration(1, "SELECT 1;");
        no_tx.no_tx = true;
        let mut down = migration(1, "SELECT 1;");
        down.migration_type = MigrationType::ReversibleDown;
        for history in [
            vec![],
            vec![migration(0, "SELECT 1;")],
            vec![migration(-1, "SELECT 1;")],
            vec![migration(1, "SELECT 1;"), migration(1, "SELECT 2;")],
            vec![migration(2, "SELECT 2;"), migration(1, "SELECT 1;")],
            vec![no_tx],
            vec![down],
            vec![migration(1, "-- no-transaction\nSELECT 1;")],
        ] {
            let root = tempfile::tempdir().unwrap();
            assert!(matches!(
                prepare_with(root.path(), history),
                Err(DatabaseError::Integrity)
            ));
            assert!(!root.path().join("state.sqlite3").exists());
            let _next = StateAuthority::try_acquire(root.path()).unwrap();
        }
    }

    #[test]
    fn changed_embedded_checksum_is_refused_before_writes() {
        let root = tempfile::tempdir().unwrap();
        prepare_database(root.path()).unwrap();
        let mut changed = embedded();
        changed[0] = migration(1, "SELECT 1;");
        assert!(matches!(
            prepare_with(root.path(), changed),
            Err(DatabaseError::Migration(MigrateError::VersionMismatch(1)))
        ));
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
    }

    #[test]
    fn missing_applied_prefix_is_refused_without_reapplying_it() {
        let root = tempfile::tempdir().unwrap();
        let mut history = embedded();
        history.push(migration(
            49,
            "CREATE TABLE fixture(id INTEGER PRIMARY KEY);",
        ));
        prepare_with(root.path(), history.clone()).unwrap();
        let authority = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .connect()
                .await
                .unwrap();
            sqlx::query("DELETE FROM _sqlx_migrations WHERE version=1")
                .execute(&mut connection)
                .await
                .unwrap();
            connection.close().await.unwrap();
        });
        drop(authority);
        assert!(matches!(
            prepare_with(root.path(), history),
            Err(DatabaseError::Integrity)
        ));
        let next = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(next.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let versions: Vec<i64> =
                sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
                    .fetch_all(&mut connection)
                    .await
                    .unwrap();
            assert_eq!(
                versions,
                [
                    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
                    24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43,
                    44, 45, 46, 47, 48, 49
                ]
            );
            connection.close().await.unwrap();
        });
    }

    #[test]
    fn failed_next_migration_rolls_back_and_corrected_fixture_recovers() {
        let root = tempfile::tempdir().unwrap();
        let mut failing = embedded();
        failing.push(migration(
            49,
            "CREATE TABLE fixture(id INTEGER PRIMARY KEY);
             INSERT INTO fixture VALUES (1);
             INSERT INTO absent_fixture VALUES (1);",
        ));
        assert!(matches!(
            prepare_with(root.path(), failing),
            Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
                _,
                49
            )))
        ));
        let authority = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let rows: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM _sqlx_migrations WHERE version IN (1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48) AND success=1",
            )
            .fetch_one(&mut connection)
            .await
            .unwrap();
            assert_eq!(rows, 48);
            let partial: i64 =
                sqlx::query_scalar("SELECT count(*) FROM sqlite_schema WHERE name='fixture'")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
            assert_eq!(partial, 0);
            connection.close().await.unwrap();
        });
        drop(authority);
        let mut corrected = embedded();
        corrected.push(migration(
            49,
            "CREATE TABLE fixture(id INTEGER PRIMARY KEY); INSERT INTO fixture VALUES (1);",
        ));
        assert_eq!(
            prepare_with(root.path(), corrected).unwrap().schema_version,
            49
        );
        assert!(matches!(
            prepare_database(root.path()),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(49)))
        ));
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }
    #[test]
    fn v14_interval_upgrade_preserves_all_prior_rows_files_sequences_and_consumers() {
        use crate::persistence::acquisitions::{
            IntervalCatchUp, IntervalPolicy, IntervalScheduleKey,
        };
        use crate::persistence::store::StoreOwner;
        use crate::persistence::{local_authority as authority, local_profiles as profiles};
        use std::num::{NonZeroU16, NonZeroU32};
        let root = tempfile::tempdir().unwrap();
        let fixture = native_v10_fixture(root.path());
        let prior = embedded()[..14].to_vec();
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            14
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let (scope, tables, before) = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut c,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("interval-migration").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!("owned scope fixture")
            };
            let parent = profiles::ProfileKey::parse("interval-parent").unwrap();
            let child = profiles::ProfileKey::parse("interval-child").unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise(scope.library, &parent, 0, 5).unwrap(),
            )
            .await
            .unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise_behavior(
                    scope.library,
                    &child,
                    0,
                    &profiles::BehaviorProfileInput {
                        parallelism: None,
                        parent: Some(profiles::ProfileParent {
                            key: parent,
                            revision: 1,
                        }),
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            sqlx::raw_sql("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) SELECT principal_id,library_id,'prior-interval-cycle',4,100 FROM acquisition_jobs WHERE id=1; INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) SELECT id,'prior-item',1,1 FROM discovery_cycles WHERE cycle_key='prior-interval-cycle'; UPDATE discovery_cycles SET closed=1 WHERE cycle_key='prior-interval-cycle';")
                .execute(&mut c).await.unwrap();
            let cycle: (i64,i64) = sqlx::query_as("SELECT admitted,closed FROM discovery_cycles WHERE cycle_key='prior-interval-cycle'").fetch_one(&mut c).await.unwrap();
            assert_eq!(cycle, (1, 1));
            let tables: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name").fetch_all(&mut c).await.unwrap();
            assert!(tables.len() < 64 && tables.iter().any(|name| name == "discovery_cycle_items"));
            let rows = prior_interval_upgrade_rows(&mut c, &tables).await;
            c.close().await.unwrap();
            (scope, tables, rows)
        });
        drop(guard);
        let observe = || {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let rows = prior_interval_upgrade_rows(&mut c, &tables).await;
                c.close().await.unwrap();
                rows
            })
        };
        let mut failing = prior.clone();
        failing.push(migration(
            15,
            concat!(
                include_str!("../../migrations/0015_interval_occurrences.sql"),
                "\nINSERT INTO absent_interval_migration_fixture VALUES(1);"
            ),
        ));
        assert!(matches!(
            prepare_with(root.path(), failing),
            Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
                _,
                15
            )))
        ));
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            14
        );
        assert_eq!(observe(), before);
        {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let objects: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'interval_*'",
                )
                .fetch_one(&mut c)
                .await
                .unwrap();
                assert_eq!(objects, 0);
                c.close().await.unwrap();
            });
        }
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert!(matches!(
            prepare_with(root.path(), prior),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(15)))
        ));
        let explained = profiles::explain_behavior_profile(
            root.path(),
            scope.library,
            &profiles::ProfileKey::parse("interval-child").unwrap(),
            1,
            profiles::ProfileResolutionContext {
                default_parallelism: 1,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
        )
        .unwrap();
        assert_eq!(explained.effective_parallelism.get(), 5);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            c.grant_local_action(
                scope.principal,
                scope.library,
                taviolo_core::security::Action::CreateJob,
            )
            .await
            .unwrap();
            let saved = c
                .revise_interval_schedule(
                    scope.principal,
                    scope.library,
                    true,
                    &IntervalScheduleKey::parse("upgraded-interval").unwrap(),
                    0,
                    IntervalPolicy::new(
                        100,
                        NonZeroU32::new(10).unwrap(),
                        IntervalCatchUp::All,
                        NonZeroU32::new(4).unwrap(),
                    )
                    .unwrap(),
                )
                .await
                .unwrap();
            let first = c
                .plan_next_interval_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    saved.schedule.reference,
                    None,
                    135,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                (
                    first.occurrence.tick,
                    first.occurrence.scheduled_for,
                    first.cycle.item_limit.get()
                ),
                (0, 100, 4)
            );
            assert_eq!(
                (first.cycle.principal, first.cycle.library),
                (scope.principal, scope.library)
            );
            owner.shutdown().await.unwrap();
        });
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
    }

    async fn prior_interval_upgrade_rows(
        c: &mut SqliteConnection,
        tables: &[String],
    ) -> Vec<(String, Vec<String>)> {
        let mut result = Vec::new();
        for table in tables {
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                    .bind(table)
                    .fetch_all(&mut *c)
                    .await
                    .unwrap();
            assert!(!columns.is_empty());
            let values = columns
                .iter()
                .map(|name| format!("quote(\"{}\")", name.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join("||'|'||");
            let filter = if table == "_sqlx_migrations" {
                "WHERE version<=14"
            } else {
                ""
            };
            let query = format!(
                "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
                table.replace('"', "\"\"")
            );
            let rows: Vec<String> = sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                .build_query_scalar()
                .fetch_all(&mut *c)
                .await
                .unwrap();
            assert!(rows.len() < 256);
            result.push((table.clone(), rows));
        }
        let sequences: Vec<(String, i64)> = sqlx::query_as(
            "SELECT name,seq FROM sqlite_sequence WHERE name<>'interval_schedules' ORDER BY name",
        )
        .fetch_all(c)
        .await
        .unwrap();
        result.push((
            "prior-sequences".to_owned(),
            sequences
                .into_iter()
                .map(|(name, seq)| format!("{name}:{seq}"))
                .collect(),
        ));
        result
    }
    #[test]
    fn v15_source_upgrade_preserves_native_profile_cycle_interval_rows_files_and_sequences() {
        use crate::persistence::acquisitions::{
            DiscoverySourceAliasInput, DiscoverySourceAliasKey, DiscoverySourceIdentifier,
            DiscoverySourceNamespace, IntervalScheduleId, IntervalScheduleRef,
        };
        use crate::persistence::store::StoreOwner;
        use crate::persistence::{local_authority as authority, local_profiles as profiles};
        use std::num::{NonZeroU16, NonZeroU64};
        use taviolo_core::security::{Action, LibraryId, PrincipalId};
        let root = tempfile::tempdir().unwrap();
        let fixture = native_v10_fixture(root.path());
        let prior = embedded()[..15].to_vec();
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            15
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let (scope, interval_scope, tables, before) = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut c,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("source-upgrade").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!("owned source scope fixture")
            };
            let parent = profiles::ProfileKey::parse("source-parent").unwrap();
            let child = profiles::ProfileKey::parse("source-child").unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise(scope.library, &parent, 0, 5).unwrap(),
            )
            .await
            .unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise_behavior(
                    scope.library,
                    &child,
                    0,
                    &profiles::BehaviorProfileInput {
                        parallelism: None,
                        parent: Some(profiles::ProfileParent {
                            key: parent,
                            revision: 1,
                        }),
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            sqlx::raw_sql("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) SELECT principal_id,library_id,'prior-source-cycle',4,100 FROM acquisition_jobs WHERE id=1; INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) SELECT id,'prior-source-item',1,1 FROM discovery_cycles WHERE cycle_key='prior-source-cycle'; UPDATE discovery_cycles SET closed=1 WHERE cycle_key='prior-source-cycle'; INSERT INTO interval_schedules(principal_id,library_id,schedule_key) SELECT principal_id,library_id,'prior-source-interval' FROM acquisition_jobs WHERE id=1; INSERT INTO interval_schedule_revisions(schedule_id,revision,anchor,seconds,catch_up,item_limit) SELECT id,1,100,10,0,4 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) SELECT principal_id,library_id,'sc.'||id||'.1.0',4,100 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO interval_occurrences(schedule_id,revision,tick,previous_tick,observed_at,scheduled_for,skipped_due,cycle_id) SELECT h.id,1,0,-1,135,100,0,c.id FROM interval_schedules h JOIN discovery_cycles c ON c.cycle_key='sc.'||h.id||'.1.0' AND c.principal_id=h.principal_id AND c.library_id=h.library_id WHERE h.schedule_key='prior-source-interval';")
                .execute(&mut c).await.unwrap();
            let interval_scope:(i64,i64,i64)=sqlx::query_as("SELECT principal_id,library_id,id FROM interval_schedules WHERE schedule_key='prior-source-interval'").fetch_one(&mut c).await.unwrap();
            let last: i64 = sqlx::query_scalar(
                "SELECT last_tick FROM interval_positions WHERE schedule_id=? AND revision=1",
            )
            .bind(interval_scope.2)
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert_eq!(last, 0);
            let tables:Vec<String>=sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name").fetch_all(&mut c).await.unwrap();
            assert!(tables.len() < 64);
            let before = prior_source_upgrade_rows(&mut c, &tables).await;
            c.close().await.unwrap();
            (scope, interval_scope, tables, before)
        });
        drop(guard);
        let observe = || {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let rows = prior_source_upgrade_rows(&mut c, &tables).await;
                c.close().await.unwrap();
                rows
            })
        };
        let mut failing = prior.clone();
        failing.push(migration(
            16,
            concat!(
                include_str!("../../migrations/0016_discovery_source_identities.sql"),
                "\nINSERT INTO absent_source_upgrade_fixture VALUES(1);"
            ),
        ));
        assert!(matches!(
            prepare_with(root.path(), failing),
            Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
                _,
                16
            )))
        ));
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            15
        );
        assert_eq!(observe(), before);
        {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let objects:i64=sqlx::query_scalar("SELECT count(*) FROM sqlite_schema WHERE name GLOB 'discovery_source*' OR name GLOB 'discovery_alias*'").fetch_one(&mut c).await.unwrap();
                assert_eq!(objects, 0);
                c.close().await.unwrap();
            });
        }
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert!(matches!(
            prepare_with(root.path(), prior),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(16)))
        ));
        let explained = profiles::explain_behavior_profile(
            root.path(),
            scope.library,
            &profiles::ProfileKey::parse("source-child").unwrap(),
            1,
            profiles::ProfileResolutionContext {
                default_parallelism: 1,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
        )
        .unwrap();
        assert_eq!(explained.effective_parallelism.get(), 5);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let p = PrincipalId(interval_scope.0 as u128);
            let l = LibraryId(interval_scope.1 as u128);
            c.grant_local_action(p, l, Action::CreateJob).await.unwrap();
            let reference = IntervalScheduleRef {
                schedule: IntervalScheduleId::from_u64(interval_scope.2 as u64).unwrap(),
                revision: NonZeroU64::MIN,
            };
            let original = c
                .plan_next_interval_cycle(p, l, true, reference, None, 135)
                .await
                .unwrap()
                .unwrap();
            assert!(original.replayed);
            assert_eq!(
                (original.occurrence.tick, original.occurrence.scheduled_for),
                (0, 100)
            );
            let namespace = DiscoverySourceNamespace::parse("upgraded-account").unwrap();
            let source = c
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &namespace,
                    &DiscoverySourceIdentifier::parse("creator-42").unwrap(),
                )
                .await
                .unwrap()
                .source;
            let alias = DiscoverySourceAliasKey::parse("@upgraded-creator").unwrap();
            let saved = c
                .revise_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoverySourceAliasInput {
                        namespace: namespace.clone(),
                        alias: alias.clone(),
                        expected_revision: 0,
                        target: Some(source.id),
                        observed_at: 200,
                    },
                )
                .await
                .unwrap();
            assert_eq!(saved.alias.target, Some(source.id));
            assert_eq!(
                c.resolve_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    &namespace,
                    &alias
                )
                .await
                .unwrap(),
                Some(saved.alias)
            );
            owner.shutdown().await.unwrap();
        });
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
    }
    async fn prior_source_upgrade_rows(
        c: &mut SqliteConnection,
        tables: &[String],
    ) -> Vec<(String, Vec<String>)> {
        let mut result = Vec::new();
        for table in tables {
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                    .bind(table)
                    .fetch_all(&mut *c)
                    .await
                    .unwrap();
            assert!(!columns.is_empty());
            let values = columns
                .iter()
                .map(|n| format!("quote(\"{}\")", n.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join("||'|'||");
            let filter = if table == "_sqlx_migrations" {
                "WHERE version<=15"
            } else {
                ""
            };
            let query = format!(
                "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
                table.replace('"', "\"\"")
            );
            let rows: Vec<String> = sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                .build_query_scalar()
                .fetch_all(&mut *c)
                .await
                .unwrap();
            assert!(rows.len() < 256);
            result.push((table.clone(), rows));
        }
        let sequences:Vec<(String,i64)>=sqlx::query_as("SELECT name,seq FROM sqlite_sequence WHERE name NOT IN('discovery_sources','discovery_source_aliases') ORDER BY name").fetch_all(c).await.unwrap();
        result.push((
            "prior-sequences".to_owned(),
            sequences
                .into_iter()
                .map(|(name, seq)| format!("{name}:{seq}"))
                .collect(),
        ));
        result
    }
    #[test]
    fn v16_cycle_source_upgrade_preserves_all_prior_native_rows_files_sequences_and_alias_history()
    {
        use crate::persistence::acquisitions::{
            DiscoveryCycleSourceInput, DiscoverySourceAliasId, DiscoverySourceAliasInput,
            DiscoverySourceAliasKey, DiscoverySourceAliasRef, DiscoverySourceIdentifier,
            DiscoverySourceNamespace, IntervalScheduleId, IntervalScheduleRef,
        };
        use crate::persistence::store::StoreOwner;
        use crate::persistence::{local_authority as authority, local_profiles as profiles};
        use std::num::{NonZeroU16, NonZeroU64};
        use taviolo_core::security::{Action, LibraryId, PrincipalId};
        let root = tempfile::tempdir().unwrap();
        let fixture = native_v10_fixture(root.path());
        let prior = embedded()[..16].to_vec();
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            16
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let (scope, interval_scope, tables, before) = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut c,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("source-upgrade").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!("owned source scope fixture")
            };
            let parent = profiles::ProfileKey::parse("source-parent").unwrap();
            let child = profiles::ProfileKey::parse("source-child").unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise(scope.library, &parent, 0, 5).unwrap(),
            )
            .await
            .unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise_behavior(
                    scope.library,
                    &child,
                    0,
                    &profiles::BehaviorProfileInput {
                        parallelism: None,
                        parent: Some(profiles::ProfileParent {
                            key: parent,
                            revision: 1,
                        }),
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            sqlx::raw_sql("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) SELECT principal_id,library_id,'prior-source-cycle',4,100 FROM acquisition_jobs WHERE id=1; INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) SELECT id,'prior-source-item',1,1 FROM discovery_cycles WHERE cycle_key='prior-source-cycle'; UPDATE discovery_cycles SET closed=1 WHERE cycle_key='prior-source-cycle'; INSERT INTO interval_schedules(principal_id,library_id,schedule_key) SELECT principal_id,library_id,'prior-source-interval' FROM acquisition_jobs WHERE id=1; INSERT INTO interval_schedule_revisions(schedule_id,revision,anchor,seconds,catch_up,item_limit) SELECT id,1,100,10,0,4 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) SELECT principal_id,library_id,'sc.'||id||'.1.0',4,100 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO interval_occurrences(schedule_id,revision,tick,previous_tick,observed_at,scheduled_for,skipped_due,cycle_id) SELECT h.id,1,0,-1,135,100,0,c.id FROM interval_schedules h JOIN discovery_cycles c ON c.cycle_key='sc.'||h.id||'.1.0' AND c.principal_id=h.principal_id AND c.library_id=h.library_id WHERE h.schedule_key='prior-source-interval';")
                .execute(&mut c).await.unwrap();
            let interval_scope:(i64,i64,i64)=sqlx::query_as("SELECT principal_id,library_id,id FROM interval_schedules WHERE schedule_key='prior-source-interval'").fetch_one(&mut c).await.unwrap();
            let last: i64 = sqlx::query_scalar(
                "SELECT last_tick FROM interval_positions WHERE schedule_id=? AND revision=1",
            )
            .bind(interval_scope.2)
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert_eq!(last, 0);
            sqlx::raw_sql("INSERT INTO discovery_sources(principal_id,library_id,namespace_key,identifier,created_at) SELECT principal_id,library_id,'prior-account','prior-A',100 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_sources(principal_id,library_id,namespace_key,identifier,created_at) SELECT principal_id,library_id,'prior-account','prior-B',100 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_source_aliases(principal_id,library_id,namespace_key,alias_key) SELECT principal_id,library_id,'prior-account','@prior-creator' FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,1,1,100); INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,2,2,200); INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,3,NULL,300);")
                .execute(&mut c).await.unwrap();
            let tables:Vec<String>=sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name").fetch_all(&mut c).await.unwrap();
            assert!(tables.len() < 64);
            let before = prior_cycle_source_upgrade_rows(&mut c, &tables).await;
            c.close().await.unwrap();
            (scope, interval_scope, tables, before)
        });
        drop(guard);
        let observe = || {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let rows = prior_cycle_source_upgrade_rows(&mut c, &tables).await;
                c.close().await.unwrap();
                rows
            })
        };
        let mut failing = prior.clone();
        failing.push(migration(
            17,
            concat!(
                include_str!("../../migrations/0017_discovery_cycle_sources.sql"),
                "\nINSERT INTO absent_cycle_binding_upgrade_fixture VALUES(1);"
            ),
        ));
        assert!(matches!(
            prepare_with(root.path(), failing),
            Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
                _,
                17
            )))
        ));
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            16
        );
        assert_eq!(observe(), before);
        {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let objects: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'discovery_cycle_source*'",
                )
                .fetch_one(&mut c)
                .await
                .unwrap();
                assert_eq!(objects, 0);
                c.close().await.unwrap();
            });
        }
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert!(matches!(
            prepare_with(root.path(), prior),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(17)))
        ));
        let explained = profiles::explain_behavior_profile(
            root.path(),
            scope.library,
            &profiles::ProfileKey::parse("source-child").unwrap(),
            1,
            profiles::ProfileResolutionContext {
                default_parallelism: 1,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
        )
        .unwrap();
        assert_eq!(explained.effective_parallelism.get(), 5);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let p = PrincipalId(interval_scope.0 as u128);
            let l = LibraryId(interval_scope.1 as u128);
            c.grant_local_action(p, l, Action::CreateJob).await.unwrap();
            let reference = IntervalScheduleRef {
                schedule: IntervalScheduleId::from_u64(interval_scope.2 as u64).unwrap(),
                revision: NonZeroU64::MIN,
            };
            let original = c
                .plan_next_interval_cycle(p, l, true, reference, None, 135)
                .await
                .unwrap()
                .unwrap();
            assert!(original.replayed);
            assert_eq!(
                (original.occurrence.tick, original.occurrence.scheduled_for),
                (0, 100)
            );
            let prior_namespace = DiscoverySourceNamespace::parse("prior-account").unwrap();
            let stable = c
                .find_discovery_source(
                    p,
                    l,
                    true,
                    &prior_namespace,
                    &DiscoverySourceIdentifier::parse("prior-A").unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(stable.id.get(), 1);
            let old_alias = DiscoverySourceAliasRef {
                alias: DiscoverySourceAliasId::from_u64(1).unwrap(),
                revision: NonZeroU64::MIN,
            };
            let historical = c
                .inspect_discovery_source_alias(p, l, true, old_alias)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(historical.target, Some(stable.id));
            assert!(!historical.current);
            let current = c
                .resolve_discovery_source_alias(
                    p,
                    l,
                    true,
                    &prior_namespace,
                    &DiscoverySourceAliasKey::parse("@prior-creator").unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(current.target, None);
            assert_eq!(current.reference.revision.get(), 3);
            let input = DiscoveryCycleSourceInput {
                cycle: original.cycle.id,
                source: stable.id,
                alias: Some(old_alias),
            };
            let bound = c
                .bind_discovery_cycle_source(p, l, true, input)
                .await
                .unwrap();
            assert!(!bound.replayed);
            assert_eq!(
                c.inspect_discovery_cycle_source(p, l, true, input.cycle)
                    .await
                    .unwrap(),
                Some(bound.binding)
            );
            let replay = c
                .bind_discovery_cycle_source(p, l, true, input)
                .await
                .unwrap();
            assert!(replay.replayed);
            assert_eq!(replay.binding, bound.binding);
            let interval = c
                .plan_next_interval_cycle(p, l, true, reference, None, 135)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(interval.cycle, original.cycle);
            assert_eq!(interval.occurrence, original.occurrence);
            let namespace = DiscoverySourceNamespace::parse("upgraded-account").unwrap();
            let source = c
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &namespace,
                    &DiscoverySourceIdentifier::parse("creator-42").unwrap(),
                )
                .await
                .unwrap()
                .source;
            let alias = DiscoverySourceAliasKey::parse("@upgraded-creator").unwrap();
            let saved = c
                .revise_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoverySourceAliasInput {
                        namespace: namespace.clone(),
                        alias: alias.clone(),
                        expected_revision: 0,
                        target: Some(source.id),
                        observed_at: 200,
                    },
                )
                .await
                .unwrap();
            assert_eq!(saved.alias.target, Some(source.id));
            assert_eq!(
                c.resolve_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    &namespace,
                    &alias
                )
                .await
                .unwrap(),
                Some(saved.alias)
            );
            owner.shutdown().await.unwrap();
        });
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
    }
    async fn prior_cycle_source_upgrade_rows(
        c: &mut SqliteConnection,
        tables: &[String],
    ) -> Vec<(String, Vec<String>)> {
        let mut result = Vec::new();
        for table in tables {
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                    .bind(table)
                    .fetch_all(&mut *c)
                    .await
                    .unwrap();
            assert!(!columns.is_empty());
            let values = columns
                .iter()
                .map(|n| format!("quote(\"{}\")", n.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join("||'|'||");
            let filter = if table == "_sqlx_migrations" {
                "WHERE version<=16"
            } else {
                ""
            };
            let query = format!(
                "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
                table.replace('"', "\"\"")
            );
            let rows: Vec<String> = sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                .build_query_scalar()
                .fetch_all(&mut *c)
                .await
                .unwrap();
            assert!(rows.len() < 256);
            result.push((table.clone(), rows));
        }
        let sequences: Vec<(String, i64)> =
            sqlx::query_as("SELECT name,seq FROM sqlite_sequence ORDER BY name")
                .fetch_all(c)
                .await
                .unwrap();
        result.push((
            "prior-sequences".to_owned(),
            sequences
                .into_iter()
                .map(|(name, seq)| format!("{name}:{seq}"))
                .collect(),
        ));
        result
    }
    #[test]
    fn v17_page_upgrade_preserves_all_prior_native_rows_files_sequences_and_pinned_source_history()
    {
        use crate::persistence::acquisitions::{
            DiscoveryCycleSourceInput, DiscoveryEligibility, DiscoveryItemKey, DiscoveryPageEnd,
            DiscoveryPageInput, DiscoveryPageItemInput, DiscoveryPageKey, DiscoverySourceAliasId,
            DiscoverySourceAliasInput, DiscoverySourceAliasKey, DiscoverySourceAliasRef,
            DiscoverySourceIdentifier, DiscoverySourceNamespace, IntervalScheduleId,
            IntervalScheduleRef,
        };
        use crate::persistence::store::StoreOwner;
        use crate::persistence::{local_authority as authority, local_profiles as profiles};
        use std::num::{NonZeroU16, NonZeroU64};
        use taviolo_core::security::{Action, LibraryId, PrincipalId};
        let root = tempfile::tempdir().unwrap();
        let fixture = native_v10_fixture(root.path());
        let prior = embedded()[..17].to_vec();
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            17
        );
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let (scope, interval_scope, tables, before) = block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            let authority::AuthorityOutcome::Provisioned(scope) = authority::apply(
                &mut c,
                authority::AuthorityOperation::Provision(
                    authority::ProvisioningKey::parse("source-upgrade").unwrap(),
                ),
            )
            .await
            .unwrap() else {
                panic!("owned source scope fixture")
            };
            let parent = profiles::ProfileKey::parse("source-parent").unwrap();
            let child = profiles::ProfileKey::parse("source-child").unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise(scope.library, &parent, 0, 5).unwrap(),
            )
            .await
            .unwrap();
            profiles::apply(
                &mut c,
                profiles::ProfileOperation::revise_behavior(
                    scope.library,
                    &child,
                    0,
                    &profiles::BehaviorProfileInput {
                        parallelism: None,
                        parent: Some(profiles::ProfileParent {
                            key: parent,
                            revision: 1,
                        }),
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            sqlx::raw_sql("INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) SELECT principal_id,library_id,'prior-source-cycle',4,100 FROM acquisition_jobs WHERE id=1; INSERT INTO discovery_cycle_items(cycle_id,item_key,ordinal,job_id) SELECT id,'prior-source-item',1,1 FROM discovery_cycles WHERE cycle_key='prior-source-cycle'; UPDATE discovery_cycles SET closed=1 WHERE cycle_key='prior-source-cycle'; INSERT INTO interval_schedules(principal_id,library_id,schedule_key) SELECT principal_id,library_id,'prior-source-interval' FROM acquisition_jobs WHERE id=1; INSERT INTO interval_schedule_revisions(schedule_id,revision,anchor,seconds,catch_up,item_limit) SELECT id,1,100,10,0,4 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_cycles(principal_id,library_id,cycle_key,item_limit,created_at) SELECT principal_id,library_id,'sc.'||id||'.1.0',4,100 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO interval_occurrences(schedule_id,revision,tick,previous_tick,observed_at,scheduled_for,skipped_due,cycle_id) SELECT h.id,1,0,-1,135,100,0,c.id FROM interval_schedules h JOIN discovery_cycles c ON c.cycle_key='sc.'||h.id||'.1.0' AND c.principal_id=h.principal_id AND c.library_id=h.library_id WHERE h.schedule_key='prior-source-interval';")
                .execute(&mut c).await.unwrap();
            let interval_scope:(i64,i64,i64)=sqlx::query_as("SELECT principal_id,library_id,id FROM interval_schedules WHERE schedule_key='prior-source-interval'").fetch_one(&mut c).await.unwrap();
            let last: i64 = sqlx::query_scalar(
                "SELECT last_tick FROM interval_positions WHERE schedule_id=? AND revision=1",
            )
            .bind(interval_scope.2)
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert_eq!(last, 0);
            sqlx::raw_sql("INSERT INTO discovery_sources(principal_id,library_id,namespace_key,identifier,created_at) SELECT principal_id,library_id,'prior-account','prior-A',100 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_sources(principal_id,library_id,namespace_key,identifier,created_at) SELECT principal_id,library_id,'prior-account','prior-B',100 FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_source_aliases(principal_id,library_id,namespace_key,alias_key) SELECT principal_id,library_id,'prior-account','@prior-creator' FROM interval_schedules WHERE schedule_key='prior-source-interval'; INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,1,1,100); INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,2,2,200); INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,3,NULL,300);")
                .execute(&mut c).await.unwrap();
            sqlx::raw_sql("INSERT INTO discovery_cycle_sources(cycle_id,source_id,alias_id,alias_revision,bound_at) SELECT c.id,1,1,1,160 FROM interval_schedules h JOIN discovery_cycles c ON c.cycle_key='sc.'||h.id||'.1.0' AND c.principal_id=h.principal_id AND c.library_id=h.library_id WHERE h.schedule_key='prior-source-interval';")
                .execute(&mut c).await.unwrap();
            let bindings: i64 = sqlx::query_scalar("SELECT count(*) FROM discovery_cycle_sources")
                .fetch_one(&mut c)
                .await
                .unwrap();
            assert_eq!(bindings, 1);
            let tables:Vec<String>=sqlx::query_scalar("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name").fetch_all(&mut c).await.unwrap();
            assert!(tables.len() < 64);
            let before = prior_page_upgrade_rows(&mut c, &tables).await;
            c.close().await.unwrap();
            (scope, interval_scope, tables, before)
        });
        drop(guard);
        let observe = || {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let rows = prior_page_upgrade_rows(&mut c, &tables).await;
                c.close().await.unwrap();
                rows
            })
        };
        let mut failing = prior.clone();
        failing.push(migration(
            18,
            concat!(
                include_str!("../../migrations/0018_discovery_pages.sql"),
                "\nINSERT INTO absent_page_upgrade_fixture VALUES(1);"
            ),
        ));
        assert!(matches!(
            prepare_with(root.path(), failing),
            Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
                _,
                18
            )))
        ));
        assert_eq!(
            prepare_with(root.path(), prior.clone())
                .unwrap()
                .schema_version,
            17
        );
        assert_eq!(observe(), before);
        {
            let guard = StateAuthority::try_acquire(root.path()).unwrap();
            block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let objects: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'discovery_page*'",
                )
                .fetch_one(&mut c)
                .await
                .unwrap();
                assert_eq!(objects, 0);
                c.close().await.unwrap();
            });
        }
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 48);
        assert_eq!(observe(), before);
        assert!(matches!(
            prepare_with(root.path(), prior),
            Err(DatabaseError::Migration(MigrateError::VersionMissing(18)))
        ));
        let explained = profiles::explain_behavior_profile(
            root.path(),
            scope.library,
            &profiles::ProfileKey::parse("source-child").unwrap(),
            1,
            profiles::ProfileResolutionContext {
                default_parallelism: 1,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
        )
        .unwrap();
        assert_eq!(explained.effective_parallelism.get(), 5);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let p = PrincipalId(interval_scope.0 as u128);
            let l = LibraryId(interval_scope.1 as u128);
            c.grant_local_action(p, l, Action::CreateJob).await.unwrap();
            let reference = IntervalScheduleRef {
                schedule: IntervalScheduleId::from_u64(interval_scope.2 as u64).unwrap(),
                revision: NonZeroU64::MIN,
            };
            let original = c
                .plan_next_interval_cycle(p, l, true, reference, None, 135)
                .await
                .unwrap()
                .unwrap();
            assert!(original.replayed);
            assert_eq!(
                (original.occurrence.tick, original.occurrence.scheduled_for),
                (0, 100)
            );
            let prior_namespace = DiscoverySourceNamespace::parse("prior-account").unwrap();
            let stable = c
                .find_discovery_source(
                    p,
                    l,
                    true,
                    &prior_namespace,
                    &DiscoverySourceIdentifier::parse("prior-A").unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(stable.id.get(), 1);
            let old_alias = DiscoverySourceAliasRef {
                alias: DiscoverySourceAliasId::from_u64(1).unwrap(),
                revision: NonZeroU64::MIN,
            };
            let historical = c
                .inspect_discovery_source_alias(p, l, true, old_alias)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(historical.target, Some(stable.id));
            assert!(!historical.current);
            let current = c
                .resolve_discovery_source_alias(
                    p,
                    l,
                    true,
                    &prior_namespace,
                    &DiscoverySourceAliasKey::parse("@prior-creator").unwrap(),
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(current.target, None);
            assert_eq!(current.reference.revision.get(), 3);
            let input = DiscoveryCycleSourceInput {
                cycle: original.cycle.id,
                source: stable.id,
                alias: Some(old_alias),
            };
            let bound = c
                .bind_discovery_cycle_source(p, l, true, input)
                .await
                .unwrap();
            assert!(bound.replayed);
            assert_eq!(bound.binding.bound_at, 160);
            assert_eq!(
                c.inspect_discovery_cycle_source(p, l, true, input.cycle)
                    .await
                    .unwrap(),
                Some(bound.binding)
            );
            let replay = c
                .bind_discovery_cycle_source(p, l, true, input)
                .await
                .unwrap();
            assert!(replay.replayed);
            assert_eq!(replay.binding, bound.binding);
            let interval = c
                .plan_next_interval_cycle(p, l, true, reference, None, 135)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(interval.cycle, original.cycle);
            assert_eq!(interval.occurrence, original.occurrence);
            let page_input = DiscoveryPageInput {
                cycle: original.cycle.id,
                key: DiscoveryPageKey::parse("upgraded-page").unwrap(),
                expected_previous: 0,
                observed_at: 400,
                end: DiscoveryPageEnd::Exhausted,
                items: vec![
                    DiscoveryPageItemInput {
                        item: DiscoveryItemKey::parse("prior-source-item").unwrap(),
                        eligibility: DiscoveryEligibility::Eligible,
                    },
                    DiscoveryPageItemInput {
                        item: DiscoveryItemKey::parse("new-observation").unwrap(),
                        eligibility: DiscoveryEligibility::Undetermined,
                    },
                ],
            };
            let page = c
                .record_discovery_page(p, l, true, page_input.clone())
                .await
                .unwrap();
            assert!(!page.replayed);
            assert_eq!(page.page.binding, bound.binding);
            assert_eq!(page.page.reference.sequence.get(), 1);
            assert_eq!(page.page.cycle, original.cycle);
            assert_eq!(page.page.items.len(), 2);
            // The same key in a different old cycle cannot manufacture a charge.
            assert!(page.page.items.iter().all(|v| v.admission.is_none()));
            let page_replay = c
                .record_discovery_page(p, l, true, page_input)
                .await
                .unwrap();
            assert!(page_replay.replayed);
            assert_eq!(page_replay.page, page.page);
            assert_eq!(
                c.inspect_discovery_page_head(p, l, true, original.cycle.id)
                    .await
                    .unwrap(),
                Some(page.page)
            );
            let namespace = DiscoverySourceNamespace::parse("upgraded-account").unwrap();
            let source = c
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &namespace,
                    &DiscoverySourceIdentifier::parse("creator-42").unwrap(),
                )
                .await
                .unwrap()
                .source;
            let alias = DiscoverySourceAliasKey::parse("@upgraded-creator").unwrap();
            let saved = c
                .revise_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoverySourceAliasInput {
                        namespace: namespace.clone(),
                        alias: alias.clone(),
                        expected_revision: 0,
                        target: Some(source.id),
                        observed_at: 200,
                    },
                )
                .await
                .unwrap();
            assert_eq!(saved.alias.target, Some(source.id));
            assert_eq!(
                c.resolve_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    &namespace,
                    &alias
                )
                .await
                .unwrap(),
                Some(saved.alias)
            );
            owner.shutdown().await.unwrap();
        });
        for (name, value) in fixture["files"].as_object().unwrap() {
            if name != "state.sqlite3" {
                assert!(
                    std::fs::read(root.path().join(name)).unwrap()
                        == fixture_bytes(value.as_str().unwrap())
                );
            }
        }
    }
    async fn prior_page_upgrade_rows(
        c: &mut SqliteConnection,
        tables: &[String],
    ) -> Vec<(String, Vec<String>)> {
        let mut result = Vec::new();
        for table in tables {
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                    .bind(table)
                    .fetch_all(&mut *c)
                    .await
                    .unwrap();
            assert!(!columns.is_empty());
            let values = columns
                .iter()
                .map(|n| format!("quote(\"{}\")", n.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join("||'|'||");
            let filter = if table == "_sqlx_migrations" {
                "WHERE version<=17"
            } else {
                ""
            };
            let query = format!(
                "SELECT {values} FROM \"{}\" {filter} ORDER BY 1",
                table.replace('"', "\"\"")
            );
            let rows: Vec<String> = sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                .build_query_scalar()
                .fetch_all(&mut *c)
                .await
                .unwrap();
            assert!(rows.len() < 256);
            result.push((table.clone(), rows));
        }
        let sequences: Vec<(String, i64)> =
            sqlx::query_as("SELECT name,seq FROM sqlite_sequence ORDER BY name")
                .fetch_all(c)
                .await
                .unwrap();
        result.push((
            "prior-sequences".to_owned(),
            sequences
                .into_iter()
                .map(|(name, seq)| format!("{name}:{seq}"))
                .collect(),
        ));
        result
    }
}

#[cfg(test)]
#[path = "migration_discovery_profiles_tests.rs"]
mod discovery_profiles;

#[cfg(test)]
#[path = "migration_catalogue_tests.rs"]
mod catalogue_upgrade;

#[cfg(test)]
#[path = "migration_recurring_interest_tests.rs"]
mod interest_upgrade;

#[cfg(test)]
#[path = "migration_cycle_policy_tests.rs"]
mod cycle_policy_upgrade;

#[cfg(test)]
#[path = "migration_pending_tests.rs"]
mod pending_upgrade;

#[cfg(test)]
#[path = "migration_source_material_tests.rs"]
mod source_material_upgrade;

#[cfg(test)]
#[path = "migration_feed_configuration_tests.rs"]
mod feed_configuration_upgrade;

#[cfg(test)]
#[path = "migration_feed_run_tests.rs"]
mod feed_run_upgrade;

#[cfg(test)]
#[path = "migration_managed_feed_tests.rs"]
mod managed_feed_upgrade;

#[cfg(test)]
#[path = "migration_opds_admission_tests.rs"]
mod opds2_admission_upgrade;
#[cfg(test)]
#[path = "migration_opds_catalog_tests.rs"]
mod opds2_catalog_upgrade;
#[cfg(test)]
#[path = "migration_opds_configuration_tests.rs"]
mod opds2_configuration_upgrade;

#[cfg(test)]
#[path = "migration_opds_ownership_tests.rs"]
mod opds2_ownership_upgrade;
#[cfg(test)]
#[path = "migration_opds_transport_tests.rs"]
mod opds2_transport_upgrade;

#[cfg(test)]
#[path = "migration_opds_collection_tests.rs"]
pub(super) mod opds2_collection_upgrade;

#[cfg(test)]
#[path = "migration_opds_review_tests.rs"]
mod opds2_review_upgrade;

#[cfg(test)]
#[path = "migration_opds12_configuration_tests.rs"]
mod opds12_configuration_upgrade;

#[cfg(test)]
#[path = "migration_opds12_document_tests.rs"]
mod opds12_document_upgrade;

#[cfg(test)]
#[path = "migration_opds12_run_tests.rs"]
mod opds12_run_upgrade;
#[cfg(test)]
#[path = "migration_opds12_transport_tests.rs"]
mod opds12_transport_upgrade;

#[cfg(test)]
#[path = "migration_opds12_projection_tests.rs"]
mod opds12_projection_upgrade;

#[cfg(test)]
#[path = "migration_opds12_admission_tests.rs"]
mod opds12_admission_upgrade;

#[cfg(test)]
#[path = "migration_opds12_review_tests.rs"]
mod opds12_review_upgrade;

#[cfg(test)]
#[path = "migration_opds12_pending_tests.rs"]
mod opds12_pending_upgrade;

#[cfg(test)]
#[path = "migration_source_ready_tests.rs"]
mod source_ready_upgrade;
