//! Bounded trusted-local administration, not remote authentication.
//!
//! Callers already have authority to administer the selected local state root.
//! IDs are database-local handles, not credentials or globally unique wire IDs.
//! A permission check is an observation, not an effect permit after it returns.

use super::{DatabaseError, sqlite};
use sqlx::{Connection, SqliteConnection};
use std::fmt;
use std::path::Path;
use taviolo_core::security::{Action, Grant, LibraryId, PrincipalId, is_allowed};

/// An operator-selected retry identity, never a login credential.
#[derive(Clone)]
pub struct ProvisioningKey(String);

impl ProvisioningKey {
    /// Validates 1-64 ASCII bytes from letters, digits, `.`, `_` and `-`.
    ///
    /// # Errors
    ///
    /// Returns a value-free error without retaining invalid input.
    pub fn parse(value: &str) -> Result<Self, AuthorityError> {
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        {
            return Err(AuthorityError::InvalidRequestKey);
        }
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Debug for ProvisioningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProvisioningKey([REDACTED])")
    }
}

/// Committed local identities, returned after acknowledged connection closure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvisionedScope {
    /// Local principal handle, not an authenticated caller assertion.
    pub principal: PrincipalId,
    /// Local library handle, not a global namespace.
    pub library: LibraryId,
}

/// Classified failures with no paths, request values or raw error sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthorityError {
    /// The request key is outside the supported alphabet or byte bounds.
    InvalidRequestKey,
    /// Exclusive state ownership could not be acquired.
    Ownership,
    /// The owner thread or its async runtime could not be initialized.
    HostThread,
    /// Filesystem, connection or statement execution failed.
    Storage,
    /// State identity, history, schema or stored identities are incompatible.
    Integrity,
    /// Commit or rollback was not confirmed; inspect or retry the same operation.
    OutcomeUnknown,
    /// Connection closure was unconfirmed; authority remains until process exit.
    ShutdownUnconfirmed,
    /// The owner unwound; unconfirmed resources can retain state ownership.
    WorkerPanicked,
}

impl fmt::Display for AuthorityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidRequestKey => "invalid local authority request key",
            Self::Ownership => "local authority ownership failed",
            Self::HostThread => "local authority owner initialization failed",
            Self::Storage => "local authority storage failed",
            Self::Integrity => "local authority state is incompatible",
            Self::OutcomeUnknown => {
                "local authority outcome unknown; inspect or retry the same operation"
            }
            Self::ShutdownUnconfirmed => {
                "local authority shutdown unconfirmed; process restart required"
            }
            Self::WorkerPanicked => {
                "local authority worker panicked; process restart may be required"
            }
        })
    }
}

impl std::error::Error for AuthorityError {}

impl From<DatabaseError> for AuthorityError {
    fn from(error: DatabaseError) -> Self {
        match error {
            DatabaseError::Ownership(_) => Self::Ownership,
            DatabaseError::HostThread(_) => Self::HostThread,
            DatabaseError::Sqlite(_) => Self::Storage,
            DatabaseError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            DatabaseError::WorkerPanicked => Self::WorkerPanicked,
            DatabaseError::NativeMismatch
            | DatabaseError::ConfigurationMismatch
            | DatabaseError::ForeignDatabase
            | DatabaseError::Migration(_)
            | DatabaseError::Integrity => Self::Integrity,
        }
    }
}

impl From<sqlx::Error> for AuthorityError {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}

/// Provisions one principal/library/catalogue-read grant atomically.
///
/// Retrying the same key returns the original pair without restoring revoked
/// grants. A different key creates a new scope. The root must already exist;
/// database initialization/upgrades follow the existing preparation contract.
///
/// # Errors
///
/// A failure may follow commit. After any required restart, retry only the same
/// key; never use a new key to work around uncertain results.
pub fn provision_local_scope(
    root: &Path,
    key: &ProvisioningKey,
) -> Result<ProvisionedScope, AuthorityError> {
    match sqlite::run_authority(root, AuthorityOperation::Provision(key.clone()))? {
        AuthorityOutcome::Provisioned(scope) => Ok(scope),
        _ => Err(AuthorityError::Integrity),
    }
}

/// Observes one current local grant and the operator's current restriction.
///
/// Impossible IDs or an operator denial return false without I/O. Other checks
/// require an existing, fully current store and do not create or migrate it.
///
/// # Errors
///
/// Ownership, incompatible state and storage failures fail closed. The result
/// authenticates no caller and cannot authorize a later external effect.
pub fn check_local_authority(
    root: &Path,
    principal: PrincipalId,
    library: LibraryId,
    action: Action,
    operator_permits: bool,
) -> Result<bool, AuthorityError> {
    let Some(operation) = AuthorityOperation::check(principal, library, action, operator_permits)
    else {
        return Ok(false);
    };
    match sqlite::run_authority(root, operation)? {
        AuthorityOutcome::Allowed(allowed) => Ok(allowed),
        _ => Err(AuthorityError::Integrity),
    }
}

/// Removes exactly one local grant, returning whether a row was removed.
///
/// Does not delete retry receipts or identities. Repetition returns false.
/// Impossible IDs return false without I/O; otherwise requires current state.
///
/// # Errors
///
/// Commit/rollback uncertainty requires rechecking or retrying the same grant.
/// Unconfirmed closure requires process restart, never lock/sidecar deletion.
pub fn revoke_local_grant(
    root: &Path,
    principal: PrincipalId,
    library: LibraryId,
    action: Action,
) -> Result<bool, AuthorityError> {
    let Some(operation) = AuthorityOperation::revoke(principal, library, action) else {
        return Ok(false);
    };
    match sqlite::run_authority(root, operation)? {
        AuthorityOutcome::Revoked(removed) => Ok(removed),
        _ => Err(AuthorityError::Integrity),
    }
}

pub(super) enum AuthorityOperation {
    Provision(ProvisioningKey),
    Grant {
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
    },
    Check {
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
        operator_permits: bool,
    },
    Revoke {
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
    },
}

pub(super) enum AuthorityOutcome {
    Provisioned(ProvisionedScope),
    Granted(bool),
    Allowed(bool),
    Revoked(bool),
}

impl AuthorityOperation {
    pub(super) fn grant(
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
    ) -> Option<Self> {
        if local_id(principal.0).is_none() || local_id(library.0).is_none() {
            return None;
        }
        Some(Self::Grant {
            principal,
            library,
            action,
        })
    }
    pub(super) fn check(
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
        operator_permits: bool,
    ) -> Option<Self> {
        if !operator_permits || local_id(principal.0).is_none() || local_id(library.0).is_none() {
            return None;
        }
        Some(Self::Check {
            principal,
            library,
            action,
            operator_permits,
        })
    }

    pub(super) fn revoke(
        principal: PrincipalId,
        library: LibraryId,
        action: Action,
    ) -> Option<Self> {
        if local_id(principal.0).is_none() || local_id(library.0).is_none() {
            return None;
        }
        Some(Self::Revoke {
            principal,
            library,
            action,
        })
    }
}

fn local_id(value: u128) -> Option<i64> {
    i64::try_from(value).ok().filter(|value| *value > 0)
}

fn scope(principal: i64, library: i64) -> Result<ProvisionedScope, AuthorityError> {
    if principal <= 0 || library <= 0 {
        return Err(AuthorityError::Integrity);
    }
    Ok(ProvisionedScope {
        principal: PrincipalId(principal as u128),
        library: LibraryId(library as u128),
    })
}

fn action_code(action: Action) -> i64 {
    match action {
        Action::ReadCatalogue => 1,
        Action::CreateJob => 2,
    }
}

pub(super) async fn apply(
    connection: &mut SqliteConnection,
    operation: AuthorityOperation,
) -> Result<AuthorityOutcome, AuthorityError> {
    let change = match operation {
        AuthorityOperation::Check {
            principal,
            library,
            action,
            operator_permits,
        } => {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM authority_grants AS g
                 JOIN authority_principals AS p ON p.id = g.principal_id
                 JOIN authority_libraries AS l ON l.id = g.library_id
                 WHERE g.principal_id = ? AND g.library_id = ? AND g.action = ?)",
            )
            .bind(local_id(principal.0).ok_or(AuthorityError::Integrity)?)
            .bind(local_id(library.0).ok_or(AuthorityError::Integrity)?)
            .bind(action_code(action))
            .fetch_one(connection)
            .await?;
            let grant = exists.then_some(Grant {
                principal,
                library,
                action,
            });
            return Ok(AuthorityOutcome::Allowed(is_allowed(
                grant.as_slice(),
                principal,
                library,
                action,
                operator_permits,
            )));
        }
        change => change,
    };
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    let outcome = apply_change(&mut transaction, change).await;
    match outcome {
        Ok(outcome) => {
            transaction
                .commit()
                .await
                .map_err(|_| AuthorityError::OutcomeUnknown)?;
            Ok(outcome)
        }
        Err(error) => {
            transaction
                .rollback()
                .await
                .map_err(|_| AuthorityError::OutcomeUnknown)?;
            Err(error)
        }
    }
}

async fn apply_change(
    connection: &mut SqliteConnection,
    operation: AuthorityOperation,
) -> Result<AuthorityOutcome, AuthorityError> {
    match operation {
        AuthorityOperation::Provision(key) => {
            let existing: Option<(i64, i64)> = sqlx::query_as(
                "SELECT principal_id, library_id FROM authority_provisioning WHERE request_key = ?",
            )
            .bind(&key.0)
            .fetch_optional(&mut *connection)
            .await?;
            if let Some((principal, library)) = existing {
                let scope = scope(principal, library)?;
                let intact: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM authority_principals AS p
                     JOIN authority_libraries AS l ON l.id = ? WHERE p.id = ?)",
                )
                .bind(library)
                .bind(principal)
                .fetch_one(connection)
                .await?;
                return if intact {
                    Ok(AuthorityOutcome::Provisioned(scope))
                } else {
                    Err(AuthorityError::Integrity)
                };
            }
            let principal = sqlx::query("INSERT INTO authority_principals DEFAULT VALUES")
                .execute(&mut *connection)
                .await?
                .last_insert_rowid();
            let library = sqlx::query("INSERT INTO authority_libraries DEFAULT VALUES")
                .execute(&mut *connection)
                .await?
                .last_insert_rowid();
            let scope = scope(principal, library)?;
            sqlx::query("INSERT INTO authority_grants VALUES (?, ?, ?)")
                .bind(principal)
                .bind(library)
                .bind(action_code(Action::ReadCatalogue))
                .execute(&mut *connection)
                .await?;
            sqlx::query("INSERT INTO authority_provisioning VALUES (?, ?, ?)")
                .bind(&key.0)
                .bind(principal)
                .bind(library)
                .execute(connection)
                .await?;
            Ok(AuthorityOutcome::Provisioned(scope))
        }
        AuthorityOperation::Grant {
            principal,
            library,
            action,
        } => {
            let principal = local_id(principal.0).ok_or(AuthorityError::Integrity)?;
            let library = local_id(library.0).ok_or(AuthorityError::Integrity)?;
            let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM authority_principals WHERE id=?) AND EXISTS(SELECT 1 FROM authority_libraries WHERE id=?)")
                .bind(principal).bind(library).fetch_one(&mut *connection).await?;
            if !exists {
                return Ok(AuthorityOutcome::Granted(false));
            }
            let changed = sqlx::query("INSERT INTO authority_grants(principal_id,library_id,action) VALUES(?,?,?) ON CONFLICT(principal_id,library_id,action) DO NOTHING")
                .bind(principal).bind(library).bind(action_code(action)).execute(&mut *connection).await?.rows_affected();
            let present: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM authority_grants WHERE principal_id=? AND library_id=? AND action=?)")
                .bind(principal).bind(library).bind(action_code(action)).fetch_one(connection).await?;
            if changed > 1 || !present {
                return Err(AuthorityError::Integrity);
            }
            Ok(AuthorityOutcome::Granted(changed == 1))
        }
        AuthorityOperation::Revoke {
            principal,
            library,
            action,
        } => {
            let removed = sqlx::query(
                "DELETE FROM authority_grants WHERE principal_id = ? AND library_id = ? AND action = ?",
            )
            .bind(local_id(principal.0).ok_or(AuthorityError::Integrity)?)
            .bind(local_id(library.0).ok_or(AuthorityError::Integrity)?)
            .bind(action_code(action))
            .execute(connection)
            .await?
            .rows_affected();
            Ok(AuthorityOutcome::Revoked(removed == 1))
        }
        AuthorityOperation::Check { .. } => Err(AuthorityError::Integrity),
    }
}
