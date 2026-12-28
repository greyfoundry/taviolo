use std::num::NonZeroU16;
use taviolo_core::security::Action;
use taviolo_runtime::persistence::{
    acquisitions::{DiscoverySourceIdentifier, DiscoverySourceNamespace},
    catalogue::{CatalogueError, SourceItemIdentifier},
    local_authority::{ProvisioningKey, provision_local_scope},
    store::{RequestError, StoreOwner},
};
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn provider_item_registration_keeps_one_scoped_logical_item_and_separate_source_provenance() {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("catalogue-source").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let ns = DiscoverySourceNamespace::parse("provider-account").unwrap();
        let a = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("channel-42").unwrap(),
            )
            .await
            .unwrap()
            .source;
        let b = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("playlist-99").unwrap(),
            )
            .await
            .unwrap()
            .source;
        let native = SourceItemIdentifier::parse("provider-video-123").unwrap();
        assert_eq!(
            c.find_source_item(scope.principal, scope.library, true, b.id, &native)
                .await
                .unwrap(),
            None
        );
        let first = c
            .register_source_item(scope.principal, scope.library, true, a.id, &native)
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.identity.item, first.item.id);
        assert_eq!(first.provenance.source, a.id);
        assert_eq!(first.provenance.identity, first.identity.id);
        assert_eq!(
            (first.item.principal, first.item.library),
            (scope.principal, scope.library)
        );
        let elsewhere = c
            .find_source_item(scope.principal, scope.library, true, b.id, &native)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(elsewhere.item, first.item);
        assert_eq!(elsewhere.identity, first.identity);
        assert_eq!(elsewhere.provenance, None);
        let second = c
            .register_source_item(scope.principal, scope.library, true, b.id, &native)
            .await
            .unwrap();
        assert!(!second.replayed);
        assert_eq!(second.item, first.item);
        assert_eq!(second.identity, first.identity);
        assert_eq!(second.provenance.source, b.id);
        let repeated = c
            .register_source_item(scope.principal, scope.library, true, a.id, &native)
            .await
            .unwrap();
        assert!(repeated.replayed);
        assert_eq!(repeated.item, first.item);
        assert_eq!(repeated.identity, first.identity);
        assert_eq!(repeated.provenance, first.provenance);
        assert_eq!(
            c.inspect_content_item(scope.principal, scope.library, true, first.item.id)
                .await
                .unwrap(),
            Some(first.item.clone())
        );
        assert_eq!(
            c.inspect_source_item_identity(scope.principal, scope.library, true, first.identity.id)
                .await
                .unwrap(),
            Some(first.identity.clone())
        );
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.find_source_item(scope.principal, scope.library, true, a.id, &native)
                .await,
            Err(RequestError::Operation(CatalogueError::Denied))
        );
        assert_eq!(
            c.register_source_item(scope.principal, scope.library, true, a.id, &native)
                .await,
            Err(RequestError::Operation(CatalogueError::Denied))
        );
        assert_eq!(
            c.inspect_content_item(scope.principal, scope.library, true, first.item.id)
                .await,
            Err(RequestError::Operation(CatalogueError::Denied))
        );
        assert_eq!(
            c.inspect_source_item_identity(scope.principal, scope.library, true, first.identity.id)
                .await,
            Err(RequestError::Operation(CatalogueError::Denied))
        );
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        let reopened = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let c = reopened.client();
        let recovered = c
            .register_source_item(scope.principal, scope.library, true, a.id, &native)
            .await
            .unwrap();
        assert!(recovered.replayed);
        assert_eq!(recovered.item, first.item);
        assert_eq!(recovered.identity, first.identity);
        assert_eq!(recovered.provenance, first.provenance);
        let found = c
            .find_source_item(scope.principal, scope.library, true, b.id, &native)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.provenance, Some(second.provenance));
        reopened.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn canonical_item_identity_keeps_principal_library_namespace_and_exact_provider_bytes_separate() {
    let root = tempfile::tempdir().unwrap();
    let a = provision_local_scope(root.path(), &ProvisioningKey::parse("catalogue-a").unwrap())
        .unwrap();
    let b = provision_local_scope(root.path(), &ProvisioningKey::parse("catalogue-b").unwrap())
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        for (principal, library) in [
            (a.principal, a.library),
            (b.principal, b.library),
            (b.principal, a.library),
        ] {
            c.grant_local_action(principal, library, Action::CreateJob)
                .await
                .unwrap();
        }
        let ns = DiscoverySourceNamespace::parse("provider-account").unwrap();
        let other = DiscoverySourceNamespace::parse("other-account").unwrap();
        let source = DiscoverySourceIdentifier::parse("source").unwrap();
        let item = SourceItemIdentifier::parse("video-42").unwrap();
        let aa = c
            .register_discovery_source(a.principal, a.library, true, &ns, &source)
            .await
            .unwrap()
            .source;
        let bb = c
            .register_discovery_source(b.principal, b.library, true, &ns, &source)
            .await
            .unwrap()
            .source;
        let shared = c
            .register_discovery_source(b.principal, a.library, true, &ns, &source)
            .await
            .unwrap()
            .source;
        let alternate = c
            .register_discovery_source(a.principal, a.library, true, &other, &source)
            .await
            .unwrap()
            .source;
        let first = c
            .register_source_item(a.principal, a.library, true, aa.id, &item)
            .await
            .unwrap();
        assert_eq!(first.identity.identifier, item);
        assert_eq!(first.identity.namespace, ns);
        let second = c
            .register_source_item(b.principal, b.library, true, bb.id, &item)
            .await
            .unwrap();
        let shared = c
            .register_source_item(b.principal, a.library, true, shared.id, &item)
            .await
            .unwrap();
        let alternate = c
            .register_source_item(a.principal, a.library, true, alternate.id, &item)
            .await
            .unwrap();
        assert_ne!(first.item.id, second.item.id);
        assert_ne!(first.item.id, shared.item.id);
        assert_ne!(first.item.id, alternate.item.id);
        let case = c
            .register_source_item(
                a.principal,
                a.library,
                true,
                aa.id,
                &SourceItemIdentifier::parse("VIDEO-42").unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(case.item.id, first.item.id);
        let composed = c
            .register_source_item(
                a.principal,
                a.library,
                true,
                aa.id,
                &SourceItemIdentifier::parse("é42").unwrap(),
            )
            .await
            .unwrap();
        let decomposed = c
            .register_source_item(
                a.principal,
                a.library,
                true,
                aa.id,
                &SourceItemIdentifier::parse("e\u{301}42").unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(composed.item.id, decomposed.item.id);
        assert_eq!(
            c.inspect_content_item(a.principal, a.library, true, second.item.id)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.inspect_content_item(a.principal, a.library, true, shared.item.id)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.inspect_source_item_identity(a.principal, a.library, true, second.identity.id)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.find_source_item(a.principal, a.library, true, bb.id, &item)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.register_source_item(a.principal, a.library, true, bb.id, &item)
                .await,
            Err(RequestError::Operation(CatalogueError::NotFound))
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn catalogue_identifiers_handles_and_closed_client_refusals_are_bounded_exact_and_value_free() {
    use taviolo_runtime::persistence::catalogue::{ContentItemId, SourceItemIdentityId};
    for value in [0, i64::MAX as u64 + 1, u64::MAX] {
        assert_eq!(
            ContentItemId::from_u64(value),
            Err(CatalogueError::InvalidId)
        );
        assert_eq!(
            SourceItemIdentityId::from_u64(value),
            Err(CatalogueError::InvalidId)
        );
    }
    assert_eq!(
        ContentItemId::from_u64(i64::MAX as u64).unwrap().get(),
        i64::MAX as u64
    );
    for value in [
        "".to_owned(),
        "x".repeat(1025),
        "é".repeat(513),
        " leading".to_owned(),
        "trailing ".to_owned(),
        "line\nbreak".to_owned(),
        "nul\0value".to_owned(),
    ] {
        let error = SourceItemIdentifier::parse(&value).unwrap_err();
        assert_eq!(error, CatalogueError::InvalidIdentifier);
        assert!(std::error::Error::source(&error).is_none());
        assert!(!format!("{error:?} {error}").contains(&value) || value.is_empty());
    }
    for value in [
        "x".repeat(1024),
        "é".repeat(512),
        "opaque identity".to_owned(),
    ] {
        let parsed = SourceItemIdentifier::parse(&value).unwrap();
        assert_eq!(parsed.expose_identifier(), value);
        assert!(!format!("{parsed:?}").contains(&value));
    }
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("closed-catalogue").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        owner.shutdown().await.unwrap();
        let source =
            taviolo_runtime::persistence::acquisitions::DiscoverySourceId::from_u64(1).unwrap();
        let id = SourceItemIdentifier::parse("private-native-id").unwrap();
        assert_eq!(
            c.register_source_item(scope.principal, scope.library, false, source, &id)
                .await,
            Err(RequestError::Operation(CatalogueError::Denied))
        );
        assert_eq!(
            c.find_source_item(scope.principal, scope.library, false, source, &id)
                .await,
            Err(RequestError::Operation(CatalogueError::Denied))
        );
        assert_eq!(
            c.inspect_content_item(
                scope.principal,
                scope.library,
                false,
                ContentItemId::from_u64(1).unwrap()
            )
            .await,
            Err(RequestError::Operation(CatalogueError::Denied))
        );
        assert_eq!(
            c.inspect_source_item_identity(
                scope.principal,
                scope.library,
                false,
                SourceItemIdentityId::from_u64(1).unwrap()
            )
            .await,
            Err(RequestError::Operation(CatalogueError::Denied))
        );
        assert_eq!(
            c.find_source_item(scope.principal, scope.library, true, source, &id)
                .await,
            Err(RequestError::Unavailable)
        );
    });
    assert!(!root.path().join("acquisition.key").exists());
}

fn prepared_fixture() -> (
    tempfile::TempDir,
    taviolo_runtime::persistence::local_authority::ProvisionedScope,
    taviolo_runtime::persistence::acquisitions::DiscoverySourceId,
) {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("catalogue-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let source = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("provider-account").unwrap(),
                &DiscoverySourceIdentifier::parse("fixture-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        owner.shutdown().await.unwrap();
        source
    });
    (root, scope, source)
}
fn fixture_sql(root: &std::path::Path, query: String) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
            .build()
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
}
fn catalogue_counts(root: &std::path::Path) -> (i64, i64, i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let counts=sqlx::query_as("SELECT (SELECT count(*) FROM catalogue_items),(SELECT count(*) FROM catalogue_item_identities),(SELECT count(*) FROM catalogue_source_items),(SELECT count(*) FROM catalogue_fixture_observations),(SELECT count(*) FROM acquisition_jobs)").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        counts
    })
}

#[test]
fn existing_reviewed_identity_alias_is_independent_of_the_logical_item_and_adds_only_source_provenance()
 {
    let (root, scope, source) = prepared_fixture();
    let native = SourceItemIdentifier::parse("primary-provider-id").unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let first = block_on(async {
        let c = owner.client();
        let first = c
            .register_source_item(scope.principal, scope.library, true, source, &native)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        first
    });
    // A valid already-reviewed alias in the stored format; no alias administration API is claimed.
    fixture_sql(root.path(),"INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) SELECT principal_id,library_id,'provider-account','reviewed-provider-id',id,registered_at FROM catalogue_items WHERE id=1".to_owned());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let alias = SourceItemIdentifier::parse("reviewed-provider-id").unwrap();
        let found = c
            .find_source_item(scope.principal, scope.library, true, source, &alias)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.item, first.item);
        assert_ne!(found.identity.id, first.identity.id);
        assert_eq!(found.provenance, None);
        let linked = c
            .register_source_item(scope.principal, scope.library, true, source, &alias)
            .await
            .unwrap();
        assert_eq!(linked.item, first.item);
        assert_eq!(linked.identity, found.identity);
        assert!(!linked.replayed);
        assert_ne!(linked.item.id.get(), linked.identity.id.get());
        assert_eq!(linked.provenance.identity, linked.identity.id);
        let replay = c
            .register_source_item(scope.principal, scope.library, true, source, &alias)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.provenance, linked.provenance);
        owner.shutdown().await.unwrap();
    });
    fixture_sql(
        root.path(),
        "CREATE TABLE catalogue_fixture_observations(value INTEGER NOT NULL)".to_owned(),
    );
    assert_eq!(catalogue_counts(root.path()), (1, 2, 2, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn catalogue_failed_and_ignored_writes_roll_back_every_partial_item_identity_and_source_link() {
    for table in [
        "catalogue_items",
        "catalogue_item_identities",
        "catalogue_source_items",
    ] {
        for mode in ["failed", "ignored"] {
            let (root, scope, source) = prepared_fixture();
            fixture_sql(
                root.path(),
                "CREATE TABLE catalogue_fixture_observations(value INTEGER NOT NULL)".to_owned(),
            );
            let action = if mode == "failed" {
                "RAISE(FAIL,'owned catalogue fixture')"
            } else {
                "RAISE(IGNORE)"
            };
            fixture_sql(
                root.path(),
                format!(
                    "CREATE TRIGGER catalogue_write_fixture BEFORE INSERT ON {table} BEGIN INSERT INTO catalogue_fixture_observations VALUES(1); SELECT {action}; END"
                ),
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            let native = SourceItemIdentifier::parse("rollback-provider-id").unwrap();
            block_on(async {
                let c = owner.client();
                let result = c
                    .register_source_item(scope.principal, scope.library, true, source, &native)
                    .await;
                assert_eq!(
                    result,
                    Err(RequestError::Operation(if mode == "failed" {
                        CatalogueError::Storage
                    } else {
                        CatalogueError::Integrity
                    }))
                );
                owner.shutdown().await.unwrap();
            });
            assert_eq!(catalogue_counts(root.path()), (0, 0, 0, 0, 0));
            fixture_sql(
                root.path(),
                "DROP TRIGGER catalogue_write_fixture".to_owned(),
            );
            let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
            block_on(async {
                let c = owner.client();
                let saved = c
                    .register_source_item(scope.principal, scope.library, true, source, &native)
                    .await
                    .unwrap();
                assert!(!saved.replayed);
                let replay = c
                    .register_source_item(scope.principal, scope.library, true, source, &native)
                    .await
                    .unwrap();
                assert!(replay.replayed);
                assert_eq!(replay.item, saved.item);
                assert_eq!(replay.identity, saved.identity);
                assert_eq!(replay.provenance, saved.provenance);
                owner.shutdown().await.unwrap();
            });
            assert_eq!(catalogue_counts(root.path()), (1, 1, 1, 0, 0));
            assert!(!root.path().join("acquisition.key").exists());
        }
    }
}

#[test]
fn catalogue_deferred_commit_failure_is_unknown_and_reopens_without_orphans_before_exact_retry() {
    let (root, scope, source) = prepared_fixture();
    fixture_sql(root.path(),"CREATE TABLE catalogue_fixture_observations(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED)".to_owned());
    fixture_sql(root.path(),"CREATE TRIGGER catalogue_write_fixture AFTER INSERT ON catalogue_source_items BEGIN INSERT INTO catalogue_fixture_observations VALUES(9223372036854775807); END".to_owned());
    let native = SourceItemIdentifier::parse("deferred-provider-id").unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.register_source_item(scope.principal, scope.library, true, source, &native)
                .await,
            Err(RequestError::Operation(CatalogueError::OutcomeUnknown))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(catalogue_counts(root.path()), (0, 0, 0, 0, 0));
    fixture_sql(
        root.path(),
        "DROP TRIGGER catalogue_write_fixture".to_owned(),
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert!(
            !c.register_source_item(scope.principal, scope.library, true, source, &native)
                .await
                .unwrap()
                .replayed
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(catalogue_counts(root.path()), (1, 1, 1, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn catalogue_native_constraints_preserve_scope_namespace_immutable_identity_and_retained_provenance()
 {
    use sqlx::{ConnectOptions, Connection};
    let (root, a, source_a) = prepared_fixture();
    let b = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("constraint-other").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (first, source_b, source_other) = block_on(async {
        let c = owner.client();
        c.grant_local_action(b.principal, b.library, Action::CreateJob)
            .await
            .unwrap();
        let ns = DiscoverySourceNamespace::parse("provider-account").unwrap();
        let source_b = c
            .register_discovery_source(
                b.principal,
                b.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("other-scope").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let source_other = c
            .register_discovery_source(
                a.principal,
                a.library,
                true,
                &DiscoverySourceNamespace::parse("other-account").unwrap(),
                &DiscoverySourceIdentifier::parse("other-namespace").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let native = SourceItemIdentifier::parse("bound-item").unwrap();
        let first = c
            .register_source_item(a.principal, a.library, true, source_a, &native)
            .await
            .unwrap();
        c.register_source_item(b.principal, b.library, true, source_b, &native)
            .await
            .unwrap();
        c.register_source_item(a.principal, a.library, true, source_other, &native)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        (first, source_b, source_other)
    });
    fixture_sql(
        root.path(),
        "CREATE TABLE catalogue_fixture_observations(value INTEGER NOT NULL)".to_owned(),
    );
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let p = a.principal.0;
        let l = a.library.0;
        let item = first.item.id.get();
        let identity = first.identity.id.get();
        let queries=vec![
            format!("INSERT INTO catalogue_items(id,principal_id,library_id,registered_at) VALUES(0,{p},{l},0)"),
            format!("INSERT INTO catalogue_items(principal_id,library_id,registered_at) VALUES(0,{l},0)"),
            format!("INSERT INTO catalogue_items(principal_id,library_id,registered_at) VALUES({p},0,0)"),
            format!("INSERT INTO catalogue_items(principal_id,library_id,registered_at) VALUES({p},{l},-1)"),
            format!("INSERT INTO catalogue_items(principal_id,library_id,registered_at) VALUES({p},{l},1.5)"),
            "UPDATE catalogue_items SET registered_at=registered_at+1".to_owned(),"DELETE FROM catalogue_items".to_owned(),
            "INSERT OR REPLACE INTO catalogue_items SELECT * FROM catalogue_items".to_owned(),
            format!("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES({p},{l},'','bad',{item},0)"),
            format!("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES({p},{l},'bad namespace','bad',{item},0)"),
            format!("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES({p},{l},'provider-account','',{item},0)"),
            format!("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES({p},{l},'provider-account',CAST(zeroblob(1025) AS TEXT),{item},0)"),
            format!("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES({p},{l},'provider-account','bad',9223372036854775807,0)"),
            format!("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES({},{},'provider-account','scope-mismatch',{item},0)",b.principal.0,b.library.0),
            format!("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES({p},{l},'provider-account','bad',{item},-1)"),
            "UPDATE catalogue_item_identities SET identifier='changed'".to_owned(),"DELETE FROM catalogue_item_identities".to_owned(),"INSERT OR REPLACE INTO catalogue_item_identities SELECT * FROM catalogue_item_identities".to_owned(),
            format!("INSERT INTO catalogue_source_items VALUES({},{identity},0)",source_b.get()),
            format!("INSERT INTO catalogue_source_items VALUES({},{identity},0)",source_other.get()),
            format!("INSERT INTO catalogue_source_items VALUES(9223372036854775807,{identity},0)"),
            format!("INSERT INTO catalogue_source_items VALUES({},9223372036854775807,0)",source_a.get()),
            format!("INSERT INTO catalogue_source_items VALUES({},{identity},-1)",source_a.get()),
            "INSERT OR REPLACE INTO catalogue_source_items SELECT * FROM catalogue_source_items".to_owned(),
            "UPDATE catalogue_source_items SET registered_at=registered_at+1".to_owned(),"DELETE FROM catalogue_source_items".to_owned(),
        ];
        for query in queries {
            assert!(
                sqlx::QueryBuilder::<sqlx::Sqlite>::new(query)
                    .build()
                    .execute(&mut c)
                    .await
                    .is_err()
            );
        }
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_optional(&mut c)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
                .fetch_one(&mut c)
                .await
                .unwrap(),
            "ok"
        );
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(catalogue_counts(root.path()), (3, 3, 3, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
#[ignore = "owned child for the catalogue process recovery test"]
fn catalogue_recovery_child() {
    use std::io::{Read, Write};
    let root = std::path::PathBuf::from(
        std::env::var_os("TAVIOLO_CATALOGUE_TEST_ROOT").expect("owned fixture"),
    );
    assert_eq!(
        std::fs::read(root.join("catalogue-process-fixture")).unwrap(),
        b"owned synthetic catalogue recovery"
    );
    let scope =
        provision_local_scope(&root, &ProvisioningKey::parse("catalogue-child").unwrap()).unwrap();
    let owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let ns = DiscoverySourceNamespace::parse("process-account").unwrap();
        let a = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("child-channel").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let b = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("child-playlist").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let native = SourceItemIdentifier::parse("durable-provider-item").unwrap();
        let first = c
            .register_source_item(scope.principal, scope.library, true, a, &native)
            .await
            .unwrap();
        let second = c
            .register_source_item(scope.principal, scope.library, true, b, &native)
            .await
            .unwrap();
        assert_eq!(first.item, second.item);
        assert_eq!(first.identity, second.identity);
    });
    std::io::stdout()
        .write_all(b"\nCATALOGUE-REGISTRATION-DURABLE\n")
        .unwrap();
    std::io::stdout().flush().unwrap();
    let _ = std::io::stdin().read(&mut [0]).unwrap();
    drop(owner);
    panic!("owned catalogue child must be killed");
}

#[test]
fn original_catalogue_ids_and_source_provenance_recover_after_owned_process_kill_and_later_registrations()
 {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("catalogue-process-fixture"),
        b"owned synthetic catalogue recovery",
    )
    .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "catalogue_recovery_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("TAVIOLO_CATALOGUE_TEST_ROOT", root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (sender, receiver) = mpsc::sync_channel(1);
    let output = std::thread::spawn(move || {
        let mut input = BufReader::new(stdout.take(16_384));
        let mut line = String::new();
        for _ in 0..64 {
            line.clear();
            if input.read_line(&mut line).unwrap() == 0 {
                break;
            }
            if line.trim_end() == "CATALOGUE-REGISTRATION-DURABLE" {
                let _ = sender.send(());
                return;
            }
        }
    });
    let errors = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.take(16_384).read_to_end(&mut bytes).unwrap();
        bytes
    });
    let reached = receiver.recv_timeout(Duration::from_secs(20));
    let killed = child.kill();
    let status = child.wait().unwrap();
    output.join().unwrap();
    let errors = errors.join().unwrap();
    assert!(
        reached.is_ok(),
        "owned catalogue child failed before commit evidence: {}",
        String::from_utf8_lossy(&errors)
    );
    assert!(killed.is_ok() && !status.success());
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("catalogue-child").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let ns = DiscoverySourceNamespace::parse("process-account").unwrap();
        let native = SourceItemIdentifier::parse("durable-provider-item").unwrap();
        let a = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("child-channel").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let b = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("child-playlist").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let first = c
            .register_source_item(scope.principal, scope.library, true, a, &native)
            .await
            .unwrap();
        let second = c
            .register_source_item(scope.principal, scope.library, true, b, &native)
            .await
            .unwrap();
        assert!(first.replayed && second.replayed);
        assert_eq!(first.item, second.item);
        assert_eq!(first.identity, second.identity);
        assert_ne!(first.provenance.source, second.provenance.source);
        let later = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("later-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let linked = c
            .register_source_item(scope.principal, scope.library, true, later, &native)
            .await
            .unwrap();
        assert!(!linked.replayed);
        assert_eq!(linked.item, first.item);
        assert_eq!(linked.identity, first.identity);
        let other = c
            .register_source_item(
                scope.principal,
                scope.library,
                true,
                later,
                &SourceItemIdentifier::parse("different-provider-item").unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(other.item.id, first.item.id);
        let original = c
            .register_source_item(scope.principal, scope.library, true, a, &native)
            .await
            .unwrap();
        assert!(original.replayed);
        assert_eq!(original.item, first.item);
        assert_eq!(original.identity, first.identity);
        assert_eq!(original.provenance, first.provenance);
        let found = c
            .find_source_item(scope.principal, scope.library, true, b, &native)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.provenance, Some(second.provenance));
        owner.shutdown().await.unwrap();
    });
    fixture_sql(
        root.path(),
        "CREATE TABLE catalogue_fixture_observations(value INTEGER NOT NULL)".to_owned(),
    );
    assert_eq!(catalogue_counts(root.path()), (2, 2, 4, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}
