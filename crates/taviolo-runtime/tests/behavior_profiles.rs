use std::num::NonZeroU16;
use taviolo_core::policy::ProfileError;
use taviolo_runtime::persistence::{
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{
        BehaviorProfileInput, BehaviorProfileValueSource, LibraryId, ProfileInheritanceIssue,
        ProfileKey, ProfileParent, ProfileResolutionContext, ProfileStoreError,
        explain_behavior_profile, explain_local_profile, revise_behavior_profile,
        revise_local_profile,
    },
    store::{RequestError, StoreOwner},
};

fn key(name: &str) -> ProfileKey {
    ProfileKey::parse(name).unwrap()
}
fn library(root: &std::path::Path, name: &str) -> LibraryId {
    provision_local_scope(root, &ProvisioningKey::parse(name).unwrap())
        .unwrap()
        .library
}
fn parent(name: &str, revision: u64) -> ProfileParent {
    ProfileParent {
        key: key(name),
        revision,
    }
}
fn input(value: Option<u16>, ancestor: Option<ProfileParent>) -> BehaviorProfileInput {
    BehaviorProfileInput {
        parallelism: value.map(|n| NonZeroU16::new(n).unwrap()),
        parent: ancestor,
    }
}
fn context(
    default: u16,
    group: Option<u16>,
    operation: Option<u16>,
    ceiling: u16,
) -> ProfileResolutionContext {
    ProfileResolutionContext {
        default_parallelism: default,
        group_parallelism: group,
        operation_parallelism: operation,
        operator_ceiling: ceiling,
    }
}
fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

// Two payload classes must share one head while historical retries stay exact.
#[test]
fn legacy_and_sparse_revisions_share_one_head_and_preserve_legacy_replay() {
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "mixed-profile");
    let name = key("mixed");
    let ancestor = key("ancestor");
    let old = revise_local_profile(root.path(), lib, &name, 0, 5).unwrap();
    revise_local_profile(root.path(), lib, &ancestor, 0, 7).unwrap();
    let sparse = input(None, Some(parent("ancestor", 1)));
    let stored = revise_behavior_profile(root.path(), lib, &name, 1, &sparse).unwrap();
    assert_eq!(stored.schema_version, 2);
    assert_eq!(stored.revision, 2);
    assert_eq!(stored.parallelism, None);
    assert_eq!(stored.parent, sparse.parent);
    assert_eq!(
        revise_local_profile(root.path(), lib, &name, 0, 5).unwrap(),
        old
    );
    assert_eq!(
        explain_local_profile(root.path(), lib, &name, 1, None, 8)
            .unwrap()
            .effective_parallelism
            .get(),
        5
    );
    assert_eq!(
        explain_local_profile(root.path(), lib, &name, 2, None, 8),
        Err(ProfileStoreError::UnsupportedSchema)
    );
    assert_eq!(
        revise_local_profile(root.path(), lib, &name, 1, 5),
        Err(ProfileStoreError::Conflict)
    );
    assert_eq!(
        revise_local_profile(root.path(), lib, &name, 2, 5),
        Err(ProfileStoreError::UnsupportedSchema)
    );
    assert_eq!(
        revise_behavior_profile(root.path(), lib, &name, 0, &input(Some(5), None)),
        Err(ProfileStoreError::Conflict)
    );
    revise_behavior_profile(root.path(), lib, &name, 2, &input(Some(3), None)).unwrap();
    assert_eq!(
        revise_behavior_profile(root.path(), lib, &name, 1, &sparse).unwrap(),
        stored
    );
    assert_eq!(
        revise_behavior_profile(root.path(), lib, &name, 1, &input(Some(7), None)),
        Err(ProfileStoreError::Conflict)
    );
    let explained =
        explain_behavior_profile(root.path(), lib, &name, 2, context(1, None, None, 8)).unwrap();
    assert_eq!(explained.effective_parallelism.get(), 7);
    assert_eq!(
        explained.source,
        BehaviorProfileValueSource::ProfileRevision(parent("ancestor", 1))
    );
}

#[test]
fn exact_ancestry_defaults_layers_and_current_ceiling_follow_the_core_rule() {
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "layered-profile");
    let ancestor = key("ancestor");
    revise_local_profile(root.path(), lib, &ancestor, 0, 5).unwrap();
    let child = key("child");
    let leaf = key("leaf");
    revise_behavior_profile(
        root.path(),
        lib,
        &child,
        0,
        &input(None, Some(parent("ancestor", 1))),
    )
    .unwrap();
    revise_behavior_profile(
        root.path(),
        lib,
        &leaf,
        0,
        &input(None, Some(parent("child", 1))),
    )
    .unwrap();
    revise_local_profile(root.path(), lib, &ancestor, 1, 7).unwrap();
    let exact =
        explain_behavior_profile(root.path(), lib, &leaf, 1, context(2, None, None, 8)).unwrap();
    assert_eq!(exact.effective_parallelism.get(), 5);
    assert_eq!(
        exact.lineage,
        [parent("leaf", 1), parent("child", 1), parent("ancestor", 1)]
    );
    assert_eq!(
        exact.source,
        BehaviorProfileValueSource::ProfileRevision(parent("ancestor", 1))
    );
    for (ctx, want, source) in [
        (
            context(2, Some(6), None, 8),
            6,
            BehaviorProfileValueSource::GroupOverride,
        ),
        (
            context(2, Some(6), Some(3), 4),
            3,
            BehaviorProfileValueSource::OperationOverride,
        ),
        (
            context(0, Some(0), Some(3), 8),
            3,
            BehaviorProfileValueSource::OperationOverride,
        ),
    ] {
        let result = explain_behavior_profile(root.path(), lib, &leaf, 1, ctx).unwrap();
        assert_eq!(result.effective_parallelism.get(), want);
        assert_eq!(result.source, source);
        assert_eq!(result.snapshot, exact.snapshot);
        assert_eq!(result.lineage, exact.lineage);
    }
    assert_eq!(
        explain_behavior_profile(root.path(), lib, &leaf, 1, context(2, None, None, 4)),
        Err(ProfileStoreError::Policy(ProfileError::ExceedsCeiling {
            requested: 5,
            ceiling: 4
        }))
    );
    assert_eq!(
        explain_behavior_profile(root.path(), lib, &leaf, 1, context(2, None, Some(0), 8)),
        Err(ProfileStoreError::Policy(ProfileError::Zero))
    );
    let empty = key("empty");
    revise_behavior_profile(root.path(), lib, &empty, 0, &input(None, None)).unwrap();
    let default =
        explain_behavior_profile(root.path(), lib, &empty, 1, context(2, None, None, 8)).unwrap();
    assert_eq!(default.effective_parallelism.get(), 2);
    assert_eq!(default.source, BehaviorProfileValueSource::Default);
    assert_eq!(default.lineage, [parent("empty", 1)]);
    // Explanation and current replacements never rewrite the desired receipt.
    assert_eq!(
        revise_behavior_profile(
            root.path(),
            lib,
            &leaf,
            0,
            &input(None, Some(parent("child", 1)))
        )
        .unwrap(),
        exact.snapshot
    );
}

#[test]
fn missing_exact_or_other_library_parent_does_not_create_a_revision() {
    let root = tempfile::tempdir().unwrap();
    let a = library(root.path(), "a");
    let b = library(root.path(), "b");
    revise_local_profile(root.path(), b, &key("parent"), 0, 7).unwrap();
    let child = key("child-private-name");
    let error = revise_behavior_profile(
        root.path(),
        a,
        &child,
        0,
        &input(None, Some(parent("parent", 1))),
    )
    .unwrap_err();
    let ProfileStoreError::Inheritance(diagnostic) = &error else {
        panic!("missing parent must be classified");
    };
    assert_eq!(diagnostic.issue, ProfileInheritanceIssue::MissingRevision);
    assert_eq!(
        diagnostic.path,
        [parent("child-private-name", 1), parent("parent", 1)]
    );
    assert!(!error.to_string().contains("child-private-name"));
    assert!(!format!("{error:?}").contains("child-private-name"));
    assert_eq!(
        explain_behavior_profile(root.path(), a, &child, 1, context(1, None, None, 8)),
        Err(ProfileStoreError::NotFound)
    );
    revise_local_profile(root.path(), a, &key("parent"), 0, 5).unwrap();
    revise_behavior_profile(
        root.path(),
        a,
        &child,
        0,
        &input(None, Some(parent("parent", 1))),
    )
    .unwrap();
    assert_eq!(
        explain_behavior_profile(root.path(), a, &child, 1, context(1, None, None, 8))
            .unwrap()
            .effective_parallelism
            .get(),
        5
    );
    assert_eq!(
        explain_behavior_profile(root.path(), b, &child, 1, context(1, None, None, 8)),
        Err(ProfileStoreError::NotFound)
    );
    let missing = revise_behavior_profile(
        root.path(),
        a,
        &key("next"),
        0,
        &input(None, Some(parent("parent", 2))),
    )
    .unwrap_err();
    assert!(
        matches!(missing,ProfileStoreError::Inheritance(d) if d.issue==ProfileInheritanceIssue::MissingRevision&&d.path.last()==Some(&parent("parent",2)))
    );
    assert_eq!(
        revise_behavior_profile(
            root.path(),
            LibraryId(999),
            &key("next"),
            0,
            &input(None, None)
        ),
        Err(ProfileStoreError::NotFound)
    );
}

#[test]
fn self_cycle_and_seventeenth_layer_are_rejected_without_storing_a_receipt() {
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "bounded-profile");
    let cycle = revise_behavior_profile(
        root.path(),
        lib,
        &key("self"),
        0,
        &input(None, Some(parent("self", 1))),
    )
    .unwrap_err();
    assert!(
        matches!(cycle,ProfileStoreError::Inheritance(d) if d.issue==ProfileInheritanceIssue::Cycle&&d.path==[parent("self",1),parent("self",1)])
    );
    for n in 1..=16 {
        let ancestor = if n == 1 {
            None
        } else {
            Some(parent(&format!("node-{}", n - 1), 1))
        };
        let value = if n == 1 { Some(3) } else { None };
        revise_behavior_profile(
            root.path(),
            lib,
            &key(&format!("node-{n}")),
            0,
            &input(value, ancestor),
        )
        .unwrap();
    }
    let resolved = explain_behavior_profile(
        root.path(),
        lib,
        &key("node-16"),
        1,
        context(1, None, None, 8),
    )
    .unwrap();
    assert_eq!(resolved.effective_parallelism.get(), 3);
    assert_eq!(resolved.lineage.len(), 16);
    let too_deep = revise_behavior_profile(
        root.path(),
        lib,
        &key("node-17"),
        0,
        &input(None, Some(parent("node-16", 1))),
    )
    .unwrap_err();
    let ProfileStoreError::Inheritance(d) = too_deep else {
        panic!("depth must be explicit");
    };
    assert_eq!(d.issue, ProfileInheritanceIssue::DepthExceeded);
    assert_eq!(d.path.len(), 16);
    assert_eq!(d.path[0], parent("node-17", 1));
    assert_eq!(d.next, Some(parent("node-1", 1)));
    assert_eq!(
        explain_behavior_profile(
            root.path(),
            lib,
            &key("node-17"),
            1,
            context(1, None, None, 8)
        ),
        Err(ProfileStoreError::NotFound)
    );
}

#[test]
fn invalid_primitive_requests_fail_before_opening_missing_state() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("absent");
    let name = key("valid");
    for lib in [LibraryId(0), LibraryId(i64::MAX as u128 + 1)] {
        assert_eq!(
            revise_behavior_profile(&missing, lib, &name, 0, &input(None, None)),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    for expected in [i64::MAX as u64, u64::MAX] {
        assert_eq!(
            revise_behavior_profile(&missing, LibraryId(1), &name, expected, &input(None, None)),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    for revision in [0, u64::MAX] {
        assert_eq!(
            revise_behavior_profile(
                &missing,
                LibraryId(1),
                &name,
                0,
                &input(None, Some(parent("parent", revision)))
            ),
            Err(ProfileStoreError::InvalidRequest)
        );
        assert_eq!(
            explain_behavior_profile(
                &missing,
                LibraryId(1),
                &name,
                revision,
                context(1, None, None, 8)
            ),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    assert_eq!(
        explain_behavior_profile(&missing, LibraryId(1), &name, 1, context(1, None, None, 0)),
        Err(ProfileStoreError::Policy(ProfileError::InvalidCeiling))
    );
    assert!(!missing.exists());
}

#[test]
fn store_client_shares_typed_resolution_and_acknowledged_owner_lifetime() {
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "actor-profile");
    revise_local_profile(root.path(), lib, &key("parent"), 0, 5).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let client = owner.client();
        let name = key("child");
        let payload = input(None, Some(parent("parent", 1)));
        let saved = client
            .revise_behavior_profile(lib, &name, 0, &payload)
            .await
            .unwrap();
        let explained = client
            .explain_behavior_profile(lib, &name, 1, context(1, None, None, 8))
            .await
            .unwrap();
        assert_eq!(explained.snapshot, saved);
        assert_eq!(explained.effective_parallelism.get(), 5);
        assert!(StoreOwner::open(root.path(), NonZeroU16::MIN).is_err());
        let missing = client
            .revise_behavior_profile(
                lib,
                &key("missing"),
                0,
                &input(None, Some(parent("absent", 1))),
            )
            .await;
        assert!(
            matches!(missing,Err(RequestError::Operation(ProfileStoreError::Inheritance(d))) if d.issue==ProfileInheritanceIssue::MissingRevision)
        );
        assert_eq!(
            client
                .revise_behavior_profile(lib, &name, 0, &payload)
                .await
                .unwrap(),
            saved
        );
        owner.shutdown().await.unwrap();
        assert!(
            client
                .explain_behavior_profile(lib, &name, 1, context(1, None, None, 8))
                .await
                .is_err()
        );
    });
    assert_eq!(
        explain_behavior_profile(
            root.path(),
            lib,
            &key("child"),
            1,
            context(1, None, None, 8)
        )
        .unwrap()
        .effective_parallelism
        .get(),
        5
    );
}

async fn native_records(c: &mut sqlx::SqliteConnection) -> serde_json::Value {
    let legacy:Vec<(i64,String,i64,i64,i64)>=sqlx::query_as("SELECT library_id,profile_key,revision,schema_version,parallelism FROM local_profile_revisions ORDER BY library_id,profile_key,revision").fetch_all(&mut *c).await.unwrap();
    let headers:Vec<(i64,String,i64,i64)>=sqlx::query_as("SELECT library_id,profile_key,revision,schema_version FROM profile_revision_headers ORDER BY library_id,profile_key,revision").fetch_all(&mut *c).await.unwrap();
    type Sparse = (
        i64,
        String,
        i64,
        i64,
        Option<i64>,
        Option<String>,
        Option<i64>,
    );
    let sparse:Vec<Sparse>=sqlx::query_as("SELECT library_id,profile_key,revision,schema_version,parallelism,parent_key,parent_revision FROM profile_revisions_v2 ORDER BY library_id,profile_key,revision").fetch_all(&mut *c).await.unwrap();
    serde_json::json!({"legacy":legacy,"headers":headers,"sparse":sparse})
}

#[test]
fn native_default_pragmas_preserve_coupled_immutable_rows_and_transaction_rollback() {
    use sqlx::{ConnectOptions, Connection};
    let root = tempfile::tempdir().unwrap();
    let a = library(root.path(), "sql-a");
    let b = library(root.path(), "sql-b");
    assert_eq!((a.0, b.0), (1, 2));
    revise_local_profile(root.path(), a, &key("parent"), 0, 5).unwrap();
    revise_local_profile(root.path(), b, &key("other-only"), 0, 9).unwrap();
    revise_behavior_profile(
        root.path(),
        a,
        &key("child"),
        0,
        &input(None, Some(parent("parent", 1))),
    )
    .unwrap();
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        let version: String = sqlx::query_scalar("SELECT sqlite_version()")
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert_eq!(version, "3.54.1");
        let recursive: i64 = sqlx::query_scalar("PRAGMA recursive_triggers")
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert_eq!(recursive, 0);
        let trusted: i64 = sqlx::query_scalar("PRAGMA trusted_schema")
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert_eq!(trusted, 0);
        let before = native_records(&mut c).await;
        assert_eq!(before["headers"].as_array().unwrap().len(), 3);
        for statement in [
            "UPDATE profile_revision_headers SET schema_version=1 WHERE schema_version=2",
            "DELETE FROM profile_revision_headers",
            "INSERT OR REPLACE INTO profile_revision_headers VALUES(1,'child',1,2)",
            "INSERT INTO profile_revision_headers VALUES(1,'body-missing',1,2)",
            "UPDATE profile_revisions_v2 SET parallelism=9",
            "DELETE FROM profile_revisions_v2",
            "INSERT OR REPLACE INTO profile_revisions_v2(library_id,profile_key,revision,parallelism) VALUES(1,'child',1,9)",
            "INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parent_key,parent_revision) VALUES(1,'child',2,'missing',1)",
            "INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parent_key,parent_revision) VALUES(1,'child',2,'other-only',1)",
            "INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parent_key,parent_revision) VALUES(1,'child',2,'child',2)",
            "INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parent_key) VALUES(1,'child',2,'parent')",
            "INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parallelism) VALUES(1,'child',3,3)",
            "INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parallelism) VALUES(1,'child',2,0)",
            "INSERT INTO local_profile_revisions VALUES(1,'child',1,1,9)",
            "INSERT OR REPLACE INTO local_profile_revisions VALUES(1,'parent',1,1,9)",
        ] {
            assert!(sqlx::query(statement).execute(&mut c).await.is_err());
            assert_eq!(native_records(&mut c).await, before);
        }
        let mut tx = c.begin().await.unwrap();
        sqlx::query("INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parallelism) VALUES(1,'child',2,3)").execute(&mut *tx).await.unwrap();
        assert!(
            sqlx::query("INSERT INTO missing_profile_statement_fixture VALUES(1)")
                .execute(&mut *tx)
                .await
                .is_err()
        );
        tx.rollback().await.unwrap();
        assert_eq!(native_records(&mut c).await, before);
        let integrity: Vec<String> = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_all(&mut c)
            .await
            .unwrap();
        assert_eq!(integrity, ["ok"]);
        assert!(
            sqlx::query("PRAGMA foreign_key_check")
                .fetch_optional(&mut c)
                .await
                .unwrap()
                .is_none()
        );
        c.close().await.unwrap();
    });
}

#[test]
fn statement_failure_rolls_back_prior_native_trigger_effects_before_retry() {
    use sqlx::{ConnectOptions, Connection};
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "statement-profile");
    let name = key("child");
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(
            "CREATE TABLE profile_statement_observations(value INTEGER NOT NULL);
            CREATE TRIGGER profile_fixture_failure BEFORE INSERT ON profile_revisions_v2 BEGIN
                INSERT INTO profile_statement_observations VALUES(1);
                SELECT RAISE(FAIL,'fixture profile write failure');
            END;",
        )
        .execute(&mut c)
        .await
        .unwrap();
        c.close().await.unwrap();
    });
    drop(guard);
    let desired = input(Some(3), None);
    assert_eq!(
        revise_behavior_profile(root.path(), lib, &name, 0, &desired),
        Err(ProfileStoreError::Storage)
    );
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM profile_statement_observations),(SELECT count(*) FROM profile_revision_headers),(SELECT count(*) FROM profile_revisions_v2)").fetch_one(&mut c).await.unwrap();
        assert_eq!(counts, (0, 0, 0));
        sqlx::query("DROP TRIGGER profile_fixture_failure")
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(
        revise_behavior_profile(root.path(), lib, &name, 0, &desired)
            .unwrap()
            .revision,
        1
    );
    assert_eq!(
        explain_behavior_profile(root.path(), lib, &name, 1, context(1, None, None, 8))
            .unwrap()
            .effective_parallelism
            .get(),
        3
    );
}

#[test]
fn an_ignored_native_insert_cannot_acknowledge_a_missing_revision() {
    use sqlx::{ConnectOptions, Connection};
    for legacy in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let lib = library(root.path(), "ignored-profile");
        let name = key("child");
        let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            let statement = if legacy {
                "CREATE TRIGGER profile_fixture_ignored BEFORE INSERT ON local_profile_revisions BEGIN SELECT RAISE(IGNORE); END;"
            } else {
                "CREATE TRIGGER profile_fixture_ignored BEFORE INSERT ON profile_revisions_v2 BEGIN SELECT RAISE(IGNORE); END;"
            };
            sqlx::query(statement).execute(&mut c).await.unwrap();
            c.close().await.unwrap();
        });
        drop(guard);
        if legacy {
            assert_eq!(
                revise_local_profile(root.path(), lib, &name, 0, 3),
                Err(ProfileStoreError::Integrity)
            );
        } else {
            assert_eq!(
                revise_behavior_profile(root.path(), lib, &name, 0, &input(Some(3), None)),
                Err(ProfileStoreError::Integrity)
            );
        }
        let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM local_profile_revisions),(SELECT count(*) FROM profile_revisions_v2),(SELECT count(*) FROM profile_revision_headers)").fetch_one(&mut c).await.unwrap();
            assert_eq!(counts, (0, 0, 0));
            sqlx::query("DROP TRIGGER profile_fixture_ignored")
                .execute(&mut c)
                .await
                .unwrap();
            c.close().await.unwrap();
        });
        drop(guard);
        if legacy {
            assert_eq!(
                revise_local_profile(root.path(), lib, &name, 0, 3)
                    .unwrap()
                    .revision,
                1
            );
        } else {
            assert_eq!(
                revise_behavior_profile(root.path(), lib, &name, 0, &input(Some(3), None))
                    .unwrap()
                    .revision,
                1
            );
        }
    }
}
