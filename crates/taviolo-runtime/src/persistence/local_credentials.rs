//! Private current credential transactions; no plaintext password enters SQLite.

use crate::credentials::{
    Candidate, CredentialError, CredentialOperation, CredentialOutcome, CredentialStatus, Verifier,
};
use sqlx::{Connection, SqliteConnection};

async fn known(connection: &mut SqliteConnection, principal: i64) -> Result<(), CredentialError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM authority_principals WHERE id=?)")
            .bind(principal)
            .fetch_one(connection)
            .await?;
    if exists {
        Ok(())
    } else {
        Err(CredentialError::NotFound)
    }
}

pub(super) async fn apply(
    connection: &mut SqliteConnection,
    operation: CredentialOperation,
) -> Result<CredentialOutcome, CredentialError> {
    match operation {
        CredentialOperation::AnyActive => {
            let active = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_password_credentials WHERE hash_schema=1 AND password_hash IS NOT NULL)").fetch_one(connection).await?;
            Ok(CredentialOutcome::ActivePresent(active))
        }
        CredentialOperation::Find { name } => {
            let row: Option<(i64, i64, i64, String)> = sqlx::query_as("SELECT principal_id, revision, hash_schema, password_hash FROM local_password_credentials WHERE login_name=? AND password_hash IS NOT NULL")
                .bind(&name.0).fetch_optional(connection).await?;
            let candidate = row
                .map(|(principal, revision, schema, hash)| {
                    let verifier = Verifier::stored(hash)?;
                    if principal <= 0 || revision <= 0 || schema != 1 {
                        return Err(CredentialError::Integrity);
                    }
                    Ok(Candidate {
                        principal,
                        revision,
                        verifier,
                    })
                })
                .transpose()?;
            Ok(CredentialOutcome::Candidate(candidate))
        }
        CredentialOperation::Confirm {
            principal,
            revision,
        } => {
            let current = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_password_credentials WHERE principal_id=? AND revision=? AND hash_schema=1 AND password_hash IS NOT NULL)")
                .bind(principal).bind(revision).fetch_one(connection).await?;
            Ok(CredentialOutcome::Confirmed(current))
        }
        CredentialOperation::Inspect { principal } => {
            known(connection, principal).await?;
            let row: Option<(i64, bool)> = sqlx::query_as("SELECT revision, password_hash IS NOT NULL FROM local_password_credentials WHERE principal_id=?")
                .bind(principal).fetch_optional(connection).await?;
            let status = row
                .map(|(revision, enabled)| {
                    if revision <= 0 {
                        return Err(CredentialError::Integrity);
                    }
                    Ok(CredentialStatus {
                        revision: revision as u64,
                        enabled,
                    })
                })
                .transpose()?;
            Ok(CredentialOutcome::Status(status))
        }
        change => {
            let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
            let outcome = apply_change(&mut transaction, change).await;
            match outcome {
                Ok(value) => {
                    transaction
                        .commit()
                        .await
                        .map_err(|_| CredentialError::OutcomeUnknown)?;
                    Ok(value)
                }
                Err(error) => {
                    transaction
                        .rollback()
                        .await
                        .map_err(|_| CredentialError::OutcomeUnknown)?;
                    Err(error)
                }
            }
        }
    }
}

async fn apply_change(
    connection: &mut SqliteConnection,
    operation: CredentialOperation,
) -> Result<CredentialOutcome, CredentialError> {
    match operation {
        CredentialOperation::Set {
            principal,
            name,
            expected,
            verifier,
        } => {
            known(connection, principal).await?;
            let current: Option<(String, i64)> = sqlx::query_as(
                "SELECT login_name, revision FROM local_password_credentials WHERE principal_id=?",
            )
            .bind(principal)
            .fetch_optional(&mut *connection)
            .await?;
            let target = expected
                .checked_add(1)
                .ok_or(CredentialError::InvalidRequest)?;
            match current {
                Some((binding, revision)) if binding == name.0 && revision == expected => {
                    let changed = sqlx::query("UPDATE local_password_credentials SET revision=?, password_hash=? WHERE principal_id=? AND revision=?")
                        .bind(target).bind(verifier.encoded()).bind(principal).bind(expected).execute(connection).await?;
                    if changed.rows_affected() != 1 {
                        return Err(CredentialError::Integrity);
                    }
                }
                None if expected == 0 => {
                    let reserved: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM local_password_credentials WHERE login_name=?)").bind(&name.0).fetch_one(&mut *connection).await?;
                    if reserved {
                        return Err(CredentialError::Conflict);
                    }
                    let changed = sqlx::query("INSERT INTO local_password_credentials (principal_id,login_name,revision,hash_schema,password_hash) VALUES (?,?,1,1,?)")
                        .bind(principal).bind(&name.0).bind(verifier.encoded()).execute(connection).await?;
                    if changed.rows_affected() != 1 {
                        return Err(CredentialError::Integrity);
                    }
                }
                _ => return Err(CredentialError::Conflict),
            }
            Ok(CredentialOutcome::Status(Some(CredentialStatus {
                revision: target as u64,
                enabled: true,
            })))
        }
        CredentialOperation::Revoke {
            principal,
            expected,
        } => {
            known(connection, principal).await?;
            let current: Option<(i64, bool)> = sqlx::query_as("SELECT revision, password_hash IS NOT NULL FROM local_password_credentials WHERE principal_id=?").bind(principal).fetch_optional(&mut *connection).await?;
            let (revision, enabled) = current.ok_or(CredentialError::NotFound)?;
            if revision != expected {
                return Err(CredentialError::Conflict);
            }
            let revision = if enabled {
                let next = revision
                    .checked_add(1)
                    .ok_or(CredentialError::InvalidRequest)?;
                let changed = sqlx::query("UPDATE local_password_credentials SET password_hash=NULL, revision=? WHERE principal_id=? AND revision=?")
                    .bind(next).bind(principal).bind(revision).execute(connection).await?;
                if changed.rows_affected() != 1 {
                    return Err(CredentialError::Integrity);
                }
                next
            } else {
                revision
            };
            Ok(CredentialOutcome::Status(Some(CredentialStatus {
                revision: revision as u64,
                enabled: false,
            })))
        }
        _ => Err(CredentialError::Integrity),
    }
}
