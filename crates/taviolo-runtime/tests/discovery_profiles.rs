use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        InitialBackfill,
    },
    subscriptions::intervals::IntervalCatchUp,
};
use taviolo_runtime::persistence::{
    local_authority::{ProvisioningKey, provision_local_scope},
    local_profiles::{
        BehaviorProfileInput, BehaviorProfileValueSource, DiscoveryProfileContext,
        DiscoveryProfileInput, DiscoveryProfileValueSource, LibraryId, ProfileKey, ProfileParent,
        ProfileResolutionContext, ProfileStoreError, explain_discovery_profile,
        revise_behavior_profile, revise_discovery_profile, revise_local_profile,
    },
};

fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}
fn key(value: &str) -> ProfileKey {
    ProfileKey::parse(value).unwrap()
}
fn parent(name: &str, revision: u64) -> ProfileParent {
    ProfileParent {
        key: key(name),
        revision,
    }
}
fn library(root: &std::path::Path, name: &str) -> LibraryId {
    provision_local_scope(root, &ProvisioningKey::parse(name).unwrap())
        .unwrap()
        .library
}
fn context() -> DiscoveryProfileContext {
    DiscoveryProfileContext {
        parallelism: ProfileResolutionContext {
            default_parallelism: 2,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: 16,
        },
        default_discovery: DiscoveryPolicy {
            cadence: DiscoveryCadence {
                interval_seconds: n(300),
                catch_up: IntervalCatchUp::All,
            },
            recurring_item_limit: n(8),
            initial_backfill: InitialBackfill::AllDiscovered {
                admission_limit: n(2),
            },
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPatch::default(),
        subscription_discovery: DiscoveryPatch::default(),
        operation_discovery: DiscoveryPatch::default(),
        discovery_bounds: DiscoveryBounds {
            minimum_interval_seconds: n(30),
            max_recurring_items: 16,
            max_backfill_admissions: 4,
            max_recent_selection: 64,
        },
    }
}

#[test]
fn composite_profile_replays_exact_old_payload_after_later_heads_and_keeps_mixed_parent_history() {
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "discovery-profiles");
    revise_local_profile(root.path(), lib, &key("ancestor"), 0, 7).unwrap();
    revise_local_profile(root.path(), lib, &key("mixed"), 0, 5).unwrap();
    revise_behavior_profile(
        root.path(),
        lib,
        &key("mixed"),
        1,
        &BehaviorProfileInput {
            parallelism: None,
            parent: Some(parent("ancestor", 1)),
        },
    )
    .unwrap();
    let input = DiscoveryProfileInput {
        parallelism: None,
        parent: Some(parent("ancestor", 1)),
        discovery: DiscoveryPatch {
            cadence: Some(DiscoveryCadence {
                interval_seconds: n(60),
                catch_up: IntervalCatchUp::Latest,
            }),
            recurring_item_limit: Some(n(4)),
            initial_backfill: Some(InitialBackfill::Disabled),
            order: Some(CandidateOrder::NewestObserved),
        },
    };
    let stored = revise_discovery_profile(root.path(), lib, &key("mixed"), 2, &input).unwrap();
    assert_eq!((stored.schema_version, stored.revision), (3, 3));
    assert_eq!(stored.discovery, input.discovery);
    assert_eq!(stored.parent, input.parent);
    revise_local_profile(root.path(), lib, &key("ancestor"), 1, 9).unwrap();
    let explained =
        explain_discovery_profile(root.path(), lib, &key("mixed"), 3, context()).unwrap();
    assert_eq!(explained.snapshot, stored);
    assert_eq!(explained.parallelism.value.get(), 7);
    assert_eq!(
        explained.parallelism.source,
        BehaviorProfileValueSource::ProfileRevision(parent("ancestor", 1))
    );
    assert_eq!(explained.policy.cadence.interval_seconds.get(), 60);
    assert_eq!(explained.policy.initial_backfill, InitialBackfill::Disabled);
    assert_eq!(
        explained.lineage,
        vec![parent("mixed", 3), parent("ancestor", 1)]
    );
    assert_eq!(
        explained.origins.cadence,
        DiscoveryProfileValueSource::ProfileRevision(parent("mixed", 3))
    );
    let later = DiscoveryProfileInput {
        parallelism: Some(NonZeroU16::new(3).unwrap()),
        parent: None,
        discovery: DiscoveryPatch::default(),
    };
    revise_discovery_profile(root.path(), lib, &key("mixed"), 3, &later).unwrap();
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("mixed"), 2, &input).unwrap(),
        stored
    );
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("mixed"), 2, &later),
        Err(ProfileStoreError::Conflict)
    );
    assert_eq!(
        revise_local_profile(root.path(), lib, &key("mixed"), 0, 5)
            .unwrap()
            .revision,
        1
    );
    let mut changed = input.clone();
    changed.discovery.recurring_item_limit = Some(n(5));
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("mixed"), 2, &changed),
        Err(ProfileStoreError::Conflict)
    );
    let mut changed = input.clone();
    changed.parallelism = NonZeroU16::new(5);
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("mixed"), 2, &changed),
        Err(ProfileStoreError::Conflict)
    );
    let mut changed = input.clone();
    changed.parent = None;
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("mixed"), 2, &changed),
        Err(ProfileStoreError::Conflict)
    );
    assert_eq!(
        revise_discovery_profile(
            root.path(),
            lib,
            &key("mixed"),
            0,
            &DiscoveryProfileInput {
                parallelism: NonZeroU16::new(5),
                parent: None,
                discovery: DiscoveryPatch::default()
            }
        ),
        Err(ProfileStoreError::Conflict)
    );
    assert_eq!(
        revise_discovery_profile(
            root.path(),
            lib,
            &key("mixed"),
            1,
            &DiscoveryProfileInput {
                parallelism: None,
                parent: Some(parent("ancestor", 1)),
                discovery: DiscoveryPatch::default()
            }
        ),
        Err(ProfileStoreError::Conflict)
    );
    let sparse = explain_discovery_profile(root.path(), lib, &key("mixed"), 2, context()).unwrap();
    assert_eq!(sparse.snapshot.schema_version, 2);
    assert_eq!(sparse.snapshot.discovery, DiscoveryPatch::default());
    assert_eq!(sparse.parallelism.value.get(), 7);
    assert_eq!(
        sparse.origins.initial_backfill,
        DiscoveryProfileValueSource::Default
    );
}

#[test]
fn persisted_discovery_fields_keep_independent_layer_origins_and_fresh_unclamped_bounds() {
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "layered-discovery");
    let template = DiscoveryProfileInput {
        parallelism: Some(NonZeroU16::new(7).unwrap()),
        parent: None,
        discovery: DiscoveryPatch {
            cadence: Some(DiscoveryCadence {
                interval_seconds: n(120),
                catch_up: IntervalCatchUp::All,
            }),
            recurring_item_limit: Some(n(4)),
            initial_backfill: Some(InitialBackfill::MostRecentObserved {
                selection_limit: n(32),
                admission_limit: n(2),
            }),
            order: Some(CandidateOrder::NewestObserved),
        },
    };
    revise_discovery_profile(root.path(), lib, &key("template"), 0, &template).unwrap();
    let child = DiscoveryProfileInput {
        parallelism: None,
        parent: Some(parent("template", 1)),
        discovery: DiscoveryPatch::default(),
    };
    revise_discovery_profile(root.path(), lib, &key("child"), 0, &child).unwrap();
    let mut ctx = context();
    ctx.group_discovery.cadence = Some(DiscoveryCadence {
        interval_seconds: n(45),
        catch_up: IntervalCatchUp::Latest,
    });
    ctx.subscription_discovery.recurring_item_limit = Some(n(2));
    ctx.operation_discovery.initial_backfill = Some(InitialBackfill::Disabled);
    ctx.discovery_bounds.max_backfill_admissions = 0;
    let explained = explain_discovery_profile(root.path(), lib, &key("child"), 1, ctx).unwrap();
    assert_eq!(explained.policy.cadence.interval_seconds.get(), 45);
    assert_eq!(explained.policy.recurring_item_limit.get(), 2);
    assert_eq!(explained.policy.initial_backfill, InitialBackfill::Disabled);
    assert_eq!(explained.policy.order, CandidateOrder::NewestObserved);
    assert_eq!(
        explained.origins.cadence,
        DiscoveryProfileValueSource::GroupOverride
    );
    assert_eq!(
        explained.origins.recurring_item_limit,
        DiscoveryProfileValueSource::SubscriptionOverride
    );
    assert_eq!(
        explained.origins.initial_backfill,
        DiscoveryProfileValueSource::OperationOverride
    );
    assert_eq!(
        explained.origins.order,
        DiscoveryProfileValueSource::ProfileRevision(parent("template", 1))
    );
    assert_eq!(explained.bounds, ctx.discovery_bounds);
    let mut complete = ctx;
    complete.operation_discovery.cadence = Some(context().default_discovery.cadence);
    complete.operation_discovery.recurring_item_limit = Some(n(1));
    complete.operation_discovery.order = Some(CandidateOrder::OldestObserved);
    complete.parallelism.operation_parallelism = Some(3);
    assert_eq!(
        explain_discovery_profile(root.path(), lib, &key("child"), 1, complete)
            .unwrap()
            .lineage,
        vec![parent("child", 1), parent("template", 1)]
    );
    let mut scalar = context();
    scalar.parallelism.operator_ceiling = 4;
    assert!(matches!(
        explain_discovery_profile(root.path(), lib, &key("child"), 1, scalar),
        Err(ProfileStoreError::Policy(_))
    ));
    scalar.parallelism.operation_parallelism = Some(3);
    let replaced = explain_discovery_profile(root.path(), lib, &key("child"), 1, scalar).unwrap();
    assert_eq!(replaced.parallelism.value.get(), 3);
    assert_eq!(
        replaced.parallelism.source,
        BehaviorProfileValueSource::OperationOverride
    );
    assert_eq!(replaced.snapshot.parallelism, None);
    let mut stricter = context();
    stricter.discovery_bounds.max_recent_selection = 16;
    assert!(matches!(
        explain_discovery_profile(root.path(), lib, &key("child"), 1, stricter),
        Err(ProfileStoreError::DiscoveryPolicy(_))
    ));
    let mut newer = template;
    newer.discovery.recurring_item_limit = Some(n(12));
    revise_discovery_profile(root.path(), lib, &key("template"), 1, &newer).unwrap();
    assert_eq!(
        explain_discovery_profile(root.path(), lib, &key("child"), 1, context())
            .unwrap()
            .policy
            .recurring_item_limit
            .get(),
        4
    );
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn fixture(root: &std::path::Path, sql: &'static str) {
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
        let row=sqlx::query_as("SELECT (SELECT count(*) FROM profile_revision_headers),(SELECT count(*) FROM profile_revisions_v3),(SELECT count(*) FROM profile_statement_observations)").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        row
    })
}

#[test]
fn discovery_profile_ancestry_is_exact_scoped_and_bounded_before_any_revision_is_appended() {
    use taviolo_runtime::persistence::local_profiles::ProfileInheritanceIssue;
    let root = tempfile::tempdir().unwrap();
    let a = library(root.path(), "discovery-a");
    let b = library(root.path(), "discovery-b");
    let empty = DiscoveryProfileInput::default();
    revise_discovery_profile(root.path(), b, &key("other-only"), 0, &empty).unwrap();
    let mut child = empty.clone();
    child.parent = Some(parent("other-only", 1));
    assert!(
        matches!(revise_discovery_profile(root.path(),a,&key("child"),0,&child),Err(ProfileStoreError::Inheritance(d)) if d.issue==ProfileInheritanceIssue::MissingRevision)
    );
    assert_eq!(
        explain_discovery_profile(root.path(), a, &key("child"), 1, context()),
        Err(ProfileStoreError::NotFound)
    );
    child.parent = Some(parent("child", 1));
    assert!(
        matches!(revise_discovery_profile(root.path(),a,&key("child"),0,&child),Err(ProfileStoreError::Inheritance(d)) if d.issue==ProfileInheritanceIssue::Cycle)
    );
    for index in 1..=16 {
        let input = DiscoveryProfileInput {
            parallelism: None,
            parent: if index == 1 {
                None
            } else {
                Some(parent(&format!("depth-{}", index - 1), 1))
            },
            discovery: DiscoveryPatch::default(),
        };
        revise_discovery_profile(root.path(), a, &key(&format!("depth-{index}")), 0, &input)
            .unwrap();
    }
    assert_eq!(
        explain_discovery_profile(root.path(), a, &key("depth-16"), 1, context())
            .unwrap()
            .lineage
            .len(),
        16
    );
    child.parent = Some(parent("depth-16", 1));
    assert!(
        matches!(revise_discovery_profile(root.path(),a,&key("depth-17"),0,&child),Err(ProfileStoreError::Inheritance(d)) if d.issue==ProfileInheritanceIssue::DepthExceeded)
    );
    assert_eq!(
        explain_discovery_profile(root.path(), a, &key("depth-17"), 1, context()),
        Err(ProfileStoreError::NotFound)
    );
    child.parent = Some(parent("depth-1", 2));
    assert!(
        matches!(revise_discovery_profile(root.path(),a,&key("missing-exact"),0,&child),Err(ProfileStoreError::Inheritance(d)) if d.issue==ProfileInheritanceIssue::MissingRevision)
    );
    assert_eq!(
        explain_discovery_profile(root.path(), b, &key("depth-1"), 1, context()),
        Err(ProfileStoreError::NotFound)
    );
}

#[test]
fn impossible_discovery_profile_handles_fail_before_missing_state_is_opened() {
    use taviolo_core::policy::ProfileError;
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("not-created");
    let name = key("private-profile-name");
    let input = DiscoveryProfileInput::default();
    for lib in [LibraryId(0), LibraryId(i64::MAX as u128 + 1)] {
        assert_eq!(
            revise_discovery_profile(&missing, lib, &name, 0, &input),
            Err(ProfileStoreError::InvalidRequest)
        );
        assert_eq!(
            explain_discovery_profile(&missing, lib, &name, 1, context()),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    for requested in [0, i64::MAX as u64 + 1, u64::MAX] {
        assert_eq!(
            explain_discovery_profile(&missing, LibraryId(1), &name, requested, context()),
            Err(ProfileStoreError::InvalidRequest)
        );
        let mut bad = input.clone();
        bad.parent = Some(ProfileParent {
            key: name.clone(),
            revision: requested,
        });
        assert_eq!(
            revise_discovery_profile(&missing, LibraryId(1), &name, 0, &bad),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    for expected in [i64::MAX as u64, u64::MAX] {
        assert_eq!(
            revise_discovery_profile(&missing, LibraryId(1), &name, expected, &input),
            Err(ProfileStoreError::InvalidRequest)
        );
    }
    let mut ctx = context();
    ctx.parallelism.operator_ceiling = 0;
    assert_eq!(
        explain_discovery_profile(&missing, LibraryId(1), &name, 1, ctx),
        Err(ProfileStoreError::Policy(ProfileError::InvalidCeiling))
    );
    assert!(!missing.exists());
    assert!(!format!("{input:?} {ctx:?}").contains("private-profile-name"));
}

#[test]
fn composite_profile_store_client_shares_resolution_and_closes_before_native_reopen() {
    use taviolo_runtime::persistence::store::{RequestError, StoreOwner};
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "discovery-owner");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let input = DiscoveryProfileInput {
        parallelism: Some(NonZeroU16::new(5).unwrap()),
        parent: None,
        discovery: DiscoveryPatch {
            initial_backfill: Some(InitialBackfill::Disabled),
            ..DiscoveryPatch::default()
        },
    };
    block_on(async {
        let client = owner.client();
        let name = key("owner-child");
        let saved = client
            .revise_discovery_profile(lib, &name, 0, &input)
            .await
            .unwrap();
        let explained = client
            .explain_discovery_profile(lib, &name, 1, context())
            .await
            .unwrap();
        assert_eq!(explained.snapshot, saved);
        assert_eq!(explained.parallelism.value.get(), 5);
        assert!(StoreOwner::open(root.path(), NonZeroU16::MIN).is_err());
        let mut stale = context();
        stale.discovery_bounds.max_recurring_items = 0;
        assert!(matches!(
            client.explain_discovery_profile(lib, &name, 1, stale).await,
            Err(RequestError::Operation(ProfileStoreError::DiscoveryPolicy(
                _
            )))
        ));
        assert_eq!(
            client
                .revise_discovery_profile(lib, &name, 0, &input)
                .await
                .unwrap(),
            saved
        );
        owner.shutdown().await.unwrap();
        assert!(
            client
                .explain_discovery_profile(lib, &name, 1, context())
                .await
                .is_err()
        );
    });
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("owner-child"), 0, &input)
            .unwrap()
            .revision,
        1
    );
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn composite_profile_failed_and_ignored_statements_roll_back_before_identical_retry() {
    for mode in ["failed", "ignored"] {
        let root = tempfile::tempdir().unwrap();
        let lib = library(root.path(), "discovery-statement");
        fixture(
            root.path(),
            "CREATE TABLE profile_statement_observations(value INTEGER NOT NULL);",
        );
        if mode == "failed" {
            fixture(
                root.path(),
                "CREATE TRIGGER profile_composite_fixture BEFORE INSERT ON profile_revisions_v3 BEGIN INSERT INTO profile_statement_observations VALUES(1); SELECT RAISE(FAIL,'owned statement fixture'); END;",
            );
        } else {
            fixture(
                root.path(),
                "CREATE TRIGGER profile_composite_fixture BEFORE INSERT ON profile_revisions_v3 BEGIN INSERT INTO profile_statement_observations VALUES(1); SELECT RAISE(IGNORE); END;",
            );
        }
        let input = DiscoveryProfileInput::default();
        let result = revise_discovery_profile(root.path(), lib, &key("statement"), 0, &input);
        assert_eq!(
            result,
            Err(if mode == "failed" {
                ProfileStoreError::Storage
            } else {
                ProfileStoreError::Integrity
            })
        );
        assert_eq!(counts(root.path()), (0, 0, 0));
        fixture(root.path(), "DROP TRIGGER profile_composite_fixture;");
        let saved =
            revise_discovery_profile(root.path(), lib, &key("statement"), 0, &input).unwrap();
        assert_eq!(saved.revision, 1);
        assert_eq!(counts(root.path()), (1, 1, 0));
        assert_eq!(
            revise_discovery_profile(root.path(), lib, &key("statement"), 0, &input).unwrap(),
            saved
        );
    }
}

#[test]
fn composite_profile_deferred_commit_failure_is_unknown_and_closed_before_exact_retry() {
    let root = tempfile::tempdir().unwrap();
    let lib = library(root.path(), "discovery-deferred");
    fixture(
        root.path(),
        "CREATE TABLE profile_statement_observations(value INTEGER NOT NULL REFERENCES authority_libraries(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER profile_composite_fixture AFTER INSERT ON profile_revisions_v3 BEGIN INSERT INTO profile_statement_observations VALUES(9223372036854775807); END;",
    );
    let input = DiscoveryProfileInput::default();
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("deferred"), 0, &input),
        Err(ProfileStoreError::OutcomeUnknown)
    );
    assert_eq!(counts(root.path()), (0, 0, 0));
    fixture(root.path(), "DROP TRIGGER profile_composite_fixture;");
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("deferred"), 0, &input)
            .unwrap()
            .revision,
        1
    );
    assert_eq!(counts(root.path()), (1, 1, 0));
}

#[test]
#[ignore = "owned child for the composite-profile native recovery test"]
fn discovery_profile_consumer_child() {
    use std::io::{Read, Write};
    use taviolo_runtime::persistence::store::StoreOwner;
    let root = std::path::PathBuf::from(
        std::env::var_os("TAVIOLO_DISCOVERY_PROFILE_FIXTURE").expect("owned fixture"),
    );
    assert_eq!(
        std::fs::read(root.join("discovery-profile-fixture")).unwrap(),
        b"owned synthetic profile recovery"
    );
    let lib = library(&root, "profile-child");
    revise_local_profile(&root, lib, &key("parent"), 0, 7).unwrap();
    let input = DiscoveryProfileInput {
        parallelism: None,
        parent: Some(parent("parent", 1)),
        discovery: DiscoveryPatch {
            cadence: Some(DiscoveryCadence {
                interval_seconds: n(90),
                catch_up: IntervalCatchUp::Latest,
            }),
            recurring_item_limit: Some(n(4)),
            initial_backfill: Some(InitialBackfill::MostRecentObserved {
                selection_limit: n(32),
                admission_limit: n(2),
            }),
            order: Some(CandidateOrder::NewestObserved),
        },
    };
    let saved = revise_discovery_profile(&root, lib, &key("durable"), 0, &input).unwrap();
    assert_eq!(saved.revision, 1);
    // Keep the normal actor and native connection live until the parent's kill.
    let _owner = StoreOwner::open(&root, NonZeroU16::new(8).unwrap()).unwrap();
    std::io::stdout()
        .write_all(b"\nDISCOVERY-PROFILE-DURABLE\n")
        .unwrap();
    std::io::stdout().flush().unwrap();
    let _ = std::io::stdin().read(&mut [0]).unwrap();
    panic!("owned child must be killed");
}

#[test]
fn composite_snapshot_survives_owned_process_kill_and_exact_retry_after_later_profile_heads() {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("discovery-profile-fixture"),
        b"owned synthetic profile recovery",
    )
    .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "discovery_profile_consumer_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("TAVIOLO_DISCOVERY_PROFILE_FIXTURE", root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (sender, receiver) = mpsc::sync_channel(1);
    let reader = std::thread::spawn(move || {
        let mut input = BufReader::new(stdout.take(16_384));
        let mut line = String::new();
        for _ in 0..64 {
            line.clear();
            if input.read_line(&mut line).unwrap() == 0 {
                break;
            }
            if line.trim_end() == "DISCOVERY-PROFILE-DURABLE" {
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
    reader.join().unwrap();
    let errors = errors.join().unwrap();
    assert!(
        reached.is_ok(),
        "owned profile child failed before its durable checkpoint: {}",
        String::from_utf8_lossy(&errors)
    );
    assert!(killed.is_ok() && !status.success());
    let lib = library(root.path(), "profile-child");
    let input = DiscoveryProfileInput {
        parallelism: None,
        parent: Some(parent("parent", 1)),
        discovery: DiscoveryPatch {
            cadence: Some(DiscoveryCadence {
                interval_seconds: n(90),
                catch_up: IntervalCatchUp::Latest,
            }),
            recurring_item_limit: Some(n(4)),
            initial_backfill: Some(InitialBackfill::MostRecentObserved {
                selection_limit: n(32),
                admission_limit: n(2),
            }),
            order: Some(CandidateOrder::NewestObserved),
        },
    };
    let original = revise_discovery_profile(root.path(), lib, &key("durable"), 0, &input).unwrap();
    assert_eq!((original.schema_version, original.revision), (3, 1));
    revise_local_profile(root.path(), lib, &key("parent"), 1, 9).unwrap();
    let next = DiscoveryProfileInput {
        parallelism: NonZeroU16::new(3),
        parent: None,
        discovery: DiscoveryPatch {
            initial_backfill: Some(InitialBackfill::Disabled),
            ..DiscoveryPatch::default()
        },
    };
    revise_discovery_profile(root.path(), lib, &key("durable"), 1, &next).unwrap();
    assert_eq!(
        revise_discovery_profile(root.path(), lib, &key("durable"), 0, &input).unwrap(),
        original
    );
    let explained =
        explain_discovery_profile(root.path(), lib, &key("durable"), 1, context()).unwrap();
    assert_eq!(explained.snapshot, original);
    assert_eq!(explained.parallelism.value.get(), 7);
    assert_eq!(explained.policy.cadence.interval_seconds.get(), 90);
    assert_eq!(
        explained.policy.initial_backfill,
        InitialBackfill::MostRecentObserved {
            selection_limit: n(32),
            admission_limit: n(2)
        }
    );
    assert!(!root.path().join("acquisition.key").exists());
}
