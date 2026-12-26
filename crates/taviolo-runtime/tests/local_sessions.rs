use std::{num::NonZeroU16, time::Duration};
use taviolo_core::security::Action;
use taviolo_runtime::credentials::sessions::{SessionError, SessionService, SessionToken};
use taviolo_runtime::credentials::{CredentialService, LoginName, Password};
use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};
use taviolo_runtime::persistence::store::StoreOwner;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn password() -> Password {
    Password::new(b"synthetic session passphrase".to_vec()).unwrap()
}
fn name() -> LoginName {
    LoginName::parse("session-user").unwrap()
}
fn setup(
    root: &std::path::Path,
) -> (
    StoreOwner,
    CredentialService,
    SessionService,
    taviolo_core::security::PrincipalId,
) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("session-fixture").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(8).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
    block_on(credentials.set_password(scope.principal, &name(), 0, password())).unwrap();
    let sessions = SessionService::new(credentials.clone(), Duration::from_secs(3600)).unwrap();
    (owner, credentials, sessions, scope.principal)
}

#[test]
fn actual_login_persists_and_current_grants_remain_separate() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("session-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
    let sessions = SessionService::new(credentials.clone(), Duration::from_secs(3600)).unwrap();
    let token = block_on(async {
        credentials
            .set_password(scope.principal, &name(), 0, password())
            .await
            .unwrap();
        assert!(
            sessions
                .login(&name(), Password::new(b"wrong".to_vec()).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        let token = sessions.login(&name(), password()).await.unwrap().unwrap();
        let current = sessions.resume(&token).await.unwrap().unwrap();
        assert_eq!(current.principal(), scope.principal);
        assert_eq!(current.revision(), 1);
        assert!(sessions.is_current(&current).await.unwrap());
        assert!(
            sessions
                .check_permission(&current, scope.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        assert!(
            !sessions
                .check_permission(&current, scope.library, Action::ReadCatalogue, false)
                .await
                .unwrap()
        );
        assert!(
            !sessions
                .check_permission(&current, scope.library, Action::CreateJob, true)
                .await
                .unwrap()
        );
        owner
            .client()
            .revoke_local_grant(scope.principal, scope.library, Action::ReadCatalogue)
            .await
            .unwrap();
        assert!(
            !sessions
                .check_permission(&current, scope.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        owner.shutdown().await.unwrap();
        token
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let credentials = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    let sessions = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
    block_on(async {
        let current = sessions.resume(&token).await.unwrap().unwrap();
        assert_eq!(current.principal(), scope.principal);
        assert!(sessions.is_current(&current).await.unwrap());
        sessions.logout(&token).await.unwrap();
        assert!(sessions.resume(&token).await.unwrap().is_none());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn bearer_and_lifetime_bounds_are_redacted() {
    for value in [
        "",
        "short",
        "AAAAAAAAAAAAAAAAAAAAA=",
        "AAAAAAAAAAAAAAAAAAAAA!",
        "AAAAAAAAAAAAAAAAAAAAAAA",
    ] {
        let error = SessionToken::from_owned(value.into()).unwrap_err();
        assert_eq!(error, SessionError::InvalidToken);
        assert!(!format!("{error:?}").contains(value) || value.is_empty());
    }
    let token = SessionToken::from_owned("AAAAAAAAAAAAAAAAAAAAAA".into()).unwrap();
    assert_eq!(token.expose_secret(), "AAAAAAAAAAAAAAAAAAAAAA");
    assert!(!format!("{token:?}").contains(token.expose_secret()));
}

#[test]
fn reset_revoke_and_reenable_deny_old_observations_and_unissued_proofs() {
    let root = tempfile::tempdir().unwrap();
    let (owner, credentials, sessions, principal) = setup(root.path());
    block_on(async {
        let proof = credentials
            .authenticate(&name(), password())
            .await
            .unwrap()
            .unwrap();
        let token = sessions.issue(&proof).await.unwrap();
        let current = sessions.resume(&token).await.unwrap().unwrap();
        credentials
            .set_password(principal, &name(), 1, password())
            .await
            .unwrap();
        assert_eq!(
            sessions.issue(&proof).await.unwrap_err(),
            SessionError::Inactive
        );
        assert!(!sessions.is_current(&current).await.unwrap());
        assert!(sessions.resume(&token).await.unwrap().is_none());
        let proof = credentials
            .authenticate(&name(), password())
            .await
            .unwrap()
            .unwrap();
        let token = sessions.issue(&proof).await.unwrap();
        credentials.revoke_password(principal, 2).await.unwrap();
        assert_eq!(
            sessions.issue(&proof).await.unwrap_err(),
            SessionError::Inactive
        );
        assert!(sessions.login(&name(), password()).await.unwrap().is_none());
        credentials
            .set_password(principal, &name(), 3, password())
            .await
            .unwrap();
        assert_eq!(
            sessions.issue(&proof).await.unwrap_err(),
            SessionError::Inactive
        );
        assert!(sessions.resume(&token).await.unwrap().is_none());
        let token = sessions.login(&name(), password()).await.unwrap().unwrap();
        assert_eq!(
            sessions.resume(&token).await.unwrap().unwrap().revision(),
            4
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn logout_invalidates_independent_loaded_requests_without_revoking_other_sessions() {
    let root = tempfile::tempdir().unwrap();
    let (owner, _, sessions, _) = setup(root.path());
    block_on(async {
        let token = sessions.login(&name(), password()).await.unwrap().unwrap();
        let other = sessions.login(&name(), password()).await.unwrap().unwrap();
        let first = sessions.resume(&token).await.unwrap().unwrap();
        let second = sessions.resume(&token).await.unwrap().unwrap();
        let expires = first.expires_at_unix_seconds();
        assert!(sessions.is_current(&first).await.unwrap());
        assert_eq!(first.expires_at_unix_seconds(), expires);
        sessions.logout(&token).await.unwrap();
        assert!(!sessions.is_current(&first).await.unwrap());
        assert!(!sessions.is_current(&second).await.unwrap());
        assert!(sessions.resume(&token).await.unwrap().is_none());
        sessions.logout(&token).await.unwrap();
        assert!(sessions.resume(&other).await.unwrap().is_some());
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn observations_are_bound_to_services_but_bearers_can_be_restored_after_replacement() {
    let root = tempfile::tempdir().unwrap();
    let other_root = tempfile::tempdir().unwrap();
    let (owner, credentials, sessions, _) = setup(root.path());
    let (other_owner, _, other, _) = setup(other_root.path());
    let replacement_credentials =
        CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    let replacement =
        SessionService::new(replacement_credentials, Duration::from_secs(3600)).unwrap();
    block_on(async {
        let proof = credentials
            .authenticate(&name(), password())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            other.issue(&proof).await.unwrap_err(),
            SessionError::Inactive
        );
        assert_eq!(
            replacement.issue(&proof).await.unwrap_err(),
            SessionError::Inactive
        );
        let token = sessions.issue(&proof).await.unwrap();
        let current = sessions.resume(&token).await.unwrap().unwrap();
        assert!(!replacement.is_current(&current).await.unwrap());
        assert!(!other.is_current(&current).await.unwrap());
        assert!(other.resume(&token).await.unwrap().is_none());
        assert!(replacement.resume(&token).await.unwrap().is_some());
        assert!(sessions.clone().is_current(&current).await.unwrap());
        assert!(!format!("{current:?}").contains(token.expose_secret()));
        owner.shutdown().await.unwrap();
        other_owner.shutdown().await.unwrap();
    });
}

#[test]
fn retained_per_principal_capacity_never_silently_evicts_active_sessions() {
    let root = tempfile::tempdir().unwrap();
    let (owner, credentials, sessions, _) = setup(root.path());
    block_on(async {
        let proof = credentials
            .authenticate(&name(), password())
            .await
            .unwrap()
            .unwrap();
        let mut tokens = Vec::new();
        for _ in 0..32 {
            tokens.push(sessions.issue(&proof).await.unwrap());
        }
        assert_eq!(
            sessions.issue(&proof).await.unwrap_err(),
            SessionError::Capacity
        );
        assert!(sessions.resume(&tokens[0]).await.unwrap().is_some());
        sessions.logout(&tokens[0]).await.unwrap();
        assert!(sessions.issue(&proof).await.is_ok());
        assert_eq!(sessions.prune().await.unwrap(), 0);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn service_lifetime_bounds_and_closed_store_fail_without_retaining_diagnostics() {
    use std::error::Error;
    let root = tempfile::tempdir().unwrap();
    let (owner, credentials, sessions, _) = setup(root.path());
    for duration in [
        Duration::ZERO,
        Duration::from_millis(1500),
        Duration::from_secs(2_592_001),
        Duration::MAX,
    ] {
        assert!(matches!(
            SessionService::new(credentials.clone(), duration),
            Err(SessionError::InvalidLifetime)
        ));
    }
    assert!(SessionService::new(credentials.clone(), Duration::from_secs(1)).is_ok());
    assert!(SessionService::new(credentials.clone(), Duration::from_secs(2_592_000)).is_ok());
    let token = block_on(sessions.login(&name(), password()))
        .unwrap()
        .unwrap();
    block_on(owner.shutdown()).unwrap();
    let error = block_on(sessions.resume(&token)).unwrap_err();
    assert_eq!(error, SessionError::Unavailable);
    assert!(error.source().is_none());
    assert!(!error.to_string().contains(token.expose_secret()));
    assert!(!root.path().join("unexpected").exists());
}

#[test]
fn statement_and_deferred_commit_errors_cross_actual_session_adapter_with_fixed_diagnostics() {
    use sqlx::{ConnectOptions, Connection};
    use std::error::Error;
    for deferred in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (owner, _, _, _) = setup(root.path());
        block_on(owner.shutdown()).unwrap();
        let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            sqlx::raw_sql(if deferred { "CREATE TABLE fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE fixture_child(id INTEGER REFERENCES fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER fixture_bad_session AFTER INSERT ON local_authenticated_sessions BEGIN INSERT INTO fixture_child VALUES(999); END;" } else { "CREATE TRIGGER fixture_bad_session BEFORE INSERT ON local_authenticated_sessions BEGIN SELECT RAISE(ABORT,'synthetic-session-secret-sentinel'); END;" }).execute(&mut connection).await.unwrap();
            connection.close().await.unwrap();
        });
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let credentials =
            CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
        let service = SessionService::new(credentials, Duration::from_secs(3600)).unwrap();
        block_on(async {
            let error = service.login(&name(), password()).await.unwrap_err();
            assert_eq!(
                error,
                if deferred {
                    SessionError::OutcomeUnknown
                } else {
                    SessionError::Storage
                }
            );
            assert!(error.source().is_none());
            assert!(!format!("{error} {error:?}").contains("sentinel"));
            assert_eq!(service.prune().await.unwrap(), 0);
            owner.shutdown().await.unwrap();
        });
        let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM local_authenticated_sessions")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap();
            assert_eq!(count, 0);
            connection.close().await.unwrap();
        });
    }
}
