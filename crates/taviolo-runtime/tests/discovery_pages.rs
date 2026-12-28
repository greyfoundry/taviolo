use std::{
    future::Future,
    num::{NonZeroU16, NonZeroU32},
};
use taviolo_core::security::Action;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, AcquisitionKey, DiscoveryCycleId, DiscoveryCycleKey,
        DiscoveryCycleSourceInput, DiscoveryEligibility, DiscoveryHttpItem, DiscoveryItemKey,
        DiscoveryPageEnd, DiscoveryPageInput, DiscoveryPageItemInput, DiscoveryPageKey,
        DiscoverySourceAliasInput, DiscoverySourceAliasKey, DiscoverySourceIdentifier,
        DiscoverySourceNamespace, DiscoverySourceRecord, HttpAcquisitionRequest, SourceUri,
    },
    local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
    store::{RequestError, StoreClient, StoreOwner},
};
fn block_on<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
fn open(root: &std::path::Path) -> StoreOwner {
    StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap()
}
fn setup(root: &std::path::Path) -> ProvisionedScope {
    let s = provision_local_scope(root, &ProvisioningKey::parse("page-consumer").unwrap()).unwrap();
    let owner = open(root);
    block_on(async {
        owner
            .client()
            .grant_local_action(s.principal, s.library, Action::CreateJob)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    s
}
async fn source(c: &StoreClient, s: ProvisionedScope, name: &str) -> DiscoverySourceRecord {
    c.register_discovery_source(
        s.principal,
        s.library,
        true,
        &DiscoverySourceNamespace::parse("page-account").unwrap(),
        &DiscoverySourceIdentifier::parse(name).unwrap(),
    )
    .await
    .unwrap()
    .source
}
async fn bound_cycle(c: &StoreClient, s: ProvisionedScope, name: &str) -> DiscoveryCycleId {
    let source = source(c, s, "creator-A").await;
    let id = c
        .open_discovery_cycle(
            s.principal,
            s.library,
            true,
            &DiscoveryCycleKey::parse(name).unwrap(),
            NonZeroU32::new(4).unwrap(),
        )
        .await
        .unwrap()
        .cycle
        .id;
    c.bind_discovery_cycle_source(
        s.principal,
        s.library,
        true,
        DiscoveryCycleSourceInput {
            cycle: id,
            source: source.id,
            alias: None,
        },
    )
    .await
    .unwrap();
    id
}
fn entry(index: u32, eligibility: DiscoveryEligibility) -> DiscoveryPageItemInput {
    DiscoveryPageItemInput {
        item: DiscoveryItemKey::parse(&format!("item-{index}")).unwrap(),
        eligibility,
    }
}
fn page(
    cycle: DiscoveryCycleId,
    key: &str,
    expected_previous: u64,
    end: DiscoveryPageEnd,
    items: Vec<DiscoveryPageItemInput>,
) -> DiscoveryPageInput {
    DiscoveryPageInput {
        cycle,
        key: DiscoveryPageKey::parse(key).unwrap(),
        expected_previous,
        observed_at: 100 + expected_previous as i64,
        end,
        items,
    }
}
fn item(cycle: DiscoveryCycleId, index: u32) -> DiscoveryHttpItem {
    DiscoveryHttpItem {
        cycle,
        item_key: DiscoveryItemKey::parse(&format!("item-{index}")).unwrap(),
        request_key: AcquisitionKey::parse(&format!("page-admission-{index}")).unwrap(),
        request: HttpAcquisitionRequest::new(
            SourceUri::from_owned(format!("https://fixture.invalid/page/{index}")).unwrap(),
            100,
            2,
        )
        .unwrap(),
    }
}

#[test]
fn six_seen_observations_and_four_actual_admissions_remain_distinct_after_replay_closure_and_restart()
 {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let (input, reference, jobs) = block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "six-four").await;
        let input = page(
            cycle,
            "first-six",
            0,
            DiscoveryPageEnd::Exhausted,
            (1..=6)
                .map(|n| entry(n, DiscoveryEligibility::Eligible))
                .collect(),
        );
        let saved = c
            .record_discovery_page(s.principal, s.library, true, input.clone())
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.page.reference.sequence.get(), 1);
        assert_eq!(saved.page.reference.cycle, cycle);
        assert_eq!(saved.page.items.len(), 6);
        assert_eq!(saved.page.cycle.admitted, 0);
        assert!(saved.page.current);
        assert!(
            saved
                .page
                .items
                .iter()
                .all(|v| v.eligibility == DiscoveryEligibility::Eligible && v.admission.is_none())
        );
        assert!(!root.path().join("acquisition.key").exists());
        let mut jobs = Vec::new();
        for n in 1..=4 {
            let admitted = c
                .admit_discovery_http_item(
                    s.principal,
                    s.library,
                    true,
                    item(cycle, n),
                    NonZeroU32::new(16).unwrap(),
                )
                .await
                .unwrap();
            jobs.push(admitted.record.id);
        }
        assert_eq!(
            c.admit_discovery_http_item(
                s.principal,
                s.library,
                true,
                item(cycle, 5),
                NonZeroU32::new(16).unwrap()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::CycleBudgetExhausted
            ))
        );
        let current = c
            .inspect_discovery_page(s.principal, s.library, true, saved.page.reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.items.len(), 6);
        assert_eq!(current.cycle.admitted, 4);
        assert_eq!(
            current
                .items
                .iter()
                .filter(|v| v.admission.is_some())
                .count(),
            4
        );
        for (index, record) in current.items.iter().enumerate() {
            assert_eq!(
                record.item,
                DiscoveryItemKey::parse(&format!("item-{}", index + 1)).unwrap()
            );
            if index < 4 {
                let charge = record.admission.unwrap();
                assert_eq!(charge.job, jobs[index]);
                assert_eq!(charge.ordinal.get(), index as u32 + 1);
            } else {
                assert!(record.admission.is_none());
            }
        }
        c.close_discovery_cycle(s.principal, s.library, true, cycle)
            .await
            .unwrap();
        let replay = c
            .record_discovery_page(s.principal, s.library, true, input.clone())
            .await
            .unwrap();
        assert!(replay.replayed && replay.page.cycle.closed);
        assert_eq!(replay.page.cycle.admitted, 4);
        assert_eq!(
            replay
                .page
                .items
                .iter()
                .filter(|v| v.admission.is_some())
                .count(),
            4
        );
        owner.shutdown().await.unwrap();
        (input, saved.page.reference, jobs)
    });
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let current = c
            .inspect_discovery_page_head(s.principal, s.library, true, input.cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.reference, reference);
        assert!(current.cycle.closed);
        assert_eq!(current.cycle.admitted, 4);
        assert_eq!(
            current
                .items
                .iter()
                .filter_map(|v| v.admission.map(|a| a.job))
                .collect::<Vec<_>>(),
            jobs
        );
        let replay = c
            .record_discovery_page(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.page.reference, reference);
        assert_eq!(replay.page.cycle.admitted, 4);
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn ordered_page_history_replays_before_head_and_end_checks_without_rewriting_eligibility() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "history").await;
        let first = page(
            cycle,
            "page-1",
            0,
            DiscoveryPageEnd::More,
            vec![entry(1, DiscoveryEligibility::Undetermined)],
        );
        let one = c
            .record_discovery_page(s.principal, s.library, true, first.clone())
            .await
            .unwrap();
        let second = page(
            cycle,
            "page-2",
            1,
            DiscoveryPageEnd::More,
            vec![
                entry(2, DiscoveryEligibility::Ineligible),
                entry(1, DiscoveryEligibility::Eligible),
            ],
        );
        let two = c
            .record_discovery_page(s.principal, s.library, true, second.clone())
            .await
            .unwrap();
        assert_eq!(two.page.reference.sequence.get(), 2);
        assert_eq!(two.page.items.len(), 2);
        assert_eq!(two.page.cycle.admitted, 0);
        let old = c
            .inspect_discovery_page(s.principal, s.library, true, one.page.reference)
            .await
            .unwrap()
            .unwrap();
        assert!(!old.current);
        assert_eq!(old.items[0].eligibility, DiscoveryEligibility::Undetermined);
        assert!(old.items[0].admission.is_none());
        let replay = c
            .record_discovery_page(s.principal, s.library, true, first.clone())
            .await
            .unwrap();
        assert!(replay.replayed && !replay.page.current);
        assert_eq!(replay.page.reference, one.page.reference);
        let mut changed = first.clone();
        changed.items[0].eligibility = DiscoveryEligibility::Eligible;
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, changed)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::DiscoveryPageConflict
            ))
        );
        let mut changed = first.clone();
        changed.observed_at += 1;
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, changed)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::DiscoveryPageConflict
            ))
        );
        let mut changed = first.clone();
        changed.end = DiscoveryPageEnd::Exhausted;
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, changed)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::DiscoveryPageConflict
            ))
        );
        let mut changed = second;
        changed.items.swap(0, 1);
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, changed)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::DiscoveryPageConflict
            ))
        );
        let mut reused = first.clone();
        reused.expected_previous = 2;
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, reused)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::DiscoveryPageConflict
            ))
        );
        let head = c
            .inspect_discovery_page_head(s.principal, s.library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(head.reference, two.page.reference);
        let final_page = c
            .record_discovery_page(
                s.principal,
                s.library,
                true,
                page(cycle, "page-3", 2, DiscoveryPageEnd::Exhausted, vec![]),
            )
            .await
            .unwrap();
        assert_eq!(final_page.page.reference.sequence.get(), 3);
        assert!(final_page.page.items.is_empty());
        assert_eq!(
            c.record_discovery_page(
                s.principal,
                s.library,
                true,
                page(
                    cycle,
                    "page-4",
                    3,
                    DiscoveryPageEnd::More,
                    vec![entry(3, DiscoveryEligibility::Eligible)]
                )
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::DiscoveryPageConflict
            ))
        );
        c.close_discovery_cycle(s.principal, s.library, true, cycle)
            .await
            .unwrap();
        let replay = c
            .record_discovery_page(s.principal, s.library, true, first)
            .await
            .unwrap();
        assert!(replay.replayed && replay.page.cycle.closed && !replay.page.current);
        assert_eq!(
            replay.page.items[0].eligibility,
            DiscoveryEligibility::Undetermined
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn page_provenance_uses_the_pinned_source_and_every_read_or_retry_requires_current_scope() {
    let root = tempfile::tempdir().unwrap();
    let own = setup(root.path());
    let other =
        provision_local_scope(root.path(), &ProvisioningKey::parse("page-other").unwrap()).unwrap();
    let shared = ProvisionedScope {
        principal: own.principal,
        library: other.library,
    };
    assert_ne!(shared.principal.0, shared.library.0);
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        c.grant_local_action(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        let a = source(&c, shared, "creator-A").await;
        let b = source(&c, shared, "creator-B").await;
        let alias = DiscoverySourceAliasKey::parse("@mutable").unwrap();
        let first = c
            .revise_discovery_source_alias(
                shared.principal,
                shared.library,
                true,
                DiscoverySourceAliasInput {
                    namespace: a.namespace.clone(),
                    alias: alias.clone(),
                    expected_revision: 0,
                    target: Some(a.id),
                    observed_at: 100,
                },
            )
            .await
            .unwrap();
        let cycle = c
            .open_discovery_cycle(
                shared.principal,
                shared.library,
                true,
                &DiscoveryCycleKey::parse("alias-pages").unwrap(),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap()
            .cycle
            .id;
        c.bind_discovery_cycle_source(
            shared.principal,
            shared.library,
            true,
            DiscoveryCycleSourceInput {
                cycle,
                source: a.id,
                alias: Some(first.alias.reference),
            },
        )
        .await
        .unwrap();
        c.revise_discovery_source_alias(
            shared.principal,
            shared.library,
            true,
            DiscoverySourceAliasInput {
                namespace: a.namespace.clone(),
                alias: alias.clone(),
                expected_revision: 1,
                target: Some(b.id),
                observed_at: 200,
            },
        )
        .await
        .unwrap();
        c.revise_discovery_source_alias(
            shared.principal,
            shared.library,
            true,
            DiscoverySourceAliasInput {
                namespace: a.namespace,
                alias,
                expected_revision: 2,
                target: None,
                observed_at: 300,
            },
        )
        .await
        .unwrap();
        let input = page(
            cycle,
            "scoped",
            0,
            DiscoveryPageEnd::More,
            vec![entry(1, DiscoveryEligibility::Eligible)],
        );
        assert_eq!(
            c.record_discovery_page(own.principal, own.library, true, input.clone())
                .await,
            Err(RequestError::Operation(AcquisitionError::CycleNotFound))
        );
        let saved = c
            .record_discovery_page(shared.principal, shared.library, true, input.clone())
            .await
            .unwrap();
        assert_eq!(saved.page.binding.source, a.id);
        assert_eq!(saved.page.binding.alias, Some(first.alias.reference));
        assert_eq!(
            (saved.page.binding.principal, saved.page.binding.library),
            (shared.principal, shared.library)
        );
        assert_eq!(
            c.inspect_discovery_page(own.principal, own.library, true, saved.page.reference)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.inspect_discovery_page_head(own.principal, own.library, true, cycle)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            c.inspect_discovery_page(
                shared.principal,
                shared.library,
                false,
                saved.page.reference
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.revoke_local_grant(shared.principal, shared.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.record_discovery_page(shared.principal, shared.library, true, input)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_discovery_page(shared.principal, shared.library, true, saved.page.reference)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_discovery_page_head(shared.principal, shared.library, true, cycle)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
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
fn counts(root: &std::path::Path) -> (i64, i64, i64, i64, i64) {
    use sqlx::{ConnectOptions, Connection};
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let result=sqlx::query_as("SELECT (SELECT count(*) FROM discovery_page_heads),(SELECT count(*) FROM discovery_pages),(SELECT count(*) FROM discovery_page_entries),(SELECT coalesce(sum(admitted),0) FROM discovery_cycles),(SELECT count(*) FROM acquisition_jobs)").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        result
    })
}
#[test]
fn an_incomplete_persisted_head_is_refused_without_repair_or_fabricating_a_page() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let cycle = block_on(async {
        let id = bound_cycle(&owner.client(), s, "orphan").await;
        assert_eq!(id.get(), 1);
        owner.shutdown().await.unwrap();
        id
    });
    fixture_sql(
        root.path(),
        "INSERT INTO discovery_page_heads(cycle_id) VALUES(1);",
    );
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_discovery_page_head(s.principal, s.library, true, cycle)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        assert_eq!(
            c.record_discovery_page(
                s.principal,
                s.library,
                true,
                page(
                    cycle,
                    "orphan",
                    0,
                    DiscoveryPageEnd::More,
                    vec![entry(1, DiscoveryEligibility::Eligible)]
                )
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 0, 0, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn ignored_head_entry_body_and_advance_writes_never_acknowledge_partial_observations() {
    for sql in [
        "CREATE TRIGGER page_fixture BEFORE INSERT ON discovery_page_heads BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER page_fixture BEFORE INSERT ON discovery_page_entries WHEN NEW.ordinal=2 BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER page_fixture BEFORE INSERT ON discovery_pages BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER page_fixture BEFORE UPDATE OF last_sequence ON discovery_page_heads BEGIN SELECT RAISE(IGNORE); END;",
    ] {
        let root = tempfile::tempdir().unwrap();
        let s = setup(root.path());
        let owner = open(root.path());
        let cycle = block_on(async {
            let id = bound_cycle(&owner.client(), s, "ignored").await;
            owner.shutdown().await.unwrap();
            id
        });
        let input = page(
            cycle,
            "ignored",
            0,
            DiscoveryPageEnd::More,
            vec![
                entry(1, DiscoveryEligibility::Eligible),
                entry(2, DiscoveryEligibility::Undetermined),
            ],
        );
        fixture_sql(root.path(), sql);
        let owner = open(root.path());
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .record_discovery_page(s.principal, s.library, true, input.clone())
                    .await,
                Err(RequestError::Operation(AcquisitionError::Integrity))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (0, 0, 0, 0, 0));
        fixture_sql(root.path(), "DROP TRIGGER page_fixture;");
        let owner = open(root.path());
        block_on(async {
            let c = owner.client();
            let first = c
                .record_discovery_page(s.principal, s.library, true, input)
                .await
                .unwrap();
            assert!(!first.replayed);
            assert_eq!(first.page.reference.sequence.get(), 1);
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (1, 1, 2, 0, 0));
        assert!(!root.path().join("acquisition.key").exists());
    }
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let cycle = block_on(async {
        let c = owner.client();
        let id = bound_cycle(&c, s, "prior-head").await;
        c.record_discovery_page(
            s.principal,
            s.library,
            true,
            page(
                id,
                "prior",
                0,
                DiscoveryPageEnd::More,
                vec![entry(1, DiscoveryEligibility::Eligible)],
            ),
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        id
    });
    fixture_sql(
        root.path(),
        "CREATE TRIGGER page_fixture BEFORE UPDATE OF last_sequence ON discovery_page_heads BEGIN SELECT RAISE(IGNORE); END;",
    );
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.record_discovery_page(
                s.principal,
                s.library,
                true,
                page(
                    cycle,
                    "next",
                    1,
                    DiscoveryPageEnd::More,
                    vec![entry(2, DiscoveryEligibility::Eligible)]
                )
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        let head = c
            .inspect_discovery_page_head(s.principal, s.library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(head.reference.sequence.get(), 1);
        assert_eq!(head.items.len(), 1);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 0, 0));
}

#[test]
fn failed_entry_statement_and_unknown_commit_roll_back_entries_body_head_and_trigger_effects() {
    for (sql, expected) in [
        (
            "CREATE TABLE page_fixture_effect(value INTEGER); CREATE TRIGGER page_fixture BEFORE INSERT ON discovery_page_entries WHEN NEW.ordinal=2 BEGIN INSERT INTO page_fixture_effect VALUES(1); SELECT RAISE(FAIL,'owned page statement fixture'); END;",
            AcquisitionError::Storage,
        ),
        (
            "CREATE TABLE page_fixture_parent(id INTEGER PRIMARY KEY); CREATE TABLE page_fixture_child(parent INTEGER REFERENCES page_fixture_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER page_fixture AFTER INSERT ON discovery_pages BEGIN INSERT INTO page_fixture_child VALUES(1); END;",
            AcquisitionError::OutcomeUnknown,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let s = setup(root.path());
        let owner = open(root.path());
        let cycle = block_on(async {
            let id = bound_cycle(&owner.client(), s, "failure").await;
            owner.shutdown().await.unwrap();
            id
        });
        let input = page(
            cycle,
            "failed",
            0,
            DiscoveryPageEnd::More,
            vec![
                entry(1, DiscoveryEligibility::Eligible),
                entry(2, DiscoveryEligibility::Ineligible),
            ],
        );
        fixture_sql(root.path(), sql);
        let owner = open(root.path());
        block_on(async {
            assert_eq!(
                owner
                    .client()
                    .record_discovery_page(s.principal, s.library, true, input.clone())
                    .await,
                Err(RequestError::Operation(expected))
            );
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (0, 0, 0, 0, 0));
        if expected == AcquisitionError::Storage {
            fixture_sql(
                root.path(),
                "CREATE TRIGGER page_fixture_no_effect BEFORE INSERT ON page_fixture_effect WHEN (SELECT count(*) FROM page_fixture_effect)<>0 BEGIN SELECT RAISE(ABORT,'page statement effects survived rollback'); END; INSERT INTO page_fixture_effect VALUES(2);",
            );
        }
        fixture_sql(root.path(), "DROP TRIGGER page_fixture;");
        let owner = open(root.path());
        block_on(async {
            let saved = owner
                .client()
                .record_discovery_page(s.principal, s.library, true, input)
                .await
                .unwrap();
            assert!(!saved.replayed);
            assert_eq!(saved.page.reference.sequence.get(), 1);
            assert_eq!(saved.page.items.len(), 2);
            owner.shutdown().await.unwrap();
        });
        assert_eq!(counts(root.path()), (1, 1, 2, 0, 0));
    }
}
#[test]
fn an_abandoned_polled_reply_recovers_one_original_page_after_acknowledged_owner_close() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let input = block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "lost").await;
        let input = page(
            cycle,
            "lost",
            0,
            DiscoveryPageEnd::More,
            vec![entry(1, DiscoveryEligibility::Eligible)],
        );
        let mut reply =
            Box::pin(c.record_discovery_page(s.principal, s.library, true, input.clone()));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let _ = reply.as_mut().poll(&mut context);
        drop(reply);
        owner.shutdown().await.unwrap();
        input
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 0, 0));
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let original = c
            .inspect_discovery_page_head(s.principal, s.library, true, input.cycle)
            .await
            .unwrap()
            .unwrap();
        let recovered = c
            .record_discovery_page(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(recovered.replayed);
        assert_eq!(recovered.page, original);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 1, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn concurrent_predecessors_choose_one_body_and_identical_requests_share_one_receipt() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "different-race").await;
        let a = page(
            cycle,
            "choice-A",
            0,
            DiscoveryPageEnd::More,
            vec![entry(1, DiscoveryEligibility::Eligible)],
        );
        let b = page(
            cycle,
            "choice-B",
            0,
            DiscoveryPageEnd::More,
            vec![entry(2, DiscoveryEligibility::Ineligible)],
        );
        let (a, b) = tokio::join!(
            c.record_discovery_page(s.principal, s.library, true, a),
            c.record_discovery_page(s.principal, s.library, true, b)
        );
        let winner = match (a, b) {
            (Ok(saved), Err(RequestError::Operation(AcquisitionError::DiscoveryPageConflict)))
            | (Err(RequestError::Operation(AcquisitionError::DiscoveryPageConflict)), Ok(saved)) => {
                saved
            }
            pair => panic!("unexpected page choices: {pair:?}"),
        };
        assert!(!winner.replayed);
        assert_eq!(winner.page.reference.sequence.get(), 1);
        assert_eq!(winner.page.cycle.admitted, 0);
        assert_eq!(
            c.inspect_discovery_page_head(s.principal, s.library, true, cycle)
                .await
                .unwrap(),
            Some(winner.page)
        );
        let cycle = bound_cycle(&c, s, "same-race").await;
        let input = page(
            cycle,
            "same",
            0,
            DiscoveryPageEnd::More,
            vec![entry(1, DiscoveryEligibility::Undetermined)],
        );
        let (a, b) = tokio::join!(
            c.record_discovery_page(s.principal, s.library, true, input.clone()),
            c.record_discovery_page(s.principal, s.library, true, input)
        );
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_ne!(a.replayed, b.replayed);
        assert_eq!(a.page, b.page);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (2, 2, 2, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn page_bounds_duplicate_keys_and_redacted_diagnostics_are_checked_before_persisting_progress() {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::acquisitions::DiscoveryPageRef;
    assert!(DiscoveryPageKey::parse(&"x".repeat(64)).is_ok());
    assert!(DiscoveryPageKey::parse(&"x".repeat(65)).is_err());
    for key in ["", "with space", "slash/name", "é", "nul\0key"] {
        assert!(DiscoveryPageKey::parse(key).is_err());
    }
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "bounds").await;
        let mut input = page(
            cycle,
            "PRIVATE-PAGE-MARKER",
            0,
            DiscoveryPageEnd::More,
            vec![DiscoveryPageItemInput {
                item: DiscoveryItemKey::parse("PRIVATE-ITEM-MARKER").unwrap(),
                eligibility: DiscoveryEligibility::Undetermined,
            }],
        );
        let display = format!("{input:?}");
        assert!(!display.contains("PRIVATE-PAGE-MARKER"));
        assert!(!display.contains("PRIVATE-ITEM-MARKER"));
        let mut invalid = input.clone();
        invalid.items = vec![
            entry(1, DiscoveryEligibility::Eligible),
            entry(1, DiscoveryEligibility::Ineligible),
        ];
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, invalid)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::InvalidDiscoveryPage
            ))
        );
        let mut invalid = input.clone();
        invalid.items = (1..=257)
            .map(|n| entry(n, DiscoveryEligibility::Eligible))
            .collect();
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, invalid)
                .await,
            Err(RequestError::Operation(
                AcquisitionError::InvalidDiscoveryPage
            ))
        );
        let mut invalid = input.clone();
        invalid.expected_previous = u64::MAX;
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, invalid)
                .await,
            Err(RequestError::Operation(AcquisitionError::InvalidId))
        );
        let mut invalid = input.clone();
        invalid.observed_at = -1;
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, invalid)
                .await,
            Err(RequestError::Operation(AcquisitionError::Clock))
        );
        assert_eq!(
            c.inspect_discovery_page(
                s.principal,
                s.library,
                true,
                DiscoveryPageRef {
                    cycle,
                    sequence: NonZeroU64::new(u64::MAX).unwrap()
                }
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::InvalidId))
        );
        assert_eq!(
            c.inspect_discovery_page_head(s.principal, s.library, true, cycle)
                .await
                .unwrap(),
            None
        );
        input.key = DiscoveryPageKey::parse(&"x".repeat(64)).unwrap();
        input.items = (1..=256)
            .map(|n| entry(n, DiscoveryEligibility::Eligible))
            .collect();
        input.observed_at = i64::MAX;
        let accepted = c
            .record_discovery_page(s.principal, s.library, true, input.clone())
            .await
            .unwrap();
        assert!(!accepted.replayed);
        assert_eq!(accepted.page.items.len(), 256);
        assert_eq!(accepted.page.items.last().unwrap().ordinal.get(), 256);
        assert_eq!(accepted.page.observed_at, i64::MAX);
        assert!(accepted.page.items.iter().all(|v| v.admission.is_none()));
        let replay = c
            .record_discovery_page(s.principal, s.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.page, accepted.page);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 1, 256, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}
#[test]
fn unbound_and_closed_cycles_refuse_new_pages_while_explicit_empty_observations_and_original_replay_work()
 {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::acquisitions::DiscoveryPageRef;
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let unbound = c
            .open_discovery_cycle(
                s.principal,
                s.library,
                true,
                &DiscoveryCycleKey::parse("unbound").unwrap(),
                NonZeroU32::new(4).unwrap(),
            )
            .await
            .unwrap()
            .cycle
            .id;
        assert_eq!(
            c.record_discovery_page(
                s.principal,
                s.library,
                true,
                page(unbound, "unbound", 0, DiscoveryPageEnd::More, vec![])
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::DiscoveryPageUnbound
            ))
        );
        assert_eq!(
            c.inspect_discovery_page_head(s.principal, s.library, true, unbound)
                .await
                .unwrap(),
            None
        );
        let closed = bound_cycle(&c, s, "already-closed-pages").await;
        c.close_discovery_cycle(s.principal, s.library, true, closed)
            .await
            .unwrap();
        assert_eq!(
            c.record_discovery_page(
                s.principal,
                s.library,
                true,
                page(closed, "closed", 0, DiscoveryPageEnd::More, vec![])
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CycleClosed))
        );
        let cycle = bound_cycle(&c, s, "empty-pages").await;
        let first = page(cycle, "empty-more", 0, DiscoveryPageEnd::More, vec![]);
        let saved = c
            .record_discovery_page(s.principal, s.library, true, first.clone())
            .await
            .unwrap();
        assert_eq!(saved.page.end, DiscoveryPageEnd::More);
        assert!(saved.page.items.is_empty());
        let done = c
            .record_discovery_page(
                s.principal,
                s.library,
                true,
                page(cycle, "empty-end", 1, DiscoveryPageEnd::Exhausted, vec![]),
            )
            .await
            .unwrap();
        assert_eq!(done.page.reference.sequence.get(), 2);
        assert!(done.page.items.is_empty());
        assert_eq!(
            c.inspect_discovery_page(
                s.principal,
                s.library,
                true,
                DiscoveryPageRef {
                    cycle,
                    sequence: NonZeroU64::new(3).unwrap()
                }
            )
            .await
            .unwrap(),
            None
        );
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, false, first.clone())
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        assert_eq!(
            c.inspect_discovery_page_head(s.principal, s.library, false, cycle)
                .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        );
        c.close_discovery_cycle(s.principal, s.library, true, cycle)
            .await
            .unwrap();
        let replay = c
            .record_discovery_page(s.principal, s.library, true, first)
            .await
            .unwrap();
        assert!(replay.replayed && replay.page.cycle.closed && !replay.page.current);
        assert_eq!(replay.page.end, DiscoveryPageEnd::More);
        assert_eq!(replay.page.cycle.admitted, 0);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 2, 0, 0, 0));
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn native_constraints_retain_pages_and_entries_and_cannot_commit_an_incomplete_future_body() {
    use sqlx::{ConnectOptions, Connection};
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let original = block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "native-pages").await;
        assert_eq!(cycle.get(), 1);
        let saved = c
            .record_discovery_page(
                s.principal,
                s.library,
                true,
                page(
                    cycle,
                    "native-first",
                    0,
                    DiscoveryPageEnd::More,
                    vec![
                        entry(1, DiscoveryEligibility::Eligible),
                        entry(2, DiscoveryEligibility::Ineligible),
                    ],
                ),
            )
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        saved.page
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
        for (index,sql) in [
            "DELETE FROM discovery_pages WHERE cycle_id=1 AND sequence=1",
            "UPDATE discovery_pages SET page_key='changed' WHERE cycle_id=1 AND sequence=1",
            "INSERT OR REPLACE INTO discovery_pages(cycle_id,sequence,page_key,observed_at,page_end,item_count) VALUES(1,1,'changed',100,0,2)",
            "DELETE FROM discovery_page_entries WHERE cycle_id=1 AND sequence=1 AND ordinal=1",
            "UPDATE discovery_page_entries SET eligibility=0 WHERE cycle_id=1 AND sequence=1 AND ordinal=1",
            "INSERT OR REPLACE INTO discovery_page_entries(cycle_id,sequence,ordinal,item_key,eligibility) VALUES(1,1,1,'other',1)",
            "INSERT INTO discovery_page_entries(cycle_id,sequence,ordinal,item_key,eligibility) VALUES(1,1,3,'late',1)",
            "UPDATE discovery_page_heads SET last_sequence=0 WHERE cycle_id=1",
            "DELETE FROM discovery_page_heads WHERE cycle_id=1",
            "INSERT OR REPLACE INTO discovery_page_heads(cycle_id) VALUES(1)",
        ].into_iter().enumerate(){assert!(sqlx::query(sql).execute(&mut c).await.is_err(),"native page constraint {index}");}
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut c)
            .await
            .unwrap();
        sqlx::query("INSERT INTO discovery_page_entries(cycle_id,sequence,ordinal,item_key,eligibility) VALUES(1,2,1,'future',1)").execute(&mut c).await.unwrap();
        assert!(sqlx::query("INSERT INTO discovery_pages(cycle_id,sequence,page_key,observed_at,page_end,item_count) VALUES(1,2,'incomplete',101,0,2)").execute(&mut c).await.is_err());
        assert!(sqlx::query("COMMIT").execute(&mut c).await.is_err());
        sqlx::query("ROLLBACK").execute(&mut c).await.unwrap();
        c.close().await.unwrap();
    });
    drop(guard);
    assert_eq!(counts(root.path()), (1, 1, 2, 0, 0));
    let owner = open(root.path());
    block_on(async {
        assert_eq!(
            owner
                .client()
                .inspect_discovery_page(s.principal, s.library, true, original.reference)
                .await
                .unwrap(),
            Some(original)
        );
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn an_incomplete_latest_page_blocks_current_reads_historical_observation_replay_and_new_progress() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    let (first, one, cycle) = block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "damaged-tip").await;
        assert_eq!(cycle.get(), 1);
        let first = page(
            cycle,
            "old-valid",
            0,
            DiscoveryPageEnd::More,
            vec![entry(1, DiscoveryEligibility::Eligible)],
        );
        let one = c
            .record_discovery_page(s.principal, s.library, true, first.clone())
            .await
            .unwrap();
        c.record_discovery_page(
            s.principal,
            s.library,
            true,
            page(
                cycle,
                "new-damaged",
                1,
                DiscoveryPageEnd::More,
                vec![
                    entry(2, DiscoveryEligibility::Eligible),
                    entry(3, DiscoveryEligibility::Ineligible),
                ],
            ),
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        (first, one.page.reference, cycle)
    });
    fixture_sql(
        root.path(),
        "DROP TRIGGER discovery_page_entry_retained; DELETE FROM discovery_page_entries WHERE cycle_id=1 AND sequence=2 AND ordinal=2;",
    );
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_discovery_page_head(s.principal, s.library, true, cycle)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        assert_eq!(
            c.record_discovery_page(s.principal, s.library, true, first)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        assert_eq!(
            c.record_discovery_page(
                s.principal,
                s.library,
                true,
                page(cycle, "after-damage", 2, DiscoveryPageEnd::More, vec![])
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        assert_eq!(
            c.inspect_discovery_page(s.principal, s.library, true, one)
                .await,
            Err(RequestError::Operation(AcquisitionError::Integrity))
        );
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 2, 2, 0, 0));
}

#[test]
fn cancellation_and_later_eligibility_observations_never_erase_or_refund_the_original_charge() {
    let root = tempfile::tempdir().unwrap();
    let s = setup(root.path());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "cancel-history").await;
        let first = page(
            cycle,
            "eligible-before",
            0,
            DiscoveryPageEnd::More,
            vec![entry(1, DiscoveryEligibility::Eligible)],
        );
        let old = c
            .record_discovery_page(s.principal, s.library, true, first.clone())
            .await
            .unwrap();
        let admitted = c
            .admit_discovery_http_item(
                s.principal,
                s.library,
                true,
                item(cycle, 1),
                NonZeroU32::new(16).unwrap(),
            )
            .await
            .unwrap();
        let cancelled = c
            .cancel_acquisition(s.principal, s.library, true, admitted.record.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            cancelled.snapshot.state,
            taviolo_core::jobs::JobState::Cancelled
        );
        let later = c
            .record_discovery_page(
                s.principal,
                s.library,
                true,
                page(
                    cycle,
                    "ineligible-later",
                    1,
                    DiscoveryPageEnd::Exhausted,
                    vec![
                        entry(1, DiscoveryEligibility::Ineligible),
                        entry(2, DiscoveryEligibility::Eligible),
                    ],
                ),
            )
            .await
            .unwrap();
        assert_eq!(
            later.page.items[0].eligibility,
            DiscoveryEligibility::Ineligible
        );
        assert_eq!(
            later.page.items[0].admission.unwrap().job,
            admitted.record.id
        );
        assert!(later.page.items[1].admission.is_none());
        assert_eq!(later.page.cycle.admitted, 1);
        let prior = c
            .inspect_discovery_page(s.principal, s.library, true, old.page.reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(prior.items[0].eligibility, DiscoveryEligibility::Eligible);
        assert_eq!(prior.items[0].admission.unwrap().ordinal, admitted.ordinal);
        assert!(!prior.current);
        let replay = c
            .record_discovery_page(s.principal, s.library, true, first)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.page.cycle.admitted, 1);
        assert_eq!(replay.page.items[0].admission.unwrap().job, cancelled.id);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 2, 3, 1, 1));
}
#[test]
#[ignore = "owned page recovery child, executed by the bounded normal parent"]
fn discovery_pages_committed_child() {
    use taviolo_core::security::{LibraryId, PrincipalId};
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_PAGE_TEST_ROOT").unwrap());
    let s = ProvisionedScope {
        principal: PrincipalId(
            std::env::var("TAVIOLO_PAGE_TEST_PRINCIPAL")
                .unwrap()
                .parse()
                .unwrap(),
        ),
        library: LibraryId(
            std::env::var("TAVIOLO_PAGE_TEST_LIBRARY")
                .unwrap()
                .parse()
                .unwrap(),
        ),
    };
    let owner = open(&root);
    block_on(async {
        let c = owner.client();
        let cycle = bound_cycle(&c, s, "process-pages").await;
        assert_eq!(cycle.get(), 1);
        c.record_discovery_page(
            s.principal,
            s.library,
            true,
            page(
                cycle,
                "crash-1",
                0,
                DiscoveryPageEnd::More,
                vec![
                    entry(1, DiscoveryEligibility::Eligible),
                    entry(2, DiscoveryEligibility::Ineligible),
                ],
            ),
        )
        .await
        .unwrap();
        let admitted = c
            .admit_discovery_http_item(
                s.principal,
                s.library,
                true,
                item(cycle, 1),
                NonZeroU32::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(admitted.record.id.get(), 1);
        let second = c
            .record_discovery_page(
                s.principal,
                s.library,
                true,
                page(
                    cycle,
                    "crash-2",
                    1,
                    DiscoveryPageEnd::Exhausted,
                    vec![
                        entry(2, DiscoveryEligibility::Eligible),
                        entry(3, DiscoveryEligibility::Undetermined),
                    ],
                ),
            )
            .await
            .unwrap();
        assert_eq!(second.page.reference.sequence.get(), 2);
        assert_eq!(second.page.cycle.admitted, 1);
        c.close_discovery_cycle(s.principal, s.library, true, cycle)
            .await
            .unwrap();
    });
    std::fs::write(root.join("pages.pending"), b"PAGES_COMMITTED_READY").unwrap();
    std::fs::rename(root.join("pages.pending"), root.join("pages.checkpoint")).unwrap();
    loop {
        std::thread::park();
    }
}
#[test]
fn actual_killed_owner_recovers_original_pages_and_current_charges_after_later_progress_and_closure()
 {
    use std::{
        num::NonZeroU64,
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_runtime::persistence::{
        OwnershipError, StateAuthority, acquisitions::DiscoveryPageRef,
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
    let s = setup(root.path());
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "discovery_pages_committed_child",
                "--nocapture",
            ])
            .env("TAVIOLO_PAGE_TEST_ROOT", root.path())
            .env("TAVIOLO_PAGE_TEST_PRINCIPAL", s.principal.0.to_string())
            .env("TAVIOLO_PAGE_TEST_LIBRARY", s.library.0.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !root.path().join("pages.checkpoint").exists() {
        assert!(Instant::now() < deadline, "owned page checkpoint deadline");
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "page child exited before checkpoint"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read(root.path().join("pages.checkpoint")).unwrap(),
        b"PAGES_COMMITTED_READY"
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
        .expect("owned page reap deadline");
    assert!(!status.success());
    let owner = open(root.path());
    block_on(async {
        let c = owner.client();
        let cycle = DiscoveryCycleId::from_u64(1).unwrap();
        let head = c
            .inspect_discovery_page_head(s.principal, s.library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(head.reference.sequence.get(), 2);
        assert_eq!(head.end, DiscoveryPageEnd::Exhausted);
        assert!(head.current && head.cycle.closed);
        assert_eq!(head.cycle.admitted, 1);
        assert_eq!(head.items.len(), 2);
        assert!(head.items.iter().all(|v| v.admission.is_none()));
        assert_eq!(head.items[0].eligibility, DiscoveryEligibility::Eligible);
        assert_eq!(
            head.items[1].eligibility,
            DiscoveryEligibility::Undetermined
        );
        let original = c
            .inspect_discovery_page(
                s.principal,
                s.library,
                true,
                DiscoveryPageRef {
                    cycle,
                    sequence: NonZeroU64::MIN,
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert!(!original.current);
        assert_eq!(original.items[0].admission.unwrap().job.get(), 1);
        assert_eq!(
            original.items[1].eligibility,
            DiscoveryEligibility::Ineligible
        );
        assert!(original.items[1].admission.is_none());
        let replay = c
            .record_discovery_page(
                s.principal,
                s.library,
                true,
                page(
                    cycle,
                    "crash-1",
                    0,
                    DiscoveryPageEnd::More,
                    vec![
                        entry(1, DiscoveryEligibility::Eligible),
                        entry(2, DiscoveryEligibility::Ineligible),
                    ],
                ),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.page, original);
        owner.shutdown().await.unwrap();
    });
    assert_eq!(counts(root.path()), (1, 2, 4, 1, 1));
}
