use std::{future::Future, num::NonZeroU16};
use taviolo_core::security::Action;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, DiscoverySourceAliasInput, DiscoverySourceAliasKey,
        DiscoverySourceIdentifier, DiscoverySourceNamespace,
    },
    local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
    store::{RequestError, StoreOwner},
};
fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn open(root: &std::path::Path) -> StoreOwner {
    StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap()
}
fn setup(root: &std::path::Path) -> ProvisionedScope {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("source-consumer").unwrap()).unwrap();
    let owner = open(root);
    block_on(async {
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    scope
}
#[test]
fn exact_scoped_stable_identifiers_recover_the_original_source_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    let namespace = DiscoverySourceNamespace::parse("fixture-account").unwrap();
    let identifier = DiscoverySourceIdentifier::parse("stable-source-A").unwrap();
    let original = block_on(async {
        let c = owner.client();
        let first = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &identifier,
            )
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(
            (first.source.principal, first.source.library),
            (scope.principal, scope.library)
        );
        assert_eq!(first.source.namespace, namespace);
        assert_eq!(first.source.identifier, identifier);
        let repeated = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &identifier,
            )
            .await
            .unwrap();
        assert!(repeated.replayed);
        assert_eq!(repeated.source, first.source);
        let other = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &DiscoverySourceIdentifier::parse("stable-source-a").unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(other.source.id, first.source.id);
        owner.shutdown().await.unwrap();
        first.source
    });
    let owner = open(root.path());
    block_on(async {
        let found = owner
            .client()
            .find_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &identifier,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found, original);
        assert_eq!(
            owner
                .client()
                .inspect_discovery_source(scope.principal, scope.library, true, original.id)
                .await
                .unwrap(),
            Some(original)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn alias_reassignment_and_explicit_unbinding_preserve_stable_sources_and_old_revisions() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let namespace = DiscoverySourceNamespace::parse("fixture-account").unwrap();
        let alias = DiscoverySourceAliasKey::parse("@creator").unwrap();
        let a = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &DiscoverySourceIdentifier::parse("creator-A").unwrap(),
            )
            .await
            .unwrap()
            .source;
        let b = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &DiscoverySourceIdentifier::parse("creator-B").unwrap(),
            )
            .await
            .unwrap()
            .source;
        let input = |expected_revision, target, observed_at| DiscoverySourceAliasInput {
            namespace: namespace.clone(),
            alias: alias.clone(),
            expected_revision,
            target,
            observed_at,
        };
        let first = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                input(0, Some(a.id), 100),
            )
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.alias.target, Some(a.id));
        assert!(first.alias.current);
        let second = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                input(1, Some(b.id), 200),
            )
            .await
            .unwrap();
        assert_eq!(second.alias.reference.alias, first.alias.reference.alias);
        assert_eq!(second.alias.reference.revision.get(), 2);
        assert_eq!(second.alias.target, Some(b.id));
        let resolved = c
            .resolve_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &alias,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resolved, second.alias);
        let historical = c
            .inspect_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                first.alias.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(historical.target, Some(a.id));
        assert!(!historical.current);
        let replay = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                input(0, Some(a.id), 100),
            )
            .await
            .unwrap();
        assert!(replay.replayed && !replay.alias.current);
        assert_eq!(replay.alias.reference, first.alias.reference);
        assert_eq!(
            c.revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                input(0, Some(b.id), 100)
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::SourceConflict))
        );
        assert_eq!(
            c.revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                input(0, Some(a.id), 101)
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::SourceConflict))
        );
        let cleared = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                input(2, None, 300),
            )
            .await
            .unwrap();
        assert_eq!(cleared.alias.target, None);
        assert_eq!(cleared.alias.reference.revision.get(), 3);
        let unbound = c
            .resolve_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                &namespace,
                &alias,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(unbound.target, None);
        assert!(unbound.current);
        assert_eq!(
            c.inspect_discovery_source(scope.principal, scope.library, true, a.id)
                .await
                .unwrap(),
            Some(a)
        );
        assert_eq!(
            c.inspect_discovery_source(scope.principal, scope.library, true, b.id)
                .await
                .unwrap(),
            Some(b)
        );
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn namespace_and_shared_library_scope_are_separate_and_current_grants_gate_replay() {
    let root = tempfile::tempdir().unwrap();
    let own = setup(root.path());
    let second = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("second-source-library").unwrap(),
    )
    .unwrap();
    let shared = ProvisionedScope {
        principal: own.principal,
        library: second.library,
    };
    assert_ne!(shared.principal.0, shared.library.0);
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        c.grant_local_action(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        let ns = DiscoverySourceNamespace::parse("first-account").unwrap();
        let ns2 = DiscoverySourceNamespace::parse("other-account").unwrap();
        let id = DiscoverySourceIdentifier::parse("provider-source-42").unwrap();
        let alias = DiscoverySourceAliasKey::parse("@same-handle").unwrap();
        let a = c
            .register_discovery_source(own.principal, own.library, true, &ns, &id)
            .await
            .unwrap()
            .source;
        let b = c
            .register_discovery_source(own.principal, own.library, true, &ns2, &id)
            .await
            .unwrap()
            .source;
        assert_ne!(a.id, b.id);
        assert_eq!(
            c.revise_discovery_source_alias(
                own.principal,
                own.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: ns.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(b.id),
                    observed_at: 100
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::SourceConflict))
        );
        assert_eq!(
            c.resolve_discovery_source_alias(own.principal, own.library, true, &ns, &alias)
                .await
                .unwrap(),
            None
        );
        let shared_source = c
            .register_discovery_source(shared.principal, shared.library, true, &ns, &id)
            .await
            .unwrap()
            .source;
        assert_ne!(shared_source.id, a.id);
        assert_eq!(
            (shared_source.principal, shared_source.library),
            (shared.principal, shared.library)
        );
        assert_eq!(
            c.inspect_discovery_source(own.principal, own.library, true, shared_source.id)
                .await
                .unwrap(),
            None
        );
        let saved = c
            .revise_discovery_source_alias(
                shared.principal,
                shared.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: ns.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(shared_source.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            c.inspect_discovery_source_alias(
                own.principal,
                own.library,
                true,
                saved.alias.reference
            )
            .await
            .unwrap(),
            None
        );
        assert_eq!(
            c.revise_discovery_source_alias(
                own.principal,
                own.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: ns.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(shared_source.id),
                    observed_at: 100
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::SourceConflict))
        );
        assert_eq!(
            c.resolve_discovery_source_alias(shared.principal, shared.library, false, &ns, &alias)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.revoke_local_grant(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.register_discovery_source(shared.principal, shared.library, true, &ns, &id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.find_discovery_source(shared.principal, shared.library, true, &ns, &id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_discovery_source(shared.principal, shared.library, true, shared_source.id)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_discovery_source_alias(
                shared.principal,
                shared.library,
                true,
                saved.alias.reference
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.resolve_discovery_source_alias(shared.principal, shared.library, true, &ns, &alias)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.revise_discovery_source_alias(
                shared.principal,
                shared.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: ns.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(shared_source.id),
                    observed_at: 100
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        owner.shutdown().await.unwrap();
    });
}

fn fixture_sql(root: &std::path::Path, sql: &'static str) {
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
        sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
        c.close().await.unwrap();
    });
}
#[test]
fn an_incomplete_stored_alias_header_is_refused_without_silent_repair() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    assert_eq!((scope.principal.0, scope.library.0), (1, 1));
    let ns = DiscoverySourceNamespace::parse("fixture-account").unwrap();
    let key = DiscoverySourceAliasKey::parse("@orphan").unwrap();
    let owner = open(root.path());
    let source = block_on(async {
        let s = owner
            .client()
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("stable-source").unwrap(),
            )
            .await
            .unwrap()
            .source;
        owner.shutdown().await.unwrap();
        s
    });
    fixture_sql(
        root.path(),
        "INSERT INTO discovery_source_aliases(principal_id,library_id,namespace_key,alias_key) VALUES(1,1,'fixture-account','@orphan');",
    );
    let owner = open(root.path());
    block_on(async {
        assert_eq!(
            owner
                .client()
                .resolve_discovery_source_alias(scope.principal, scope.library, true, &ns, &key)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        assert_eq!(
            owner
                .client()
                .revise_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoverySourceAliasInput {
                        namespace: ns,
                        alias: key,
                        expected_revision: 0,
                        target: Some(source.id),
                        observed_at: 100
                    }
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        owner.shutdown().await.unwrap();
    });
}

fn counts(root: &std::path::Path) -> (i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let result=sqlx::query_as("SELECT (SELECT count(*) FROM discovery_sources),(SELECT count(*) FROM discovery_source_aliases),(SELECT count(*) FROM discovery_source_alias_revisions)")
            .fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        result
    })
}
#[test]
fn ignored_source_and_alias_statements_never_acknowledge_missing_rows_or_heads() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    fixture_sql(
        root.path(),
        "CREATE TRIGGER source_fixture BEFORE INSERT ON discovery_sources BEGIN SELECT RAISE(IGNORE); END;",
    );
    let ns = DiscoverySourceNamespace::parse("fixture-account").unwrap();
    let identifier = DiscoverySourceIdentifier::parse("stable").unwrap();
    let owner = open(root.path());
    block_on(async {
        assert_eq!(
            owner
                .client()
                .register_discovery_source(scope.principal, scope.library, true, &ns, &identifier)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (0, 0, 0));
    fixture_sql(root.path(), "DROP TRIGGER source_fixture;");
    let owner = open(root.path());
    let source = block_on(async {
        let s = owner
            .client()
            .register_discovery_source(scope.principal, scope.library, true, &ns, &identifier)
            .await
            .unwrap()
            .source;
        owner.shutdown().await.unwrap();
        s
    });
    assert_eq!(source.id.get(), 1);
    for sql in [
        "CREATE TRIGGER source_fixture BEFORE INSERT ON discovery_source_aliases BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER source_fixture BEFORE INSERT ON discovery_source_alias_revisions BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER source_fixture BEFORE UPDATE OF head_revision ON discovery_source_aliases BEGIN SELECT RAISE(IGNORE); END;",
    ] {
        fixture_sql(root.path(), sql);
        let owner = open(root.path());
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .revise_discovery_source_alias(
                        scope.principal,
                        scope.library,
                        true,
                        DiscoverySourceAliasInput {
                            namespace: ns.clone(),
                            alias: DiscoverySourceAliasKey::parse("@new-alias").unwrap(),
                            expected_revision: 0,
                            target: Some(source.id),
                            observed_at: 100
                        }
                    )
                    .await,
                Err(RequestError::Operation(AcquisitionError::Integrity))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (1, 0, 0));
        fixture_sql(root.path(), "DROP TRIGGER source_fixture;");
    }
    let owner = open(root.path());
    let alias = block_on(async {
        let a = owner
            .client()
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: ns.clone(),
                    alias: DiscoverySourceAliasKey::parse("@new-alias").unwrap(),
                    expected_revision: 0,
                    target: Some(source.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap()
            .alias;
        owner.shutdown().await.unwrap();
        a
    });
    fixture_sql(
        root.path(),
        "CREATE TRIGGER source_fixture BEFORE UPDATE OF head_revision ON discovery_source_aliases BEGIN SELECT RAISE(IGNORE); END;",
    );
    let owner = open(root.path());
    block_on(async {
        assert_eq!(
            owner
                .client()
                .revise_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoverySourceAliasInput {
                        namespace: ns,
                        alias: DiscoverySourceAliasKey::parse("@new-alias").unwrap(),
                        expected_revision: 1,
                        target: None,
                        observed_at: 200
                    }
                )
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        assert_eq!(
            owner
                .client()
                .inspect_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    alias.reference
                )
                .await
                .unwrap(),
            Some(alias)
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1));
}
#[test]
fn failed_alias_statement_and_deferred_commit_roll_back_new_identity_head_and_history() {
    for (sql, expected) in [
        (
            "CREATE TABLE source_fixture_effect(value INTEGER); CREATE TRIGGER source_fixture BEFORE INSERT ON discovery_source_alias_revisions BEGIN INSERT INTO source_fixture_effect VALUES(1); SELECT RAISE(FAIL,'owned statement fixture'); END;",
            AcquisitionError::Storage,
        ),
        (
            "CREATE TABLE source_fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE source_fixture_child(parent INTEGER REFERENCES source_fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER source_fixture AFTER INSERT ON discovery_source_alias_revisions BEGIN INSERT INTO source_fixture_child VALUES(1); END;",
            AcquisitionError::OutcomeUnknown,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let scope = setup(root.path());
        let owner = open(root.path());
        let ns = DiscoverySourceNamespace::parse("fixture-account").unwrap();
        let alias = DiscoverySourceAliasKey::parse("@case").unwrap();
        let source = block_on(async {
            let s = owner
                .client()
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &ns,
                    &DiscoverySourceIdentifier::parse("stable").unwrap(),
                )
                .await
                .unwrap()
                .source;
            owner.shutdown().await.unwrap();
            s
        });
        fixture_sql(root.path(), sql);
        let owner = open(root.path());
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .revise_discovery_source_alias(
                        scope.principal,
                        scope.library,
                        true,
                        DiscoverySourceAliasInput {
                            namespace: ns.clone(),
                            alias: alias.clone(),
                            expected_revision: 0,
                            target: Some(source.id),
                            observed_at: 100
                        }
                    )
                    .await,
                Err(RequestError::Operation(expected))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (1, 0, 0));
        if expected == AcquisitionError::Storage {
            fixture_sql(
                root.path(),
                "CREATE TRIGGER source_fixture_no_effect BEFORE INSERT ON source_fixture_effect WHEN (SELECT count(*) FROM source_fixture_effect)<>0 BEGIN SELECT RAISE(ABORT,'statement effects survived rollback'); END; INSERT INTO source_fixture_effect VALUES(2);",
            );
        }
        fixture_sql(root.path(), "DROP TRIGGER source_fixture;");
        let owner = open(root.path());
        block_on(async {
            let a = owner
                .client()
                .revise_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoverySourceAliasInput {
                        namespace: ns,
                        alias,
                        expected_revision: 0,
                        target: Some(source.id),
                        observed_at: 100,
                    },
                )
                .await
                .unwrap();
            assert_eq!(
                (
                    a.alias.reference.alias.get(),
                    a.alias.reference.revision.get()
                ),
                (1, 1)
            );
            assert!(!a.replayed);
            owner.shutdown().await.unwrap();
        });
    }
}
#[test]
fn unobserved_registration_and_alias_replies_recover_after_acknowledged_owner_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    let ns = DiscoverySourceNamespace::parse("fixture-account").unwrap();
    let identifier = DiscoverySourceIdentifier::parse("stable").unwrap();
    block_on(async {
        let c = owner.client();
        let mut reply = Box::pin(c.register_discovery_source(
            scope.principal,
            scope.library,
            true,
            &ns,
            &identifier,
        ));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let _ = reply.as_mut().poll(&mut context);
        drop(reply);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 0, 0));
    let owner = open(root.path());
    let source = block_on(async {
        let c = owner.client();
        let saved = c
            .register_discovery_source(scope.principal, scope.library, true, &ns, &identifier)
            .await
            .unwrap();
        assert!(saved.replayed);
        let mut reply = Box::pin(c.revise_discovery_source_alias(
            scope.principal,
            scope.library,
            true,
            DiscoverySourceAliasInput {
                namespace: ns.clone(),
                alias: DiscoverySourceAliasKey::parse("@lost").unwrap(),
                expected_revision: 0,
                target: Some(saved.source.id),
                observed_at: 100,
            },
        ));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let _ = reply.as_mut().poll(&mut context);
        drop(reply);
        owner.shutdown().await.unwrap();
        saved.source
    });
    assert_eq!(counts(root.path()), (1, 1, 1));
    let owner = open(root.path());
    block_on(async {
        let recovered = owner
            .client()
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: ns,
                    alias: DiscoverySourceAliasKey::parse("@lost").unwrap(),
                    expected_revision: 0,
                    target: Some(source.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        assert!(recovered.replayed);
        assert_eq!(
            (
                recovered.alias.reference.alias.get(),
                recovered.alias.reference.revision.get()
            ),
            (1, 1)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn concurrent_alias_edits_have_one_exact_head_winner_and_preserve_both_sources() {
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let ns = DiscoverySourceNamespace::parse("fixture-account").unwrap();
        let key = DiscoverySourceAliasKey::parse("@concurrent").unwrap();
        let a = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("stable-A").unwrap(),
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
                &DiscoverySourceIdentifier::parse("stable-B").unwrap(),
            )
            .await
            .unwrap()
            .source;
        let request = |target, observed_at| DiscoverySourceAliasInput {
            namespace: ns.clone(),
            alias: key.clone(),
            expected_revision: 0,
            target: Some(target),
            observed_at,
        };
        let (first, second) = tokio::join!(
            c.revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                request(a.id, 100)
            ),
            c.revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                request(b.id, 200)
            )
        );
        let winner = match (first, second) {
            (Ok(winner), Err(RequestError::Operation(AcquisitionError::SourceConflict)))
            | (Err(RequestError::Operation(AcquisitionError::SourceConflict)), Ok(winner)) => {
                winner
            }
            other => panic!("expected one source alias CAS winner, got {other:?}"),
        };
        assert!(!winner.replayed);
        assert_eq!(winner.alias.reference.revision.get(), 1);
        assert_eq!(
            c.resolve_discovery_source_alias(scope.principal, scope.library, true, &ns, &key)
                .await
                .unwrap(),
            Some(winner.alias)
        );
        assert_eq!(
            c.inspect_discovery_source(scope.principal, scope.library, true, a.id)
                .await
                .unwrap(),
            Some(a)
        );
        assert_eq!(
            c.inspect_discovery_source(scope.principal, scope.library, true, b.id)
                .await
                .unwrap(),
            Some(b)
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (2, 1, 1));
}
#[test]
fn exact_unicode_byte_bounds_safe_diagnostics_and_invalid_edits_preserve_metadata() {
    use taviolo_runtime::persistence::acquisitions::{DiscoverySourceAliasId, DiscoverySourceId};
    assert!(DiscoverySourceIdentifier::parse(&"é".repeat(512)).is_ok());
    assert!(DiscoverySourceIdentifier::parse(&"é".repeat(513)).is_err());
    for value in ["", " leading", "trailing ", "line\nvalue", "nul\0value"] {
        assert!(DiscoverySourceIdentifier::parse(value).is_err());
        assert!(DiscoverySourceAliasKey::parse(value).is_err());
    }
    assert!(DiscoverySourceNamespace::parse(&"x".repeat(64)).is_ok());
    assert!(DiscoverySourceNamespace::parse(&"x".repeat(65)).is_err());
    assert_eq!(
        DiscoverySourceId::from_u64(0),
        Err(AcquisitionError::InvalidId)
    );
    assert_eq!(
        DiscoverySourceAliasId::from_u64(u64::MAX),
        Err(AcquisitionError::InvalidId)
    );
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let ns = DiscoverySourceNamespace::parse("PRIVATE-NAMESPACE-MARKER").unwrap();
        let id = DiscoverySourceIdentifier::parse("PRIVATE-IDENTITY-MARKER").unwrap();
        let key = DiscoverySourceAliasKey::parse("PRIVATE-ALIAS-MARKER").unwrap();
        let source = c
            .register_discovery_source(scope.principal, scope.library, true, &ns, &id)
            .await
            .unwrap()
            .source;
        let input = DiscoverySourceAliasInput {
            namespace: ns.clone(),
            alias: key.clone(),
            expected_revision: 0,
            target: Some(source.id),
            observed_at: 100,
        };
        let text = format!("{ns:?} {id:?} {key:?} {source:?} {input:?}");
        for marker in [
            "PRIVATE-NAMESPACE-MARKER",
            "PRIVATE-IDENTITY-MARKER",
            "PRIVATE-ALIAS-MARKER",
        ] {
            assert!(!text.contains(marker));
        }
        let mut invalid = input.clone();
        invalid.expected_revision = u64::MAX;
        assert_eq!(
            c.revise_discovery_source_alias(scope.principal, scope.library, true, invalid)
                .await,
            Err(RequestError::Operation(AcquisitionError::InvalidId))
        );
        let mut invalid = input;
        invalid.observed_at = -1;
        assert_eq!(
            c.revise_discovery_source_alias(scope.principal, scope.library, true, invalid)
                .await,
            Err(RequestError::Operation(AcquisitionError::Clock))
        );
        let nfc = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("é").unwrap(),
            )
            .await
            .unwrap()
            .source;
        let nfd = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("e\u{301}").unwrap(),
            )
            .await
            .unwrap()
            .source;
        assert_ne!(nfc.id, nfd.id);
        assert_eq!(
            c.resolve_discovery_source_alias(scope.principal, scope.library, true, &ns, &key)
                .await
                .unwrap(),
            None
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (3, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
#[ignore = "owned source-identity child, invoked by the bounded process recovery parent"]
fn source_identity_committed_child() {
    use taviolo_core::security::{LibraryId, PrincipalId};
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_IDENTITY_TEST_ROOT").unwrap());
    let scope = ProvisionedScope {
        principal: PrincipalId(
            std::env::var("TAVIOLO_IDENTITY_TEST_PRINCIPAL")
                .unwrap()
                .parse()
                .unwrap(),
        ),
        library: LibraryId(
            std::env::var("TAVIOLO_IDENTITY_TEST_LIBRARY")
                .unwrap()
                .parse()
                .unwrap(),
        ),
    };
    let owner = open(&root);
    block_on(async {
        let c = owner.client();
        let ns = DiscoverySourceNamespace::parse("child-account").unwrap();
        let key = DiscoverySourceAliasKey::parse("@child-handle").unwrap();
        let a = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("creator-A").unwrap(),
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
                &DiscoverySourceIdentifier::parse("creator-B").unwrap(),
            )
            .await
            .unwrap()
            .source;
        assert_eq!((a.id.get(), b.id.get()), (1, 2));
        for (expected, target, observed_at) in [(0, a.id, 100), (1, b.id, 200)] {
            let saved = c
                .revise_discovery_source_alias(
                    scope.principal,
                    scope.library,
                    true,
                    DiscoverySourceAliasInput {
                        namespace: ns.clone(),
                        alias: key.clone(),
                        expected_revision: expected,
                        target: Some(target),
                        observed_at,
                    },
                )
                .await
                .unwrap();
            assert_eq!(
                (
                    saved.alias.reference.alias.get(),
                    saved.alias.reference.revision.get()
                ),
                (1, expected + 1)
            );
        }
    });
    std::fs::write(
        root.join("source-identity.pending"),
        b"SOURCE_IDENTITY_READY",
    )
    .unwrap();
    std::fs::rename(
        root.join("source-identity.pending"),
        root.join("source-identity.checkpoint"),
    )
    .unwrap();
    loop {
        std::thread::park();
    }
}
#[test]
fn actual_killed_owner_recovers_stable_sources_and_alias_history_before_another_edit() {
    use std::{
        num::NonZeroU64,
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_runtime::persistence::{
        OwnershipError, StateAuthority,
        acquisitions::{DiscoverySourceAliasId, DiscoverySourceAliasRef, DiscoverySourceId},
    };
    use wait_timeout::ChildExt;
    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "source_identity_committed_child",
                "--nocapture",
            ])
            .env("TAVIOLO_IDENTITY_TEST_ROOT", root.path())
            .env(
                "TAVIOLO_IDENTITY_TEST_PRINCIPAL",
                scope.principal.0.to_string(),
            )
            .env("TAVIOLO_IDENTITY_TEST_LIBRARY", scope.library.0.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !root.path().join("source-identity.checkpoint").exists() {
        assert!(
            Instant::now() < deadline,
            "owned source child checkpoint deadline"
        );
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "source child exited before committed checkpoint"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read(root.path().join("source-identity.checkpoint")).unwrap(),
        b"SOURCE_IDENTITY_READY"
    );
    assert!(child.0.try_wait().unwrap().is_none());
    assert!(matches!(
        StateAuthority::try_acquire(root.path()),
        Err(OwnershipError::AlreadyOwned)
    ));
    child.0.kill().unwrap();
    let status = child
        .0
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .expect("owned source child reap deadline");
    assert!(!status.success());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let ns = DiscoverySourceNamespace::parse("child-account").unwrap();
        let key = DiscoverySourceAliasKey::parse("@child-handle").unwrap();
        let a = c
            .inspect_discovery_source(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceId::from_u64(1).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        let b = c
            .inspect_discovery_source(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceId::from_u64(2).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(a.identifier.expose_identifier(), "creator-A");
        assert_eq!(b.identifier.expose_identifier(), "creator-B");
        let head = c
            .resolve_discovery_source_alias(scope.principal, scope.library, true, &ns, &key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (head.reference.revision.get(), head.target),
            (2, Some(b.id))
        );
        let old = c
            .inspect_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasRef {
                    alias: DiscoverySourceAliasId::from_u64(1).unwrap(),
                    revision: NonZeroU64::MIN,
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old.target, Some(a.id));
        assert!(!old.current);
        let replay = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: ns.clone(),
                    alias: key.clone(),
                    expected_revision: 0,
                    target: Some(a.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        assert!(replay.replayed && !replay.alias.current);
        c.revise_discovery_source_alias(
            scope.principal,
            scope.library,
            true,
            DiscoverySourceAliasInput {
                namespace: ns,
                alias: key,
                expected_revision: 2,
                target: None,
                observed_at: 300,
            },
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (2, 1, 3));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn native_constraints_retain_stable_sources_and_exact_scoped_alias_history() {
    use sqlx::{ConnectOptions, Connection};
    let root = tempfile::tempdir().unwrap();
    let scope = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let ns = DiscoverySourceNamespace::parse("fixture-account").unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &ns,
                &DiscoverySourceIdentifier::parse("stable").unwrap(),
            )
            .await
            .unwrap()
            .source;
        assert_eq!(source.id.get(), 1);
        let alias = c
            .revise_discovery_source_alias(
                scope.principal,
                scope.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: ns,
                    alias: DiscoverySourceAliasKey::parse("@alias").unwrap(),
                    expected_revision: 0,
                    target: Some(source.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        assert_eq!(alias.alias.reference.alias.get(), 1);
        owner.shutdown().await.unwrap();
    });
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let statements = [
            "UPDATE discovery_sources SET identifier='other' WHERE id=1",
            "DELETE FROM discovery_sources WHERE id=1",
            "INSERT OR REPLACE INTO discovery_sources(id,principal_id,library_id,namespace_key,identifier,created_at) VALUES(1,1,1,'fixture-account','other',100)",
            "UPDATE discovery_source_aliases SET alias_key='@changed' WHERE id=1",
            "DELETE FROM discovery_source_aliases WHERE id=1",
            "INSERT OR REPLACE INTO discovery_source_aliases(id,principal_id,library_id,namespace_key,alias_key) VALUES(1,1,1,'fixture-account','@other')",
            "UPDATE discovery_source_aliases SET head_revision=2 WHERE id=1",
            "UPDATE discovery_source_alias_revisions SET target_source_id=NULL WHERE alias_id=1 AND revision=1",
            "DELETE FROM discovery_source_alias_revisions WHERE alias_id=1 AND revision=1",
            "INSERT OR REPLACE INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,1,NULL,100)",
            "INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,3,1,100)",
            "INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(1,2,999,100)",
        ];
        for (i, statement) in statements.iter().enumerate() {
            assert!(
                sqlx::query(*statement).execute(&mut c).await.is_err(),
                "constraint case {i}"
            );
        }
        let source: (String, String) =
            sqlx::query_as("SELECT namespace_key,identifier FROM discovery_sources WHERE id=1")
                .fetch_one(&mut c)
                .await
                .unwrap();
        assert_eq!(source, ("fixture-account".into(), "stable".into()));
        let alias: (String,i64,i64,i64) = sqlx::query_as("SELECT h.alias_key,h.head_revision,r.target_source_id,r.observed_at FROM discovery_source_aliases h JOIN discovery_source_alias_revisions r ON r.alias_id=h.id").fetch_one(&mut c).await.unwrap();
        assert_eq!(alias, ("@alias".into(), 1, 1, 100));
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(counts(root.path()), (1, 1, 1));
}
