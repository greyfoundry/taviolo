//! Fixed authenticated bindings; all calls stay behind the owned typed actor.

use super::local_authority::{self, AuthorityOperation, AuthorityOutcome};
use crate::credentials::sessions::{
    Binding, MAX_LIFETIME, MAX_PRINCIPAL_SESSIONS, MAX_SESSIONS, PRUNE_BATCH, SessionError,
    SessionOperation, SessionOutcome, SessionRow, now,
};
use sqlx::{Connection, SqliteConnection};
use taviolo_core::security::PrincipalId;

// Runs only inside the caller's owned write transaction. The existing session
// check samples current time and checks persisted binding/generation and scope;
// this function does not begin or commit a separate observation transaction.
pub(super) async fn permits(
    connection: &mut SqliteConnection,
    condition: crate::credentials::sessions::SessionCondition,
    library: taviolo_core::security::LibraryId,
    action: taviolo_core::security::Action,
    operator_permits: bool,
) -> Result<bool, SessionError> {
    match apply_at(
        connection,
        SessionOperation::Check {
            id: condition.id,
            binding: condition.binding,
            library,
            action,
            operator_permits,
        },
        now()?,
    )
    .await?
    {
        SessionOutcome::Allowed(value) => Ok(value),
        _ => Err(SessionError::Integrity),
    }
}

pub(super) async fn apply(
    connection: &mut SqliteConnection,
    operation: SessionOperation,
) -> Result<SessionOutcome, SessionError> {
    // Sample decision time after admission, never from caller-controlled input.
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    let outcome = match now() {
        Ok(now) => apply_at(&mut transaction, operation, now).await,
        Err(error) => Err(error),
    };
    match outcome {
        Ok(value) => {
            transaction
                .commit()
                .await
                .map_err(|_| SessionError::OutcomeUnknown)?;
            Ok(value)
        }
        Err(error) => {
            transaction
                .rollback()
                .await
                .map_err(|_| SessionError::OutcomeUnknown)?;
            Err(error)
        }
    }
}

async fn prune_target(
    connection: &mut SqliteConnection,
    id: &str,
    now: i64,
) -> Result<(), SessionError> {
    sqlx::query(
        "DELETE FROM local_authenticated_sessions WHERE session_id=? AND
        (expires_at<=? OR issued_at>? OR NOT EXISTS(SELECT 1 FROM local_password_credentials AS c
        WHERE c.principal_id=local_authenticated_sessions.principal_id
        AND c.revision=local_authenticated_sessions.credential_revision
        AND c.hash_schema=1 AND c.password_hash IS NOT NULL))",
    )
    .bind(id)
    .bind(now)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    let remains: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_authenticated_sessions WHERE session_id=? AND (expires_at<=? OR issued_at>? OR NOT EXISTS(SELECT 1 FROM local_password_credentials AS c WHERE c.principal_id=local_authenticated_sessions.principal_id AND c.revision=local_authenticated_sessions.credential_revision AND c.hash_schema=1 AND c.password_hash IS NOT NULL)))")
        .bind(id).bind(now).bind(now).fetch_one(connection).await?;
    if remains {
        return Err(SessionError::Integrity);
    }
    Ok(())
}
async fn prune(connection: &mut SqliteConnection, now: i64) -> Result<u16, SessionError> {
    let changed = sqlx::query(
        "DELETE FROM local_authenticated_sessions WHERE session_id IN
        (SELECT s.session_id FROM local_authenticated_sessions AS s
         WHERE s.expires_at<=? OR s.issued_at>? OR NOT EXISTS
         (SELECT 1 FROM local_password_credentials AS c WHERE c.principal_id=s.principal_id
         AND c.revision=s.credential_revision AND c.hash_schema=1 AND c.password_hash IS NOT NULL)
         ORDER BY s.expires_at,s.session_id LIMIT ?)",
    )
    .bind(now)
    .bind(now)
    .bind(PRUNE_BATCH)
    .execute(connection)
    .await?;
    let count = changed.rows_affected();
    if count > PRUNE_BATCH as u64 {
        return Err(SessionError::Integrity);
    }
    Ok(count as u16)
}
async fn load(
    connection: &mut SqliteConnection,
    id: &str,
    now: i64,
) -> Result<Option<SessionRow>, SessionError> {
    let row: Option<(String,i64,i64,i64,i64)> = sqlx::query_as("SELECT s.session_id,s.principal_id,s.credential_revision,s.issued_at,s.expires_at FROM local_authenticated_sessions AS s JOIN local_password_credentials AS c ON c.principal_id=s.principal_id AND c.revision=s.credential_revision WHERE s.session_id=? AND s.issued_at<=? AND s.expires_at>? AND c.hash_schema=1 AND c.password_hash IS NOT NULL")
        .bind(id).bind(now).bind(now).fetch_optional(connection).await?;
    row.map(|(id, principal, revision, issued_at, expires_at)| {
        Ok(SessionRow {
            id,
            binding: Binding {
                principal,
                revision,
                issued_at,
                expires_at,
            }
            .validate()?,
        })
    })
    .transpose()
}

async fn apply_at(
    connection: &mut SqliteConnection,
    operation: SessionOperation,
    now: i64,
) -> Result<SessionOutcome, SessionError> {
    if now < 0 {
        return Err(SessionError::Clock);
    }
    match operation {
        SessionOperation::Create(row) => {
            let binding = row.binding.validate()?;
            if binding.issued_at > now
                || binding.expires_at <= now
                || binding.expires_at - binding.issued_at > MAX_LIFETIME
            {
                return Err(SessionError::Inactive);
            }
            let active: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_password_credentials WHERE principal_id=? AND revision=? AND hash_schema=1 AND password_hash IS NOT NULL)")
                .bind(binding.principal).bind(binding.revision).fetch_one(&mut *connection).await?;
            if !active {
                return Err(SessionError::Inactive);
            }
            prune(connection, now).await?;
            let collision: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM local_authenticated_sessions WHERE session_id=?)",
            )
            .bind(&row.id)
            .fetch_one(&mut *connection)
            .await?;
            if collision {
                return Err(SessionError::Collision);
            }
            let total: i64 =
                sqlx::query_scalar("SELECT count(*) FROM local_authenticated_sessions")
                    .fetch_one(&mut *connection)
                    .await?;
            let principal_total: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM local_authenticated_sessions WHERE principal_id=?",
            )
            .bind(binding.principal)
            .fetch_one(&mut *connection)
            .await?;
            if total >= MAX_SESSIONS || principal_total >= MAX_PRINCIPAL_SESSIONS {
                return Err(SessionError::Capacity);
            }
            let changed = sqlx::query("INSERT INTO local_authenticated_sessions (session_id,principal_id,credential_revision,issued_at,expires_at) VALUES (?,?,?,?,?)")
                .bind(row.id).bind(binding.principal).bind(binding.revision).bind(binding.issued_at).bind(binding.expires_at).execute(connection).await?;
            if changed.rows_affected() != 1 {
                return Err(SessionError::Integrity);
            }
            Ok(SessionOutcome::Created)
        }
        SessionOperation::Save(row) => {
            let binding = row.binding.validate()?;
            prune_target(connection, &row.id, now).await?;
            // UPDATE only: a previously loaded request cannot recreate a logout.
            let changed = sqlx::query("UPDATE local_authenticated_sessions SET session_id=session_id WHERE session_id=? AND principal_id=? AND credential_revision=? AND issued_at=? AND expires_at=? AND issued_at<=? AND expires_at>? AND EXISTS(SELECT 1 FROM local_password_credentials AS c WHERE c.principal_id=local_authenticated_sessions.principal_id AND c.revision=local_authenticated_sessions.credential_revision AND c.hash_schema=1 AND c.password_hash IS NOT NULL)")
                .bind(row.id).bind(binding.principal).bind(binding.revision).bind(binding.issued_at).bind(binding.expires_at).bind(now).bind(now).execute(connection).await?;
            if changed.rows_affected() > 1 {
                return Err(SessionError::Integrity);
            }
            Ok(SessionOutcome::Saved(changed.rows_affected() == 1))
        }
        SessionOperation::Load(id) => {
            prune_target(connection, &id, now).await?;
            Ok(SessionOutcome::Record(load(connection, &id, now).await?))
        }
        SessionOperation::Delete(id) => {
            let changed =
                sqlx::query("DELETE FROM local_authenticated_sessions WHERE session_id=?")
                    .bind(&id)
                    .execute(&mut *connection)
                    .await?;
            if changed.rows_affected() > 1 {
                return Err(SessionError::Integrity);
            }
            let remains: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM local_authenticated_sessions WHERE session_id=?)",
            )
            .bind(id)
            .fetch_one(connection)
            .await?;
            if remains {
                return Err(SessionError::Integrity);
            }
            Ok(SessionOutcome::Deleted)
        }
        SessionOperation::Prune => Ok(SessionOutcome::Pruned(prune(connection, now).await?)),
        SessionOperation::Check {
            id,
            binding,
            library,
            action,
            operator_permits,
        } => {
            prune_target(connection, &id, now).await?;
            let Some(row) = load(connection, &id, now).await? else {
                return Ok(SessionOutcome::Allowed(false));
            };
            if row.binding != binding {
                return Ok(SessionOutcome::Allowed(false));
            }
            let Some(check) = AuthorityOperation::check(
                PrincipalId(binding.principal as u128),
                library,
                action,
                operator_permits,
            ) else {
                return Ok(SessionOutcome::Allowed(false));
            };
            match local_authority::apply(connection, check)
                .await
                .map_err(|_| SessionError::Storage)?
            {
                AuthorityOutcome::Allowed(value) => Ok(SessionOutcome::Allowed(value)),
                _ => Err(SessionError::Integrity),
            }
        }
    }
}

#[cfg(test)]
#[path = "session_store_tests.rs"]
mod tests;
