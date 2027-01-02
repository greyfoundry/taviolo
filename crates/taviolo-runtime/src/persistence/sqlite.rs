//! Bounded preparation using a worker-owned authority and acknowledged closure.

use super::acquisitions::{self, AcquisitionError, SourceRuntime};
use super::local_authority::{self, AuthorityError, AuthorityOperation, AuthorityOutcome};
use super::local_credentials;
use super::local_profiles::{self, ProfileOperation, ProfileOutcome, ProfileStoreError};
use super::local_sessions;
use super::migrations;
use super::store::{Command, RequestError, StoreError};
use super::{OwnershipError, StateAuthority};
use crate::content::ContentError;
use crate::credentials::CredentialError;
use crate::credentials::sessions::SessionError;
use sqlx::migrate::{MigrateError, Migration, Migrator};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{ConnectOptions, Connection, SqliteConnection};
use std::path::Path;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const SQLITE_VERSION: &str = "3.54.1";
const SQLITE_SOURCE_ID: &str =
    "2026-10-16 14:45:20 555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76";

/// Observations copied from a prepared database whose connections are closed.
#[derive(Debug)]
pub struct DatabaseReport {
    /// Exact compiled SQLite version.
    pub sqlite_version: String,
    /// Exact compiled SQLite source identity.
    pub sqlite_source_id: String,
    /// Sorted compile-time options observed from the native engine.
    pub compile_options: Vec<String>,
    /// Latest successful version in the sole SQLx migration ledger.
    pub schema_version: i64,
}

/// A preparation failure; display text excludes paths, SQL and source details.
///
/// Sources are diagnostic details and must not be forwarded to untrusted clients.
#[derive(Debug)]
pub enum DatabaseError {
    /// Exclusive state authority could not be acquired.
    Ownership(OwnershipError),
    /// The owner thread or its local async runtime could not be initialized.
    HostThread(std::io::Error),
    /// Native SQLite identity or required capabilities did not match.
    NativeMismatch,
    /// Observed connection settings did not match the explicit policy.
    ConfigurationMismatch,
    /// Existing data could not be admitted as this application's format.
    ForeignDatabase,
    /// Migration execution or immutable history validation failed.
    Migration(MigrateError),
    /// Structural or post-migration integrity validation failed.
    Integrity,
    /// Filesystem, SQLite connection or query work failed.
    Sqlite(sqlx::Error),
    /// Connection shutdown was not acknowledged; authority stays until exit.
    ShutdownUnconfirmed,
    /// The owner unwound; unconfirmed connections retain authority until exit.
    WorkerPanicked,
}

impl std::fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ownership(_) => "database ownership failed",
            Self::HostThread(_) => "database owner initialization failed",
            Self::NativeMismatch => "database native runtime mismatch",
            Self::ConfigurationMismatch => "database connection policy mismatch",
            Self::ForeignDatabase => "database belongs to an unknown format",
            Self::Migration(_) => "database migration or history check failed",
            Self::Integrity => "database integrity check failed",
            Self::Sqlite(_) => "database I/O or query failed",
            Self::ShutdownUnconfirmed => "database shutdown unconfirmed; process restart required",
            Self::WorkerPanicked => "database worker panicked; process restart may be required",
        })
    }
}

impl std::error::Error for DatabaseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ownership(error) => Some(error),
            Self::HostThread(error) => Some(error),
            Self::Migration(error) => Some(error),
            Self::Sqlite(error) => Some(error),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for DatabaseError {
    fn from(error: sqlx::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<MigrateError> for DatabaseError {
    fn from(error: MigrateError) -> Self {
        Self::Migration(error)
    }
}

impl From<OwnerError<DatabaseError>> for DatabaseError {
    fn from(error: OwnerError<Self>) -> Self {
        match error {
            OwnerError::Ownership(error) => Self::Ownership(error),
            OwnerError::HostThread(error) => Self::HostThread(error),
            OwnerError::Operation(error) => error,
            OwnerError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            OwnerError::WorkerPanicked => Self::WorkerPanicked,
        }
    }
}

/// Prepares `state.sqlite3` inside a pre-existing trusted local state directory.
///
/// This synchronous operation acquires [`StateAuthority`] before inspecting or
/// opening the database. It returns only copied observations, not a live session.
/// Existing databases undergo read-only format/history checks before write
/// admission. Callers in an async server must use an appropriate blocking boundary.
///
/// # Errors
///
/// Errors never select an alternative file or an in-memory fallback. Failed
/// connection establishment, unconfirmed close or unwind may require process
/// restart: authority is deliberately retained whenever closure is unconfirmed.
/// No network-filesystem, hostile-writer or power-loss guarantee is implied.
pub fn prepare_database(root: &Path) -> Result<DatabaseReport, DatabaseError> {
    prepare_with(root, migrations::embedded())
}

pub(super) fn prepare_with(
    root: &Path,
    history: Vec<Migration>,
) -> Result<DatabaseReport, DatabaseError> {
    let task = start_owner(root, move |root, lifecycle| {
        migrations::validate(&history)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(DatabaseError::HostThread)?;
        let manifest = Migrator::with_migrations(history);
        runtime.block_on(prepare_owned(root, lifecycle, &manifest))
    })?;
    task.wait().map_err(Into::into)
}

async fn prepare_owned(
    root: &Path,
    lifecycle: &mut ConnectionLifecycle,
    manifest: &Migrator,
) -> Result<DatabaseReport, DatabaseError> {
    let (connection, report) =
        open_owned(root, lifecycle, manifest, DatabaseAccess::Prepare).await?;
    close_after(connection, Ok(report), lifecycle).await
}

#[derive(Clone, Copy)]
enum DatabaseAccess {
    Prepare,
    ReadCurrent,
    WriteCurrent,
}

async fn open_owned(
    root: &Path,
    lifecycle: &mut ConnectionLifecycle,
    manifest: &Migrator,
    access: DatabaseAccess,
) -> Result<(SqliteConnection, DatabaseReport), DatabaseError> {
    let path = root.join("state.sqlite3");
    let prepare = matches!(access, DatabaseAccess::Prepare);
    if database_exists(&path)? {
        lifecycle.connection_attempted();
        let mut connection = base_options(&path)
            .read_only(true)
            .create_if_missing(false)
            .connect()
            .await?;
        let checked = async {
            audit_policy(&mut connection, false).await?;
            let mut report = audit_native(&mut connection).await?;
            report.schema_version = if prepare {
                migrations::preflight(&mut connection, manifest).await?
            } else {
                migrations::postcheck(&mut connection, manifest).await?
            };
            Ok(report)
        }
        .await;
        if matches!(access, DatabaseAccess::ReadCurrent) {
            return match checked {
                Ok(report) => Ok((connection, report)),
                Err(error) => close_after(connection, Err(error), lifecycle).await,
            };
        }
        close_after(connection, checked, lifecycle).await?;
    } else if !prepare {
        return Err(sqlx::Error::Io(std::io::ErrorKind::NotFound.into()).into());
    }
    lifecycle.connection_attempted();
    let mut connection = write_options(&path)
        .create_if_missing(prepare)
        .connect()
        .await?;
    let prepared = async {
        audit_policy(&mut connection, true).await?;
        let mut report = audit_native(&mut connection).await?;
        if prepare {
            manifest.run(&mut connection).await?;
        }
        report.schema_version = migrations::postcheck(&mut connection, manifest).await?;
        Ok(report)
    }
    .await;
    match prepared {
        Ok(report) => Ok((connection, report)),
        Err(error) => close_after(connection, Err(error), lifecycle).await,
    }
}

pub(super) fn run_authority(
    root: &Path,
    operation: AuthorityOperation,
) -> Result<AuthorityOutcome, AuthorityError> {
    let access = match &operation {
        AuthorityOperation::Provision(_) => DatabaseAccess::Prepare,
        AuthorityOperation::Check { .. } => DatabaseAccess::ReadCurrent,
        AuthorityOperation::Revoke { .. } | AuthorityOperation::Grant { .. } => {
            DatabaseAccess::WriteCurrent
        }
    };
    let task = start_owner(root, move |root, lifecycle| {
        let history = migrations::embedded();
        migrations::validate(&history)?;
        let manifest = Migrator::with_migrations(history);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|_| AuthorityError::HostThread)?;
        runtime.block_on(async {
            authority_owned(root, lifecycle, &manifest, access, operation).await
        })
    })?;
    task.wait().map_err(Into::into)
}

impl From<OwnerError<AuthorityError>> for AuthorityError {
    fn from(error: OwnerError<AuthorityError>) -> Self {
        match error {
            OwnerError::Ownership(_) => Self::Ownership,
            OwnerError::HostThread(_) => Self::HostThread,
            OwnerError::Operation(error) => error,
            OwnerError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            OwnerError::WorkerPanicked => Self::WorkerPanicked,
        }
    }
}

pub(super) fn run_profile(
    root: &Path,
    operation: ProfileOperation,
) -> Result<ProfileOutcome, ProfileStoreError> {
    let access = match &operation {
        ProfileOperation::Revise { .. }
        | ProfileOperation::ReviseBehavior { .. }
        | ProfileOperation::ReviseDiscovery { .. }
        | ProfileOperation::RevisePreferences { .. } => DatabaseAccess::WriteCurrent,
        ProfileOperation::Explain { .. }
        | ProfileOperation::ExplainBehavior { .. }
        | ProfileOperation::ExplainDiscovery { .. }
        | ProfileOperation::ExplainPreferences { .. } => DatabaseAccess::ReadCurrent,
    };
    let task = start_owner(root, move |root, lifecycle| {
        let history = migrations::embedded();
        migrations::validate(&history)?;
        let manifest = Migrator::with_migrations(history);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|_| ProfileStoreError::HostThread)?;
        runtime
            .block_on(async { profile_owned(root, lifecycle, &manifest, access, operation).await })
    })?;
    task.wait().map_err(Into::into)
}

impl From<OwnerError<ProfileStoreError>> for ProfileStoreError {
    fn from(error: OwnerError<Self>) -> Self {
        match error {
            OwnerError::Ownership(_) => Self::Ownership,
            OwnerError::HostThread(_) => Self::HostThread,
            OwnerError::Operation(error) => error,
            OwnerError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            OwnerError::WorkerPanicked => Self::WorkerPanicked,
        }
    }
}

async fn authority_owned(
    root: &Path,
    lifecycle: &mut ConnectionLifecycle,
    manifest: &Migrator,
    access: DatabaseAccess,
    operation: AuthorityOperation,
) -> Result<AuthorityOutcome, AuthorityError> {
    let (mut connection, _) = open_owned(root, lifecycle, manifest, access).await?;
    let outcome = local_authority::apply(&mut connection, operation).await;
    close_after(connection, Ok(()), lifecycle).await?;
    outcome
}

async fn profile_owned(
    root: &Path,
    lifecycle: &mut ConnectionLifecycle,
    manifest: &Migrator,
    access: DatabaseAccess,
    operation: ProfileOperation,
) -> Result<ProfileOutcome, ProfileStoreError> {
    let (mut connection, _) = open_owned(root, lifecycle, manifest, access).await?;
    let outcome = local_profiles::apply(&mut connection, operation).await;
    close_after(connection, Ok(()), lifecycle).await?;
    outcome
}

pub(super) fn start_store(
    root: &Path,
    mut requests: tokio::sync::mpsc::Receiver<Command>,
    started: mpsc::Sender<Result<std::path::PathBuf, StoreError>>,
    completed: tokio::sync::oneshot::Sender<Result<(), StoreError>>,
) -> Result<(), StoreError> {
    let startup_failure = started.clone();
    let worker = spawn_owner(
        root,
        move |root, lifecycle| {
            let history = migrations::embedded();
            migrations::validate(&history)?;
            let manifest = Migrator::with_migrations(history);
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .map_err(DatabaseError::HostThread)?;
            runtime.block_on(async {
                let mut connection = open_store_connection(root, lifecycle, &manifest).await?;
                let mut acquisition = SourceRuntime::new(root);
                if started.send(Ok(root.to_owned())).is_err() {
                    return close_after(connection, Ok(()), lifecycle).await;
                }
                while let Some(command) = requests.recv().await {
                    let (failed, uncertain) = match command {
                        Command::Content(operation, reply) => {
                            let outcome = acquisitions::storage::apply(
                                &mut connection,
                                &mut acquisition,
                                operation,
                            )
                            .await;
                            let state = (
                                outcome.is_err(),
                                matches!(outcome, Err(ContentError::OutcomeUnknown)),
                            );
                            finish_store_request(
                                lifecycle,
                                |value| {
                                    let _ = reply.send(value);
                                },
                                outcome,
                            )?;
                            state
                        }
                        Command::Acquisition(operation, reply) => {
                            let outcome =
                                acquisitions::apply(&mut connection, &mut acquisition, operation)
                                    .await;
                            let state = (
                                outcome.is_err(),
                                matches!(outcome, Err(AcquisitionError::OutcomeUnknown)),
                            );
                            finish_store_request(
                                lifecycle,
                                |value| {
                                    let _ = reply.send(value);
                                },
                                outcome,
                            )?;
                            state
                        }
                        Command::Session(operation, reply) => {
                            let outcome = local_sessions::apply(&mut connection, operation).await;
                            let state = (
                                outcome.is_err(),
                                matches!(outcome, Err(SessionError::OutcomeUnknown)),
                            );
                            finish_store_request(
                                lifecycle,
                                |value| {
                                    let _ = reply.send(value);
                                },
                                outcome,
                            )?;
                            state
                        }
                        Command::Credential(operation, reply) => {
                            let outcome =
                                local_credentials::apply(&mut connection, operation).await;
                            let state = (
                                outcome.is_err(),
                                matches!(outcome, Err(CredentialError::OutcomeUnknown)),
                            );
                            finish_store_request(
                                lifecycle,
                                |value| {
                                    let _ = reply.send(value);
                                },
                                outcome,
                            )?;
                            state
                        }
                        Command::Shutdown => {
                            requests.close();
                            break;
                        }
                        Command::Authority(operation, reply) => {
                            let outcome = local_authority::apply(&mut connection, operation).await;
                            let state = (
                                outcome.is_err(),
                                matches!(outcome, Err(AuthorityError::OutcomeUnknown)),
                            );
                            finish_store_request(
                                lifecycle,
                                |value| {
                                    let _ = reply.send(value);
                                },
                                outcome,
                            )?;
                            state
                        }
                        Command::Interest(operation,reply)=> {
                            let outcome=super::recurring_interests::apply(&mut connection,operation).await;
                            let state=(outcome.is_err(),matches!(outcome,Err(super::recurring_interests::RecurringInterestError::OutcomeUnknown)));
                            finish_store_request(lifecycle,|value|{let _=reply.send(value);},outcome)?;state
                        }
                        Command::Catalogue(operation, reply) => {
                            let outcome = super::catalogue::apply(&mut connection, operation).await;
                            let state = (
                                outcome.is_err(),
                                matches!(
                                    outcome,
                                    Err(super::catalogue::CatalogueError::OutcomeUnknown)
                                ),
                            );
                            finish_store_request(
                                lifecycle,
                                |value| {
                                    let _ = reply.send(value);
                                },
                                outcome,
                            )?;
                            state
                        }
                        Command::Profile(operation, reply) => {
                            let outcome = local_profiles::apply(&mut connection, operation).await;
                            let state = (
                                outcome.is_err(),
                                matches!(outcome, Err(ProfileStoreError::OutcomeUnknown)),
                            );
                            finish_store_request(
                                lifecycle,
                                |value| {
                                    let _ = reply.send(value);
                                },
                                outcome,
                            )?;
                            state
                        }
                        #[cfg(test)]
                        Command::NativeProbe(probe) => {
                            probe.entered.send(()).expect("native probe observer");
                            probe
                                .release
                                .recv_timeout(Duration::from_secs(20))
                                .expect("native probe release deadline");
                            match probe.mode {
                                super::store::ProbeMode::Close => {}
                                super::store::ProbeMode::FailNextCommit => {
                                    sqlx::raw_sql(
                                        "CREATE TEMP TRIGGER fail_store_commit
                                        AFTER INSERT ON main.authority_provisioning BEGIN
                                        INSERT INTO authority_grants(principal_id,library_id,action)
                                        VALUES(NEW.principal_id,9223372036854775807,2); END;
                                        PRAGMA defer_foreign_keys=ON;",
                                    )
                                    .execute(&mut connection)
                                    .await?;
                                }
                                super::store::ProbeMode::Panic => {
                                    panic!("injected live store unwind with native connection")
                                }
                                super::store::ProbeMode::Unconfirmed => {
                                    drop(connection);
                                    // Deliberately skip native close acknowledgement.
                                    return Err(DatabaseError::ShutdownUnconfirmed);
                                }
                            }
                            continue;
                        }
                    };
                    // A possibly active transaction is never reused. Ordinary
                    // domain failures with acknowledged rollback stay usable.
                    if uncertain
                        || connection.is_in_transaction()
                        || (failed && connection.ping().await.is_err())
                    {
                        close_after(connection, Ok(()), lifecycle).await?;
                        connection = open_store_write_connection(root, lifecycle).await?;
                    }
                }
                close_after(connection, Ok(()), lifecycle).await
            })
        },
        move |outcome: Result<(), OwnerError<DatabaseError>>| {
            // run_owned has already released or deliberately retained authority.
            let outcome = outcome
                .map_err(DatabaseError::from)
                .map_err(StoreError::from);
            if let Err(error) = outcome {
                let _ = startup_failure.send(Err(error));
            }
            let _ = completed.send(outcome);
        },
    )
    .map_err(DatabaseError::from)
    .map_err(StoreError::from)?;
    // Worker cleanup is independent of API handle/future lifetime. Completion
    // acknowledges database/authority cleanup, not an operating-system join.
    drop(worker);
    Ok(())
}

async fn open_store_connection(
    root: &Path,
    lifecycle: &mut ConnectionLifecycle,
    manifest: &Migrator,
) -> Result<SqliteConnection, DatabaseError> {
    // Full read-only admission precedes any write admission. The installation
    // keeps authority and a stable local root throughout this handoff.
    let (admission, _) = open_owned(root, lifecycle, manifest, DatabaseAccess::ReadCurrent).await?;
    close_after(admission, Ok(()), lifecycle).await?;
    open_store_write_connection(root, lifecycle).await
}

async fn open_store_write_connection(
    root: &Path,
    lifecycle: &mut ConnectionLifecycle,
) -> Result<SqliteConnection, DatabaseError> {
    let path = root.join("state.sqlite3");
    if !database_exists(&path)? {
        return Err(sqlx::Error::Io(std::io::ErrorKind::NotFound.into()).into());
    }
    lifecycle.connection_attempted();
    let mut connection = write_options(&path)
        .create_if_missing(false)
        .connect()
        .await?;
    match audit_policy(&mut connection, true).await {
        Ok(()) => Ok(connection),
        Err(error) => close_after(connection, Err(error), lifecycle).await,
    }
}

fn finish_store_request<T, E>(
    lifecycle: &ConnectionLifecycle,
    reply: impl FnOnce(Result<T, RequestError<E>>),
    outcome: Result<T, E>,
) -> Result<(), DatabaseError> {
    if lifecycle.unconfirmed != 1 {
        reply(Err(RequestError::ShutdownUnconfirmed));
        return Err(DatabaseError::ShutdownUnconfirmed);
    }
    // The one live connection remains owned until shutdown. Replies acknowledge
    // the typed operation, not connection closure. Abandoned delivery never
    // cancels admitted work or final cleanup.
    reply(outcome.map_err(RequestError::Operation));
    Ok(())
}

fn database_exists(path: &Path) -> Result<bool, DatabaseError> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(sqlx::Error::Io(error).into()),
    };
    let regular = metadata.is_file() && !metadata.file_type().is_symlink();
    #[cfg(windows)]
    let regular = {
        use std::os::windows::fs::MetadataExt;
        regular && metadata.file_attributes() & 0x0000_0400 == 0
    };
    if !regular {
        return Err(sqlx::Error::Io(std::io::ErrorKind::InvalidInput.into()).into());
    }
    Ok(true)
}

fn base_options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .foreign_keys(true)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(Duration::from_millis(1_000))
        .pragma("trusted_schema", "OFF")
}

fn write_options(path: &Path) -> SqliteConnectOptions {
    base_options(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .pragma("wal_autocheckpoint", "1000")
}

async fn audit_policy(connection: &mut SqliteConnection, write: bool) -> Result<(), DatabaseError> {
    for (pragma, expected) in [
        ("PRAGMA foreign_keys", 1_i64),
        ("PRAGMA synchronous", 2),
        ("PRAGMA busy_timeout", 1_000),
        ("PRAGMA trusted_schema", 0),
    ] {
        let actual: i64 = sqlx::query_scalar(pragma)
            .fetch_one(&mut *connection)
            .await?;
        if actual != expected {
            return Err(DatabaseError::ConfigurationMismatch);
        }
    }
    if write {
        let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&mut *connection)
            .await?;
        let checkpoint: i64 = sqlx::query_scalar("PRAGMA wal_autocheckpoint")
            .fetch_one(&mut *connection)
            .await?;
        if !journal.eq_ignore_ascii_case("wal") || checkpoint != 1_000 {
            return Err(DatabaseError::ConfigurationMismatch);
        }
    }
    Ok(())
}

async fn audit_native(connection: &mut SqliteConnection) -> Result<DatabaseReport, DatabaseError> {
    let (version, source): (String, String) =
        sqlx::query_as("SELECT sqlite_version(), sqlite_source_id()")
            .fetch_one(&mut *connection)
            .await?;
    let mut options: Vec<String> = sqlx::query_scalar("PRAGMA compile_options")
        .fetch_all(&mut *connection)
        .await?;
    options.sort();
    if version != SQLITE_VERSION
        || source != SQLITE_SOURCE_ID
        || !options.iter().any(|option| option == "ENABLE_FTS5")
        || !options.iter().any(|option| option == "THREADSAFE=1")
    {
        return Err(DatabaseError::NativeMismatch);
    }
    sqlx::raw_sql(
        "CREATE VIRTUAL TABLE temp.fts_probe USING fts5(body);
         INSERT INTO temp.fts_probe(body) VALUES ('native provenance');",
    )
    .execute(&mut *connection)
    .await?;
    let matches: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM temp.fts_probe WHERE fts_probe MATCH 'provenance'",
    )
    .fetch_one(&mut *connection)
    .await?;
    let extension = sqlx::query("SELECT load_extension('fixture-must-not-be-loaded')")
        .execute(&mut *connection)
        .await;
    if matches != 1
        || !matches!(
            extension,
            Err(sqlx::Error::Database(error)) if error.message().to_ascii_lowercase().contains("not authorized")
        )
    {
        return Err(DatabaseError::NativeMismatch);
    }
    Ok(DatabaseReport {
        sqlite_version: version,
        sqlite_source_id: source,
        compile_options: options,
        schema_version: 0,
    })
}

async fn close_after<T>(
    connection: SqliteConnection,
    result: Result<T, DatabaseError>,
    lifecycle: &mut ConnectionLifecycle,
) -> Result<T, DatabaseError> {
    connection.close().await?;
    lifecycle.connection_closed();
    result
}

#[derive(Debug)]
enum OwnerError<E> {
    Ownership(OwnershipError),
    HostThread(std::io::Error),
    Operation(E),
    ShutdownUnconfirmed,
    WorkerPanicked,
}

impl<E> std::fmt::Display for OwnerError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ownership(_) => "database ownership could not be established",
            Self::HostThread(_) => "database owner thread could not be started",
            Self::Operation(_) => "database operation failed",
            Self::ShutdownUnconfirmed => "database shutdown is unconfirmed; restart required",
            Self::WorkerPanicked => "database owner panicked; restart may be required",
        })
    }
}

impl<E: std::error::Error + 'static> std::error::Error for OwnerError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ownership(error) => Some(error),
            Self::HostThread(error) => Some(error),
            Self::Operation(error) => Some(error),
            Self::ShutdownUnconfirmed | Self::WorkerPanicked => None,
        }
    }
}

#[derive(Default)]
struct ConnectionLifecycle {
    unconfirmed: usize,
}

impl ConnectionLifecycle {
    fn connection_attempted(&mut self) {
        self.unconfirmed = self.unconfirmed.checked_add(1).expect("connection count");
    }

    fn connection_closed(&mut self) {
        self.unconfirmed = self
            .unconfirmed
            .checked_sub(1)
            .expect("close must acknowledge a connection attempt");
    }
}

struct OwnerTask<T, E> {
    worker: JoinHandle<()>,
    result: mpsc::Receiver<Result<T, OwnerError<E>>>,
}

impl<T, E> OwnerTask<T, E> {
    fn wait(self) -> Result<T, OwnerError<E>> {
        self.worker.join().map_err(|_| OwnerError::WorkerPanicked)?;
        self.result.recv().map_err(|_| OwnerError::WorkerPanicked)?
    }
}

fn start_owner<T, E, F>(root: &Path, operation: F) -> Result<OwnerTask<T, E>, OwnerError<E>>
where
    T: Send + 'static,
    E: Send + 'static,
    F: FnOnce(&Path, &mut ConnectionLifecycle) -> Result<T, E> + Send + 'static,
{
    let (send, result) = mpsc::channel();
    let worker = spawn_owner(root, operation, move |outcome| {
        // An abandoned receiver does not cancel the owner or its cleanup.
        let _ = send.send(outcome);
    })?;
    Ok(OwnerTask { worker, result })
}

fn spawn_owner<T, E, F, D>(
    root: &Path,
    operation: F,
    deliver: D,
) -> Result<JoinHandle<()>, OwnerError<E>>
where
    T: Send + 'static,
    E: Send + 'static,
    F: FnOnce(&Path, &mut ConnectionLifecycle) -> Result<T, E> + Send + 'static,
    D: FnOnce(Result<T, OwnerError<E>>) + Send + 'static,
{
    let authority = StateAuthority::try_acquire(root).map_err(OwnerError::Ownership)?;
    thread::Builder::new()
        .name("taviolo-database".into())
        .spawn(move || {
            let result = run_owned(authority, operation);
            deliver(result);
        })
        .map_err(OwnerError::HostThread)
}

fn run_owned<T, E>(
    authority: StateAuthority,
    operation: impl FnOnce(&Path, &mut ConnectionLifecycle) -> Result<T, E>,
) -> Result<T, OwnerError<E>> {
    let mut lifecycle = ConnectionLifecycle::default();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        operation(authority.root(), &mut lifecycle)
    }));
    let closed = lifecycle.unconfirmed == 0;
    if closed {
        drop(authority);
    } else {
        // A worker may still own native resources. Only process exit releases us.
        std::mem::forget(authority);
    }
    match outcome {
        Err(_) => Err(OwnerError::WorkerPanicked),
        Ok(_) if !closed => Err(OwnerError::ShutdownUnconfirmed),
        Ok(result) => result.map_err(OwnerError::Operation),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{OwnershipError, StateAuthority};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
    use wait_timeout::ChildExt;

    const DEADLINE: Duration = Duration::from_secs(20);

    #[test]
    fn real_profile_commit_keeps_ownership_until_close_with_an_abandoned_waiter() {
        use super::local_authority::ProvisioningKey;
        use super::local_profiles::ProfileKey;

        for abandon in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let scope = local_authority::provision_local_scope(
                root.path(),
                &ProvisioningKey::parse("first").unwrap(),
            )
            .unwrap();
            let (committed, ready) = mpsc::channel();
            let (permit, close) = mpsc::channel();
            let task = start_owner(root.path(), move |root, lifecycle| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap();
                let manifest = Migrator::with_migrations(migrations::embedded());
                runtime.block_on(async {
                    let (mut connection, _) =
                        open_owned(root, lifecycle, &manifest, DatabaseAccess::WriteCurrent)
                            .await?;
                    let outcome = local_profiles::apply(
                        &mut connection,
                        ProfileOperation::Revise {
                            library: scope.library.0 as i64,
                            key: ProfileKey::parse("normal").unwrap(),
                            target: 1,
                            parallelism: std::num::NonZeroU16::new(3).unwrap(),
                        },
                    )
                    .await;
                    assert!(matches!(&outcome, Ok(ProfileOutcome::Revised(_))));
                    committed.send(()).unwrap();
                    let permitted = close.recv_timeout(DEADLINE);
                    close_after(connection, Ok(()), lifecycle).await?;
                    permitted.map_err(|_| ProfileStoreError::Storage)?;
                    outcome
                })
            })
            .unwrap();
            ready.recv_timeout(DEADLINE).unwrap();
            let OwnerTask { worker, result } = task;
            let result = if abandon {
                drop(result);
                None
            } else {
                Some(result)
            };
            let contended = matches!(
                StateAuthority::try_acquire(root.path()),
                Err(OwnershipError::AlreadyOwned)
            );
            permit.send(()).unwrap();
            worker.join().unwrap();
            assert!(
                contended,
                "a committed profile does not release an unclosed connection"
            );
            if let Some(result) = result {
                assert!(matches!(
                    result.recv_timeout(DEADLINE).unwrap(),
                    Ok(ProfileOutcome::Revised(_))
                ));
            }
            let repeated = local_profiles::revise_local_profile(
                root.path(),
                scope.library,
                &ProfileKey::parse("normal").unwrap(),
                0,
                3,
            )
            .unwrap();
            assert_eq!(repeated.revision, 1);
            assert_eq!(repeated.parallelism.get(), 3);
        }
    }

    #[test]
    fn real_authority_commit_holds_ownership_until_close_even_if_waiter_leaves() {
        use super::local_authority::ProvisioningKey;

        for abandon in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let (committed, ready) = mpsc::channel();
            let (permit, close) = mpsc::channel();
            let task = start_owner(root.path(), move |root, lifecycle| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap();
                let manifest = Migrator::with_migrations(migrations::embedded());
                runtime.block_on(async {
                    let (mut connection, _) =
                        open_owned(root, lifecycle, &manifest, DatabaseAccess::Prepare).await?;
                    let outcome = local_authority::apply(
                        &mut connection,
                        AuthorityOperation::Provision(ProvisioningKey::parse("retry").unwrap()),
                    )
                    .await;
                    assert!(matches!(&outcome, Ok(AuthorityOutcome::Provisioned(_))));
                    committed.send(()).unwrap();
                    let permitted = close.recv_timeout(DEADLINE);
                    close_after(connection, Ok(()), lifecycle).await?;
                    permitted.map_err(|_| AuthorityError::Storage)?;
                    outcome
                })
            })
            .unwrap();
            ready.recv_timeout(DEADLINE).unwrap();
            let OwnerTask { worker, result } = task;
            let result = if abandon {
                drop(result);
                None
            } else {
                Some(result)
            };
            let contended = matches!(
                StateAuthority::try_acquire(root.path()),
                Err(OwnershipError::AlreadyOwned)
            );
            permit.send(()).unwrap();
            worker.join().unwrap();
            assert!(
                contended,
                "a committed result must not release an unclosed connection"
            );
            if let Some(result) = result {
                assert!(matches!(
                    result.recv_timeout(DEADLINE).unwrap(),
                    Ok(AuthorityOutcome::Provisioned(_))
                ));
            }
            let repeated = local_authority::provision_local_scope(
                root.path(),
                &ProvisioningKey::parse("retry").unwrap(),
            )
            .unwrap();
            assert_eq!(repeated.principal.0, 1);
            assert_eq!(repeated.library.0, 1);
            let authority = StateAuthority::try_acquire(root.path()).unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            runtime.block_on(async {
                let mut connection = base_options(&authority.root().join("state.sqlite3"))
                    .read_only(true)
                    .connect()
                    .await
                    .unwrap();
                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM authority_provisioning")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
                assert_eq!(count, 1);
                connection.close().await.unwrap();
            });
        }
    }

    #[test]
    fn real_policy_error_still_awaits_close_and_releases() {
        let root = tempfile::tempdir().unwrap();
        let task = start_owner(root.path(), |root, lifecycle| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            runtime.block_on(async {
                lifecycle.connection_attempted();
                let mut connection = write_options(&root.join("state.sqlite3")).connect().await?;
                sqlx::query("PRAGMA trusted_schema=ON")
                    .execute(&mut connection)
                    .await?;
                let error = audit_policy(&mut connection, true).await;
                close_after(connection, error, lifecycle).await
            })
        })
        .unwrap();
        assert!(matches!(
            task.wait(),
            Err(OwnerError::Operation(DatabaseError::ConfigurationMismatch))
        ));
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum InjectedError {
        Open,
        Close,
        Settings,
        Migration,
    }

    #[test]
    fn authority_precedes_open() {
        let root = tempfile::tempdir().unwrap();
        let _authority = StateAuthority::try_acquire(root.path()).unwrap();
        let opened = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&opened);
        let result = start_owner(root.path(), move |_, _| {
            observed.store(true, Ordering::SeqCst);
            Ok::<_, InjectedError>(())
        });
        assert!(matches!(
            result,
            Err(OwnerError::Ownership(OwnershipError::AlreadyOwned))
        ));
        assert!(!opened.load(Ordering::SeqCst));
    }

    #[test]
    fn authority_survives_abandoned_waiter() {
        let root = tempfile::tempdir().unwrap();
        let (opened, ready) = mpsc::channel();
        let (close, confirmation) = mpsc::channel();
        let task = start_owner(root.path(), move |_, lifecycle| {
            lifecycle.connection_attempted();
            opened.send(()).unwrap();
            let acknowledged = confirmation.recv_timeout(DEADLINE);
            // Fake resources also close on fixture-channel failure.
            lifecycle.connection_closed();
            acknowledged.map_err(|_| InjectedError::Close)
        })
        .unwrap();
        ready.recv_timeout(DEADLINE).unwrap();
        let OwnerTask { worker, result } = task;
        drop(result);
        let contended = matches!(
            StateAuthority::try_acquire(root.path()),
            Err(OwnershipError::AlreadyOwned)
        );
        close.send(()).unwrap();
        worker.join().unwrap();
        assert!(
            contended,
            "abandoning the caller must not release the owner"
        );
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    fn authority_survives_failed_open_or_close() {
        for mode in ["open_error", "close_error"] {
            assert_retained_in_child(mode, "SHUTDOWN_UNCONFIRMED");
        }
    }

    #[test]
    fn authority_survives_worker_unwind() {
        assert_retained_in_child("panic", "WORKER_PANICKED");
    }

    #[test]
    fn one_close_cannot_acknowledge_two_attempts() {
        assert_retained_in_child("partial_close", "SHUTDOWN_UNCONFIRMED");
    }

    #[test]
    fn unconfirmed_success_is_rejected() {
        assert_retained_in_child("unconfirmed_success", "SHUTDOWN_UNCONFIRMED");
    }

    #[test]
    fn confirmed_error_path_releases() {
        for error in [InjectedError::Settings, InjectedError::Migration] {
            let root = tempfile::tempdir().unwrap();
            let task = start_owner(root.path(), move |_, lifecycle| {
                lifecycle.connection_attempted();
                lifecycle.connection_closed();
                Err::<(), _>(error)
            })
            .unwrap();
            assert!(matches!(
                task.wait(),
                Err(OwnerError::Operation(actual)) if actual == error
            ));
            let _next = StateAuthority::try_acquire(root.path()).unwrap();
        }
    }

    #[test]
    fn confirmed_success_releases_after_all_attempts_close() {
        let root = tempfile::tempdir().unwrap();
        let expected = std::fs::canonicalize(root.path()).unwrap();
        let task = start_owner(root.path(), move |canonical, lifecycle| {
            assert_eq!(canonical, expected);
            lifecycle.connection_attempted();
            lifecycle.connection_attempted();
            lifecycle.connection_closed();
            lifecycle.connection_closed();
            Ok::<_, InjectedError>(7)
        })
        .unwrap();
        assert_eq!(task.wait().unwrap(), 7);
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    fn failure_before_connection_attempt_releases() {
        let root = tempfile::tempdir().unwrap();
        let task = start_owner(root.path(), |_, _| Err::<(), _>(InjectedError::Open)).unwrap();
        assert!(matches!(
            task.wait(),
            Err(OwnerError::Operation(InjectedError::Open))
        ));
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    fn unwind_before_connection_attempt_releases() {
        let root = tempfile::tempdir().unwrap();
        let task = start_owner(root.path(), |_, _| -> Result<(), InjectedError> {
            panic!("injected failure before a connection attempt")
        })
        .unwrap();
        assert!(matches!(task.wait(), Err(OwnerError::WorkerPanicked)));
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    #[ignore = "IPC entry point explicitly executed by owner-lifecycle parent tests"]
    fn owner_lifecycle_child() {
        let root = std::env::var_os("TAVIOLO_OWNER_TEST_ROOT").unwrap();
        let mode = std::env::var("TAVIOLO_OWNER_TEST_MODE").unwrap();
        let task = start_owner(Path::new(&root), move |_, lifecycle| {
            lifecycle.connection_attempted();
            println!("OPEN_READY");
            std::io::stdout().flush().unwrap();
            match mode.as_str() {
                "open_error" => Err(InjectedError::Open),
                "close_error" => Err(InjectedError::Close),
                "panic" => panic!("injected owner worker unwind"),
                "partial_close" => {
                    lifecycle.connection_attempted();
                    lifecycle.connection_closed();
                    Err(InjectedError::Close)
                }
                "unconfirmed_success" => Ok(()),
                _ => panic!("unknown fixture mode"),
            }
        })
        .unwrap();
        match task.wait() {
            Err(OwnerError::ShutdownUnconfirmed) => println!("SHUTDOWN_UNCONFIRMED"),
            Err(OwnerError::WorkerPanicked) => println!("WORKER_PANICKED"),
            other => panic!("unexpected fixture result: {other:?}"),
        }
        std::io::stdout().flush().unwrap();
        let mut command = [0_u8; 1];
        std::io::stdin().read_exact(&mut command).unwrap();
        assert_eq!(command, *b"R");
    }

    fn assert_retained_in_child(mode: &str, failure: &str) {
        let root = tempfile::tempdir().unwrap();
        let mut child = OwnerChild::start(root.path(), mode);
        child.expect("OPEN_READY");
        child.expect(failure);
        assert!(child.child.try_wait().unwrap().is_none());
        assert!(matches!(
            StateAuthority::try_acquire(root.path()),
            Err(OwnershipError::AlreadyOwned)
        ));
        child.kill_and_reap();
        let _next = StateAuthority::try_acquire(root.path()).unwrap();
    }

    struct OwnerChild {
        child: Child,
        lines: mpsc::Receiver<String>,
        reader: Option<JoinHandle<()>>,
        reaped: bool,
    }

    impl OwnerChild {
        fn start(root: &Path, mode: &str) -> Self {
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "persistence::sqlite::tests::owner_lifecycle_child",
                    "--ignored",
                    "--nocapture",
                    "--quiet",
                ])
                .env("TAVIOLO_OWNER_TEST_ROOT", root)
                .env("TAVIOLO_OWNER_TEST_MODE", mode)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap();
            let (send, lines) = mpsc::channel();
            let mut fixture = Self {
                child,
                lines,
                reader: None,
                reaped: false,
            };
            let stdout = fixture.child.stdout.take().unwrap();
            fixture.reader = Some(thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    match line {
                        Ok(line)
                            if matches!(
                                line.as_str(),
                                "OPEN_READY" | "SHUTDOWN_UNCONFIRMED" | "WORKER_PANICKED"
                            ) =>
                        {
                            if send.send(line).is_err() {
                                return;
                            }
                        }
                        Ok(_) => {}
                        Err(_) => return,
                    }
                }
            }));
            fixture
        }

        fn expect(&self, message: &str) {
            assert_eq!(
                self.lines
                    .recv_timeout(DEADLINE)
                    .expect("child must acknowledge within the fixture deadline"),
                message
            );
        }

        fn kill_and_reap(&mut self) {
            self.child.kill().unwrap();
            let status = self
                .child
                .wait_timeout(DEADLINE)
                .unwrap()
                .expect("child must exit within the fixture deadline");
            self.reaped = true;
            assert!(!status.success());
            self.reader.take().unwrap().join().unwrap();
        }
    }

    impl Drop for OwnerChild {
        fn drop(&mut self) {
            if !self.reaped {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
            if let Some(reader) = self.reader.take() {
                let _ = reader.join();
            }
        }
    }
}
