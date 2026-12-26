use sqlx::{ConnectOptions, Connection};
use std::error::Error;
use std::io::{self, Read};
use std::num::NonZeroU16;
use taviolo_core::security::{Action, PrincipalId};
use taviolo_runtime::credentials::{CredentialError, CredentialService, LoginName, Password};
use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};
use taviolo_runtime::persistence::store::StoreOwner;
use taviolo_runtime::persistence::{StateAuthority, prepare_database};

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn password(value: &str) -> Password {
    Password::new(value.as_bytes().to_vec()).unwrap()
}
fn login(value: &str) -> LoginName {
    LoginName::parse(value).unwrap()
}
fn setup(root: &std::path::Path) -> (StoreOwner, CredentialService, PrincipalId) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("credential-test").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(8).unwrap()).unwrap();
    let service = CredentialService::new(owner.client(), NonZeroU16::new(2).unwrap()).unwrap();
    (owner, service, scope.principal)
}

fn fixture(root: &std::path::Path, sql: &'static str) {
    let authority = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
}

#[test]
fn set_authenticate_reopen_and_wrong_or_unknown_login_are_distinct_from_grants() {
    let root = tempfile::tempdir().unwrap();
    let (owner, service, principal) = setup(root.path());
    let name = login("local-user");
    block_on(async {
        assert!(service.inspect_password(principal).await.unwrap().is_none());
        let status = service
            .set_password(principal, &name, 0, password("synthetic first passphrase"))
            .await
            .unwrap();
        assert_eq!((status.revision, status.enabled), (1, true));
        assert!(
            service
                .authenticate(&name, password("wrong passphrase"))
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            service
                .authenticate(&login("unknown"), password("taviolo unavailable principal"))
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            service
                .authenticate(&login("LOCAL-USER"), password("synthetic first passphrase"))
                .await
                .unwrap()
                .is_none()
        );
        let identity = service
            .authenticate(&name, password("synthetic first passphrase"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(identity.principal(), principal);
        assert_eq!(identity.revision(), 1);
        assert!(service.is_current(&identity).await.unwrap());
        owner.shutdown().await.unwrap();
    });
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(4).unwrap()).unwrap();
    let service = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            service
                .authenticate(&name, password("synthetic first passphrase"))
                .await
                .unwrap()
                .unwrap()
                .principal(),
            principal
        );
        owner.shutdown().await.unwrap();
    });
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
    for path in [
        root.path().join("state.sqlite3"),
        root.path().join("state.sqlite3-wal"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            assert!(
                !bytes
                    .windows(b"synthetic first passphrase".len())
                    .any(|part| part == b"synthetic first passphrase")
            );
        }
    }
}

#[test]
fn reset_revoke_and_reenable_never_restore_an_older_verified_revision() {
    let root = tempfile::tempdir().unwrap();
    let (owner, service, principal) = setup(root.path());
    let name = login("rotating");
    block_on(async {
        service
            .set_password(principal, &name, 0, password("synthetic old passphrase"))
            .await
            .unwrap();
        let old = service
            .authenticate(&name, password("synthetic old passphrase"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            service
                .set_password(principal, &name, 1, password("synthetic new passphrase"))
                .await
                .unwrap()
                .revision,
            2
        );
        assert!(!service.is_current(&old).await.unwrap());
        assert!(
            service
                .authenticate(&name, password("synthetic old passphrase"))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            service
                .set_password(principal, &name, 1, password("stale attempt"))
                .await,
            Err(CredentialError::Conflict)
        );
        let current = service
            .authenticate(&name, password("synthetic new passphrase"))
            .await
            .unwrap()
            .unwrap();
        let revoked = service.revoke_password(principal, 2).await.unwrap();
        assert_eq!((revoked.revision, revoked.enabled), (3, false));
        assert_eq!(
            service.revoke_password(principal, 3).await.unwrap(),
            revoked
        );
        assert!(!service.is_current(&current).await.unwrap());
        assert!(
            service
                .authenticate(&name, password("synthetic new passphrase"))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            service
                .set_password(principal, &name, 3, password("synthetic new passphrase"))
                .await
                .unwrap()
                .revision,
            4
        );
        assert!(!service.is_current(&current).await.unwrap());
        assert_eq!(
            service
                .authenticate(&name, password("synthetic new passphrase"))
                .await
                .unwrap()
                .unwrap()
                .revision(),
            4
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn bindings_are_unique_immutable_and_do_not_restore_revoked_data_permissions() {
    let root = tempfile::tempdir().unwrap();
    let first =
        provision_local_scope(root.path(), &ProvisioningKey::parse("first").unwrap()).unwrap();
    let second =
        provision_local_scope(root.path(), &ProvisioningKey::parse("second").unwrap()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(4).unwrap()).unwrap();
    let client = owner.client();
    let service = CredentialService::new(client.clone(), NonZeroU16::new(1).unwrap()).unwrap();
    let name = login("reserved");
    block_on(async {
        service
            .set_password(first.principal, &name, 0, password("synthetic passphrase"))
            .await
            .unwrap();
        assert_eq!(
            service
                .set_password(second.principal, &name, 0, password("other passphrase"))
                .await,
            Err(CredentialError::Conflict)
        );
        assert_eq!(
            service
                .set_password(
                    first.principal,
                    &login("renamed"),
                    1,
                    password("other passphrase")
                )
                .await,
            Err(CredentialError::Conflict)
        );
        assert!(
            client
                .revoke_local_grant(first.principal, first.library, Action::ReadCatalogue)
                .await
                .unwrap()
        );
        assert!(
            service
                .authenticate(&name, password("synthetic passphrase"))
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            !client
                .check_local_authority(first.principal, first.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        service.revoke_password(first.principal, 1).await.unwrap();
        assert_eq!(
            service
                .set_password(second.principal, &name, 0, password("other passphrase"))
                .await,
            Err(CredentialError::Conflict)
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn secret_input_bounds_and_diagnostics_never_retain_raw_values_or_sources() {
    assert_eq!(
        Password::new(Vec::new()).unwrap_err(),
        CredentialError::InvalidPassword
    );
    assert_eq!(
        Password::new(vec![b'x'; 1025]).unwrap_err(),
        CredentialError::InvalidPassword
    );
    assert!(Password::new(vec![b'x'; 1024]).is_ok());
    assert!(Password::from_reader(&b"  synthetic value  \r\n"[..]).is_ok());
    assert!(Password::from_reader(&b"a\nb"[..]).is_err());
    assert!(Password::from_reader(&vec![b'x'; 1027][..]).is_err());
    assert!(LoginName::parse("bad/name").is_err());
    assert!(LoginName::parse("bad\0name").is_err());
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("sensitive-reader-detail"))
        }
    }
    let error = Password::from_reader(Broken).unwrap_err();
    assert!(error.source().is_none());
    assert!(!format!("{error} {error:?}").contains("sensitive-reader-detail"));
    assert!(
        !format!("{:?}", password("sensitive-private-value")).contains("sensitive-private-value")
    );
    assert!(!format!("{:?}", login("private-login")).contains("private-login"));
}

#[test]
fn invalid_requests_and_missing_principals_do_not_create_credentials() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(4).unwrap()).unwrap();
    assert!(matches!(
        CredentialService::new(owner.client(), NonZeroU16::new(17).unwrap()),
        Err(CredentialError::InvalidLimit)
    ));
    let service = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            service
                .set_password(PrincipalId(0), &login("user"), 0, password("value"))
                .await,
            Err(CredentialError::InvalidRequest)
        );
        assert_eq!(
            service
                .set_password(
                    PrincipalId(1),
                    &login("user"),
                    i64::MAX as u64,
                    password("value")
                )
                .await,
            Err(CredentialError::InvalidRequest)
        );
        assert_eq!(
            service
                .set_password(PrincipalId(999), &login("user"), 0, password("value"))
                .await,
            Err(CredentialError::NotFound)
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn store_shutdown_denies_credentials_without_an_unlocked_database_fallback() {
    let root = tempfile::tempdir().unwrap();
    let (owner, service, principal) = setup(root.path());
    block_on(owner.shutdown()).unwrap();
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        assert_eq!(
            service.inspect_password(principal).await,
            Err(CredentialError::Unavailable)
        );
        assert!(matches!(
            service
                .authenticate(&login("user"), password("value"))
                .await,
            Err(CredentialError::Unavailable)
        ));
    });
}

#[test]
fn an_ignored_update_cannot_report_a_successful_password_change() {
    let root = tempfile::tempdir().unwrap();
    let (owner, service, principal) = setup(root.path());
    let name = login("ignored-update");
    block_on(service.set_password(principal, &name, 0, password("synthetic original"))).unwrap();
    block_on(owner.shutdown()).unwrap();
    fixture(
        root.path(),
        "CREATE TRIGGER fixture_ignore BEFORE UPDATE ON local_password_credentials BEGIN SELECT RAISE(IGNORE); END;",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(4).unwrap()).unwrap();
    let service = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            service
                .set_password(principal, &name, 1, password("synthetic replacement"))
                .await,
            Err(CredentialError::Integrity)
        );
        assert_eq!(
            service
                .inspect_password(principal)
                .await
                .unwrap()
                .unwrap()
                .revision,
            1
        );
        assert!(
            service
                .authenticate(&name, password("synthetic original"))
                .await
                .unwrap()
                .is_some()
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn failed_statements_and_deferred_commit_are_safe_to_inspect_after_closure() {
    for commit_failure in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (owner, service, principal) = setup(root.path());
        let name = login("transactional");
        block_on(service.set_password(principal, &name, 0, password("synthetic original")))
            .unwrap();
        block_on(owner.shutdown()).unwrap();
        fixture(
            root.path(),
            if commit_failure {
                "CREATE TABLE fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE fixture_child(id INTEGER REFERENCES fixture_parent(id) DEFERRABLE INITIALLY DEFERRED);
             CREATE TRIGGER fixture_failure AFTER UPDATE ON local_password_credentials BEGIN INSERT INTO fixture_child VALUES (999); END;"
            } else {
                "CREATE TRIGGER fixture_failure BEFORE UPDATE ON local_password_credentials BEGIN SELECT RAISE(ABORT, 'sensitive-storage-detail'); END;"
            },
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(4).unwrap()).unwrap();
        let service = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
        block_on(async {
            let error = service
                .set_password(principal, &name, 1, password("synthetic changed"))
                .await
                .unwrap_err();
            assert_eq!(
                error,
                if commit_failure {
                    CredentialError::OutcomeUnknown
                } else {
                    CredentialError::Storage
                }
            );
            assert!(error.source().is_none());
            assert!(!format!("{error:?} {error}").contains("sensitive-storage-detail"));
            assert_eq!(
                service
                    .inspect_password(principal)
                    .await
                    .unwrap()
                    .unwrap()
                    .revision,
                1
            );
            assert!(
                service
                    .authenticate(&name, password("synthetic original"))
                    .await
                    .unwrap()
                    .is_some()
            );
            owner.shutdown().await.unwrap();
        });
        fixture(root.path(), "DROP TRIGGER fixture_failure;");
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(4).unwrap()).unwrap();
        let service = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
        block_on(async {
            assert_eq!(
                service
                    .set_password(principal, &name, 1, password("synthetic changed"))
                    .await
                    .unwrap()
                    .revision,
                2
            );
            owner.shutdown().await.unwrap();
        });
    }
}

#[test]
fn malformed_stored_verifier_is_not_treated_as_a_wrong_password() {
    let root = tempfile::tempdir().unwrap();
    let (owner, service, principal) = setup(root.path());
    let name = login("malformed");
    block_on(service.set_password(principal, &name, 0, password("synthetic original"))).unwrap();
    block_on(owner.shutdown()).unwrap();
    fixture(
        root.path(),
        "UPDATE local_password_credentials SET revision=revision+1,password_hash='invalid synthetic PHC representation';",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(4).unwrap()).unwrap();
    let service = CredentialService::new(owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
    block_on(async {
        assert!(matches!(
            service
                .authenticate(&name, password("synthetic original"))
                .await,
            Err(CredentialError::Integrity)
        ));
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn stored_scheme_one_remains_compatible_with_the_pinned_facade() {
    // Synthetic interop fixture, never an installation credential.
    let fixture = "$argon2id$v=19$m=19456,t=2,p=1$tnojqidgymg5+lt55ti53A$f23CrUqUoYHZnG6skKMuSU27sA2WEvmpwTCKpUeEkMM";
    assert_eq!(password_auth::is_hash_obsolete(fixture), Ok(false));
    assert!(password_auth::verify_password(b"synthetic password fixture", fixture).is_ok());
    assert!(password_auth::verify_password(b"wrong fixture", fixture).is_err());
}

#[test]
fn schema_fences_replacement_binding_reassignment_and_revision_reset() {
    let root = tempfile::tempdir().unwrap();
    let second =
        provision_local_scope(root.path(), &ProvisioningKey::parse("second").unwrap()).unwrap();
    let (owner, service, principal) = setup(root.path());
    block_on(service.set_password(
        principal,
        &login("reserved"),
        0,
        password("synthetic schema passphrase"),
    ))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        for sql in [
            "DELETE FROM local_password_credentials",
            "UPDATE local_password_credentials SET revision=revision+2",
            "UPDATE local_password_credentials SET login_name='reassigned',revision=revision+1",
            "UPDATE local_password_credentials SET hash_schema=2,revision=revision+1",
            "INSERT OR REPLACE INTO local_password_credentials SELECT principal_id,login_name,1,1,password_hash FROM local_password_credentials",
        ] {
            assert!(
                sqlx::raw_sql(sql).execute(&mut connection).await.is_err(),
                "invalid credential transition succeeded"
            );
        }
        assert!(
            sqlx::query("UPDATE local_password_credentials SET principal_id=?,revision=revision+1")
                .bind(second.principal.0 as i64)
                .execute(&mut connection)
                .await
                .is_err()
        );
        assert!(sqlx::query("INSERT OR REPLACE INTO local_password_credentials SELECT ?,login_name,1,1,password_hash FROM local_password_credentials").bind(second.principal.0 as i64).execute(&mut connection).await.is_err());
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM local_password_credentials WHERE revision=1 AND login_name='reserved'").fetch_one(&mut connection).await.unwrap();
        assert_eq!(rows, 1);
        connection.close().await.unwrap();
    });
}

#[test]
fn verified_identity_is_bound_to_its_service_context_not_an_equal_local_id() {
    let left = tempfile::tempdir().unwrap();
    let right = tempfile::tempdir().unwrap();
    let (left_owner, left_service, left_principal) = setup(left.path());
    let (right_owner, right_service, right_principal) = setup(right.path());
    assert_eq!(left_principal, right_principal);
    let name = login("same-local-name");
    block_on(async {
        left_service
            .set_password(
                left_principal,
                &name,
                0,
                password("synthetic left password"),
            )
            .await
            .unwrap();
        right_service
            .set_password(
                right_principal,
                &name,
                0,
                password("synthetic right password"),
            )
            .await
            .unwrap();
        let identity = left_service
            .authenticate(&name, password("synthetic left password"))
            .await
            .unwrap()
            .unwrap();
        assert!(left_service.clone().is_current(&identity).await.unwrap());
        assert!(!right_service.is_current(&identity).await.unwrap());
        let replacement_service =
            CredentialService::new(left_owner.client(), NonZeroU16::new(1).unwrap()).unwrap();
        assert!(!replacement_service.is_current(&identity).await.unwrap());
        left_owner.shutdown().await.unwrap();
        right_owner.shutdown().await.unwrap();
    });
}
