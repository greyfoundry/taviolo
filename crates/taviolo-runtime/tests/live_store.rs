use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::{ConnectOptions, Connection, SqlStr};
use std::error::Error;
use std::num::NonZeroU16;
use std::path::Path;
use taviolo_core::policy::ProfileError;
use taviolo_core::security::{Action, LibraryId, PrincipalId};
use taviolo_runtime::persistence::local_authority::{ProvisioningKey, provision_local_scope};
use taviolo_runtime::persistence::local_profiles::{ProfileKey, ProfileStoreError};
use taviolo_runtime::persistence::store::{RequestError, StoreError, StoreOwner};
use taviolo_runtime::persistence::{OwnershipError, StateAuthority, prepare_database};

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn open(root: &Path) -> StoreOwner {
    StoreOwner::open(root, NonZeroU16::new(4).unwrap()).unwrap()
}

fn key(value: &str) -> ProvisioningKey {
    ProvisioningKey::parse(value).unwrap()
}

#[test]
fn installation_owns_idle_root_and_preserves_exact_grants_across_clients() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = open(root.path());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    assert!(matches!(
        StoreOwner::open(root.path(), NonZeroU16::new(1).unwrap()),
        Err(StoreError::Ownership)
    ));
    let client = owner.client();
    let second = client.clone();
    block_on(async {
        let one = client.provision_local_scope(&key("one")).await.unwrap();
        let two = second.provision_local_scope(&key("two")).await.unwrap();
        assert_ne!(one, two);
        assert!(
            second
                .check_local_authority(one.principal, one.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        assert!(
            !client
                .check_local_authority(one.principal, two.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        assert!(
            !client
                .check_local_authority(one.principal, one.library, Action::CreateJob, true)
                .await
                .unwrap()
        );
        assert!(
            client
                .revoke_local_grant(one.principal, one.library, Action::ReadCatalogue)
                .await
                .unwrap()
        );
        assert_eq!(
            second.provision_local_scope(&key("one")).await.unwrap(),
            one
        );
        assert!(
            !second
                .check_local_authority(one.principal, one.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        assert!(
            !second
                .revoke_local_grant(one.principal, one.library, Action::ReadCatalogue)
                .await
                .unwrap()
        );
        assert!(
            second
                .check_local_authority(two.principal, two.library, Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        owner.shutdown().await.unwrap();
    });
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn profiles_use_shared_validation_immutable_retry_and_current_ceiling() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = open(root.path());
    let client = owner.client();
    block_on(async {
        let scope = client
            .provision_local_scope(&key("profiles"))
            .await
            .unwrap();
        let profile = ProfileKey::parse("balanced").unwrap();
        let first = client
            .revise_local_profile(scope.library, &profile, 0, 3)
            .await
            .unwrap();
        let later = client
            .revise_local_profile(scope.library, &profile, 1, 5)
            .await
            .unwrap();
        assert_eq!(later.revision, 2);
        assert_eq!(
            client
                .revise_local_profile(scope.library, &profile, 0, 3)
                .await
                .unwrap(),
            first
        );
        assert_eq!(
            client
                .revise_local_profile(scope.library, &profile, 0, 4)
                .await,
            Err(RequestError::Operation(ProfileStoreError::Conflict))
        );
        let explained = client
            .explain_local_profile(scope.library, &profile, 1, Some(2), 4)
            .await
            .unwrap();
        assert_eq!(explained.snapshot, first);
        assert_eq!(explained.effective_parallelism.get(), 2);
        assert_eq!(
            client
                .explain_local_profile(scope.library, &profile, 2, None, 4)
                .await,
            Err(RequestError::Operation(ProfileStoreError::Policy(
                ProfileError::ExceedsCeiling {
                    requested: 5,
                    ceiling: 4
                }
            )))
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn explicit_shutdown_releases_before_return_and_stale_client_cannot_write() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = open(root.path());
    let client = owner.client();
    block_on(owner.shutdown()).unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    assert!(matches!(
        block_on(client.provision_local_scope(&key("stale"))),
        Err(RequestError::Unavailable)
    ));
    drop(guard);
    let result = provision_local_scope(root.path(), &key("fresh")).unwrap();
    assert_eq!(result.principal.0, 1);
}

#[test]
fn unpolled_mutation_does_not_create_a_scope() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = open(root.path());
    let client = owner.client();
    let request_key = key("not-admitted");
    let unpolled = client.provision_local_scope(&request_key);
    drop(unpolled);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(
        provision_local_scope(root.path(), &key("first"))
            .unwrap()
            .principal
            .0,
        1
    );
}

#[test]
fn missing_database_is_not_created_and_startup_releases_root() {
    let root = tempfile::tempdir().unwrap();
    assert!(matches!(
        StoreOwner::open(root.path(), NonZeroU16::new(1).unwrap()),
        Err(StoreError::Storage)
    ));
    assert!(!root.path().join("state.sqlite3").exists());
    let _guard = StateAuthority::try_acquire(root.path()).unwrap();
}

#[test]
fn pending_history_is_rejected_without_migration_or_lost_ownership() {
    let root = tempfile::tempdir().unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(root.path().join("state.sqlite3"))
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        let history = vec![
            Migration::new(
                1,
                "database identity".into(),
                MigrationType::Simple,
                SqlStr::from_static(include_str!("../migrations/0001_database_identity.sql")),
                false,
            ),
            Migration::new(
                2,
                "local authority".into(),
                MigrationType::Simple,
                SqlStr::from_static(include_str!("../migrations/0002_local_authority.sql")),
                false,
            ),
        ];
        Migrator::with_migrations(history)
            .run(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
    });
    assert!(matches!(
        StoreOwner::open(root.path(), NonZeroU16::new(1).unwrap()),
        Err(StoreError::Integrity)
    ));
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let version: i64 = sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(version, 2);
        connection.close().await.unwrap();
    });
    drop(guard);
    prepare_database(root.path()).unwrap();
    block_on(open(root.path()).shutdown()).unwrap();
}

#[test]
fn domain_failures_are_redacted_and_do_not_poison_the_owner() {
    let root = tempfile::tempdir().unwrap();
    prepare_database(root.path()).unwrap();
    let owner = open(root.path());
    let client = owner.client();
    block_on(async {
        assert!(
            !client
                .check_local_authority(PrincipalId(0), LibraryId(1), Action::ReadCatalogue, true)
                .await
                .unwrap()
        );
        assert!(
            !client
                .check_local_authority(PrincipalId(1), LibraryId(1), Action::ReadCatalogue, false)
                .await
                .unwrap()
        );
        let profile = ProfileKey::parse("private-profile-name").unwrap();
        let error = client
            .revise_local_profile(LibraryId(0), &profile, 0, 1)
            .await
            .unwrap_err();
        assert_eq!(
            error,
            RequestError::Operation(ProfileStoreError::InvalidRequest)
        );
        assert!(error.source().is_none());
        let diagnostic = format!("{error} {error:?}");
        assert!(!diagnostic.contains("private-profile-name"));
        assert!(!diagnostic.contains(root.path().to_str().unwrap()));
        assert_eq!(
            client
                .explain_local_profile(LibraryId(1), &profile, 1, None, 5)
                .await,
            Err(RequestError::Operation(ProfileStoreError::NotFound))
        );
        assert!(
            client
                .provision_local_scope(&key("after-errors"))
                .await
                .is_ok()
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn independent_installations_have_independent_owners_and_clients() {
    let left = tempfile::tempdir().unwrap();
    let right = tempfile::tempdir().unwrap();
    prepare_database(left.path()).unwrap();
    prepare_database(right.path()).unwrap();
    let one = open(left.path());
    let two = open(right.path());
    let client = two.client();
    block_on(async {
        one.shutdown().await.unwrap();
        let _free_left = StateAuthority::try_acquire(left.path()).unwrap();
        assert!(matches!(
            StateAuthority::try_acquire(right.path()),
            Err(OwnershipError::AlreadyOwned)
        ));
        assert!(
            client
                .provision_local_scope(&key("right-only"))
                .await
                .is_ok()
        );
        two.shutdown().await.unwrap();
    });
}
