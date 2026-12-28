//! Private response capability tests using the actual owned store.

use super::*;
use crate::{
    content::PartialDisposition,
    persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionKey, HttpAcquisitionRequest, SourceCooldownId,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};
use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU8, NonZeroU32};
use taviolo_core::security::Action;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}
fn setup() -> (
    tempfile::TempDir,
    ProvisionedScope,
    StoreOwner,
    AcquisitionClaim,
) {
    setup_with_lease(NonZeroU16::new(600).unwrap())
}
fn setup_with_lease(
    lease_seconds: NonZeroU16,
) -> (
    tempfile::TempDir,
    ProvisionedScope,
    StoreOwner,
    AcquisitionClaim,
) {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("policy-fixture").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    queue(&owner, scope, "first");
    let claim = block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
        lease_seconds,
    ))
    .unwrap()
    .unwrap();
    (root, scope, owner, claim)
}
fn queue(owner: &StoreOwner, scope: ProvisionedScope, key: &str) {
    queue_source(owner, scope, key, "https://policy-private.invalid/canary");
}
fn queue_source(owner: &StoreOwner, scope: ProvisionedScope, key: &str, source: &str) {
    block_on(owner.client().admit_http_acquisition(
        scope.principal,
        scope.library,
        true,
        &AcquisitionKey::parse(key).unwrap(),
        HttpAcquisitionRequest::new(SourceUri::from_owned(source.into()).unwrap(), 100, 3).unwrap(),
        NonZeroU32::new(32).unwrap(),
    ))
    .unwrap();
}
fn host(value: &str) -> SourceHost {
    SourceHost::from_url(&url::Url::parse(value).unwrap()).unwrap()
}
fn feedback(
    lease: AcquisitionLease,
    hop: u8,
    status: u16,
    received_at: i64,
    delay: SourceCooldownDelay,
) -> SourceCooldownObservation {
    SourceCooldownObservation {
        lease,
        host: host("https://policy-private.invalid/"),
        hop,
        status,
        received_at,
        delay,
    }
}

#[test]
fn cooldown_receipts_are_exact_and_old_duplicates_cannot_restore_a_cleared_deadline() {
    let (_root, _scope, owner, claim) = setup();
    let client = owner.client();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let long = SourceCooldownDelay::Until(now + 172800);
    let short = SourceCooldownDelay::Until(now + 10);
    let first =
        block_on(client.record_source_cooldown(feedback(claim.lease, 0, 429, now, long))).unwrap();
    assert_eq!(first.revision.get(), 1);
    let extended =
        block_on(client.record_source_cooldown(feedback(claim.lease, 1, 503, now, short))).unwrap();
    assert_eq!(extended.revision.get(), 2);
    assert_eq!(extended.not_before, first.not_before);
    assert_eq!(
        block_on(client.record_source_cooldown(feedback(claim.lease, 1, 503, now, short))).unwrap(),
        extended
    );
    assert_eq!(
        block_on(client.record_source_cooldown(feedback(claim.lease, 1, 503, now, long))),
        Err(RequestError::Operation(AcquisitionError::CooldownConflict))
    );
    let cleared = block_on(client.clear_source_cooldown(first.id, 2)).unwrap();
    assert_eq!(cleared.revision.get(), 3);
    assert_eq!(cleared.not_before, Some(0));
    assert_eq!(
        block_on(client.record_source_cooldown(feedback(claim.lease, 0, 429, now, long))).unwrap(),
        cleared
    );
    let fresh =
        block_on(client.record_source_cooldown(feedback(claim.lease, 2, 429, now, short))).unwrap();
    assert_eq!(fresh.revision.get(), 4);
    assert_eq!(fresh.not_before, short.not_before());
    assert_eq!(
        block_on(client.clear_source_cooldown(first.id, 3)),
        Err(RequestError::Operation(AcquisitionError::CooldownConflict))
    );
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn cooldown_feedback_after_cancel_or_revocation_never_authorizes_more_networking() {
    let (_root, scope, owner, claim) = setup();
    let client = owner.client();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    block_on(client.cancel_acquisition(scope.principal, scope.library, true, claim.record.id))
        .unwrap()
        .unwrap();
    block_on(client.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)).unwrap();
    let observed = block_on(client.record_source_cooldown(feedback(
        claim.lease,
        0,
        429,
        now,
        SourceCooldownDelay::Until(now + 300),
    )))
    .unwrap();
    assert_eq!(observed.last_job, claim.record.id);
    assert_eq!(
        block_on(client.source_cooldown_gate(claim.lease, host("https://policy-private.invalid/"))),
        Err(RequestError::Operation(AcquisitionError::StaleAttempt))
    );
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    content
        .reconcile_partial(claim.lease, PartialDisposition::Fail)
        .unwrap();
    assert_eq!(
        block_on(client.record_source_cooldown(feedback(
            claim.lease,
            1,
            429,
            now,
            SourceCooldownDelay::Paused
        ))),
        Err(RequestError::Operation(AcquisitionError::StaleAttempt))
    );
    assert_eq!(
        block_on(client.list_source_cooldowns(None, NonZeroU8::MIN))
            .unwrap()
            .entries,
        vec![observed]
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn invalid_or_future_feedback_rolls_back_without_registering_a_policy() {
    let (_root, _scope, owner, claim) = setup();
    let client = owner.client();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    assert_eq!(
        block_on(client.record_source_cooldown(feedback(
            claim.lease,
            0,
            429,
            now + 3600,
            SourceCooldownDelay::Paused
        ))),
        Err(RequestError::Operation(AcquisitionError::Clock))
    );
    assert_eq!(
        block_on(client.record_source_cooldown(feedback(
            claim.lease,
            0,
            429,
            now,
            SourceCooldownDelay::Until(now - 1)
        ))),
        Err(RequestError::Operation(AcquisitionError::Clock))
    );
    assert_eq!(
        block_on(client.record_source_cooldown(feedback(
            claim.lease,
            0,
            200,
            now,
            SourceCooldownDelay::Paused
        ))),
        Err(RequestError::Operation(AcquisitionError::InvalidLimits))
    );
    assert!(
        block_on(client.list_source_cooldowns(None, NonZeroU8::MIN))
            .unwrap()
            .entries
            .is_empty()
    );
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn policy_metadata_and_checked_clear_work_after_key_loss_without_regranting_or_recreating_keys() {
    let (root, scope, owner, claim) = setup();
    let client = owner.client();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let observed = block_on(client.record_source_cooldown(feedback(
        claim.lease,
        0,
        503,
        now,
        SourceCooldownDelay::Paused,
    )))
    .unwrap();
    queue(&owner, scope, "pending");
    block_on(client.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)).unwrap();
    block_on(owner.shutdown()).unwrap();
    std::fs::remove_file(root.path().join("acquisition.key")).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let client = owner.client();
    assert_eq!(
        block_on(client.list_source_cooldowns(None, NonZeroU8::MIN))
            .unwrap()
            .entries,
        vec![observed]
    );
    let cleared =
        block_on(client.clear_source_cooldown(observed.id, observed.revision.get())).unwrap();
    assert_eq!(cleared.not_before, Some(0));
    assert!(
        block_on(client.claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
            NonZeroU16::new(600).unwrap()
        ))
        .unwrap()
        .is_none()
    );
    block_on(client.grant_local_action(scope.principal, scope.library, Action::CreateJob)).unwrap();
    assert!(matches!(
        block_on(client.claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
            NonZeroU16::new(600).unwrap()
        )),
        Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
    ));
    assert!(!root.path().join("acquisition.key").exists());
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn source_policy_selectors_are_canonical_and_foreign_cursors_never_restart_the_list() {
    for value in [
        "",
        "0",
        "00000000000000000000000000000000",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "../staging",
        "00000000000000000000000000000001\n",
    ] {
        assert!(SourceCooldownId::parse(value).is_err());
    }
    let valid = SourceCooldownId::parse("00000000000000000000000000000001").unwrap();
    assert_eq!(valid.to_string(), "00000000000000000000000000000001");
    let (_root, _scope, owner, claim) = setup();
    let client = owner.client();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let observed = block_on(client.record_source_cooldown(feedback(
        claim.lease,
        0,
        429,
        now,
        SourceCooldownDelay::Paused,
    )))
    .unwrap();
    let (_foreign_root, _foreign_scope, foreign, foreign_claim) = setup();
    block_on(foreign.client().record_source_cooldown(feedback(
        foreign_claim.lease,
        0,
        429,
        now,
        SourceCooldownDelay::Paused,
    )))
    .unwrap();
    assert!(matches!(
        block_on(
            foreign
                .client()
                .list_source_cooldowns(Some(observed.id), NonZeroU8::MIN)
        ),
        Err(RequestError::Operation(AcquisitionError::CooldownNotFound))
    ));
    assert_eq!(
        block_on(foreign.client().clear_source_cooldown(observed.id, 1)),
        Err(RequestError::Operation(AcquisitionError::CooldownNotFound))
    );
    assert!(
        block_on(client.list_source_cooldowns(Some(observed.id), NonZeroU8::MIN))
            .unwrap()
            .entries
            .is_empty()
    );
    for revision in [0, i64::MAX as u64, u64::MAX] {
        assert_eq!(
            block_on(client.clear_source_cooldown(observed.id, revision)),
            Err(RequestError::Operation(AcquisitionError::InvalidLimits))
        );
    }
    assert_eq!(
        block_on(client.list_source_cooldowns(None, NonZeroU8::MIN))
            .unwrap()
            .entries,
        vec![observed]
    );
    block_on(foreign.shutdown()).unwrap();
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn remote_cooldown_cannot_pause_another_principal_or_library_on_the_same_host() {
    let (_root, scope, owner, claim) = setup();
    let client = owner.client();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    block_on(client.record_source_cooldown(feedback(
        claim.lease,
        0,
        429,
        now,
        SourceCooldownDelay::Until(now + 300),
    )))
    .unwrap();
    let other =
        block_on(client.provision_local_scope(&ProvisioningKey::parse("other-scope").unwrap()))
            .unwrap();
    for (key, pair) in [
        (
            "other-principal",
            ProvisionedScope {
                principal: other.principal,
                library: scope.library,
            },
        ),
        (
            "other-library",
            ProvisionedScope {
                principal: scope.principal,
                library: other.library,
            },
        ),
    ] {
        block_on(client.grant_local_action(pair.principal, pair.library, Action::CreateJob))
            .unwrap();
        queue(&owner, pair, key);
        let independent = block_on(client.claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
            NonZeroU16::new(600).unwrap(),
        ))
        .unwrap()
        .unwrap();
        assert_eq!(independent.record.principal, pair.principal);
        assert_eq!(independent.record.library, pair.library);
        assert_eq!(
            block_on(
                client.source_cooldown_gate(
                    independent.lease,
                    host("https://policy-private.invalid/")
                )
            )
            .unwrap(),
            None
        );
    }
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn cooldown_queries_use_bounded_index_searches_on_the_real_schema() {
    use crate::persistence::acquisitions::{
        TEST_SOURCE_ELIGIBILITY_PLAN, TEST_SOURCE_LIST_PLAN, TEST_SOURCE_LOOKUP_PLAN,
    };
    let (root, scope, owner, claim) = setup();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let policy = block_on(owner.client().record_source_cooldown(feedback(
        claim.lease,
        0,
        429,
        now,
        SourceCooldownDelay::Until(now + 300),
    )))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    let authority = crate::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let selector = u128::from_str_radix(&policy.id.to_string(), 16)
            .unwrap()
            .to_be_bytes();
        let tag: Vec<u8> =
            sqlx::query_scalar("SELECT host_tag FROM source_cooldowns WHERE selector=?")
                .bind(selector.as_slice())
                .fetch_one(&mut c)
                .await
                .unwrap();
        let eligibility: Vec<(i64, i64, i64, String)> =
            sqlx::query_as(TEST_SOURCE_ELIGIBILITY_PLAN)
                .bind(claim.record.id.get() as i64)
                .bind(scope.principal.0 as i64)
                .bind(scope.library.0 as i64)
                .bind(tag)
                .fetch_all(&mut c)
                .await
                .unwrap();
        let listing: Vec<(i64, i64, i64, String)> = sqlx::query_as(TEST_SOURCE_LIST_PLAN)
            .bind(0_i64)
            .bind(1_i64)
            .fetch_all(&mut c)
            .await
            .unwrap();
        let lookup: Vec<(i64, i64, i64, String)> = sqlx::query_as(TEST_SOURCE_LOOKUP_PLAN)
            .bind(selector.as_slice())
            .fetch_all(&mut c)
            .await
            .unwrap();
        assert!(
            eligibility.iter().any(|r| r.3.contains("MULTI-INDEX OR")),
            "{eligibility:?}"
        );
        assert!(
            eligibility.iter().any(|r| r.3.contains("job_id=?")),
            "{eligibility:?}"
        );
        assert!(
            eligibility.iter().any(|r| r
                .3
                .contains("principal_id=? AND library_id=? AND host_tag=?")),
            "{eligibility:?}"
        );
        assert!(
            listing
                .iter()
                .any(|r| r.3.contains("INTEGER PRIMARY KEY") && r.3.contains("rowid>?")),
            "{listing:?}"
        );
        assert!(
            lookup.iter().any(|r| r.3.contains("selector=?")),
            "{lookup:?}"
        );
        for row in eligibility.iter().chain(&listing).chain(&lookup) {
            assert!(!row.3.contains("SCAN source_cooldowns"), "{row:?}");
            assert!(!row.3.contains("TEMP B-TREE"), "{row:?}");
            println!("{}", row.3);
        }
        c.close().await.unwrap();
    });
}

// Mutate only a closed, disposable fixture while holding the installation lock.
fn fixture(root: &std::path::Path, sql: &'static str) -> (i64, i64, i64, i64, i64) {
    let authority = crate::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
        let counts = sqlx::query_as("SELECT (SELECT count(*) FROM source_cooldown_keys),(SELECT count(*) FROM source_cooldowns),(SELECT count(*) FROM source_cooldown_observations),active_attempts,reserved_bytes FROM acquisition_state WHERE id=1").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        counts
    })
}

#[test]
fn failed_or_ignored_observation_insert_rolls_back_key_bucket_and_receipt_together() {
    for sql in [
        "CREATE TRIGGER fixture_observation BEFORE INSERT ON source_cooldown_observations BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER fixture_observation BEFORE INSERT ON source_cooldown_observations BEGIN SELECT RAISE(ABORT,'fixture'); END;",
    ] {
        let (root, scope, owner, _old) = setup();
        queue(&owner, scope, "second");
        block_on(owner.shutdown()).unwrap();
        assert_eq!(fixture(root.path(), sql), (0, 0, 0, 1, 100));
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let claim = block_on(owner.client().claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
            NonZeroU16::new(600).unwrap(),
        ))
        .unwrap()
        .unwrap();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        assert!(matches!(
            block_on(owner.client().record_source_cooldown(feedback(
                claim.lease,
                0,
                429,
                now,
                SourceCooldownDelay::Until(now + 300)
            ))),
            Err(RequestError::Operation(
                AcquisitionError::Integrity | AcquisitionError::Storage
            ))
        ));
        assert!(
            block_on(owner.client().list_source_cooldowns(None, NonZeroU8::MIN))
                .unwrap()
                .entries
                .is_empty()
        );
        assert_eq!(
            block_on(
                owner
                    .client()
                    .source_cooldown_gate(claim.lease, host("https://policy-private.invalid/"))
            )
            .unwrap(),
            None
        );
        block_on(owner.shutdown()).unwrap();
        assert_eq!(
            fixture(root.path(), "DROP TRIGGER fixture_observation;"),
            (0, 0, 0, 2, 200)
        );
    }
}

#[test]
fn failed_or_ignored_clear_preserves_the_committed_revision_and_deadline() {
    for sql in [
        "CREATE TRIGGER fixture_clear BEFORE UPDATE ON source_cooldowns WHEN NEW.not_before=0 BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER fixture_clear BEFORE UPDATE ON source_cooldowns WHEN NEW.not_before=0 BEGIN SELECT RAISE(ABORT,'fixture'); END;",
    ] {
        let (root, _scope, owner, claim) = setup();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let policy = block_on(owner.client().record_source_cooldown(feedback(
            claim.lease,
            0,
            429,
            now,
            SourceCooldownDelay::Until(now + 300),
        )))
        .unwrap();
        block_on(owner.shutdown()).unwrap();
        assert_eq!(fixture(root.path(), sql), (1, 1, 1, 1, 100));
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        assert!(matches!(
            block_on(owner.client().clear_source_cooldown(policy.id, 1)),
            Err(RequestError::Operation(
                AcquisitionError::Integrity | AcquisitionError::Storage
            ))
        ));
        assert_eq!(
            block_on(owner.client().list_source_cooldowns(None, NonZeroU8::MIN))
                .unwrap()
                .entries,
            vec![policy]
        );
        block_on(owner.shutdown()).unwrap();
        assert_eq!(
            fixture(root.path(), "DROP TRIGGER fixture_clear;"),
            (1, 1, 1, 1, 100)
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let cleared = block_on(owner.client().clear_source_cooldown(policy.id, 1)).unwrap();
        assert_eq!(cleared.revision.get(), 2);
        assert_eq!(cleared.not_before, Some(0));
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn admitted_feedback_commits_even_when_the_response_receiver_is_abandoned() {
    let (root, _scope, owner, claim) = setup();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    owner
        .client()
        .source_cooldown_without_reply(feedback(
            claim.lease,
            0,
            429,
            now,
            SourceCooldownDelay::Until(now + 300),
        ))
        .unwrap();
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), "SELECT 1;"), (1, 1, 1, 1, 100));
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let policies = block_on(owner.client().list_source_cooldowns(None, NonZeroU8::MIN)).unwrap();
    assert_eq!(policies.entries.len(), 1);
    assert_eq!(policies.entries[0].last_job, claim.record.id);
    assert_eq!(policies.entries[0].not_before, Some(now + 300));
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn a_cooled_prefix_advances_in_bounded_windows_without_spending_attempts_or_capacity() {
    use crate::persistence::acquisitions::{HttpClaimWindow, SelectionPressure};
    let (root, scope, owner, claim) = setup();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    block_on(owner.client().record_source_cooldown(feedback(
        claim.lease,
        0,
        503,
        now,
        SourceCooldownDelay::Until(now + 300),
    )))
    .unwrap();
    for key in ["cooled-a", "cooled-b", "cooled-c", "cooled-d"] {
        queue(&owner, scope, key);
    }
    queue_source(&owner, scope, "useful", "https://unrelated.invalid/canary");
    let mut cursor = None;
    for _ in 0..2 {
        let selection = block_on(
            owner.client().select_http_acquisition(
                true,
                HttpClaimWindow::new(
                    AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 200).unwrap(),
                    NonZeroU16::new(600).unwrap(),
                    cursor,
                    NonZeroU8::new(2).unwrap(),
                    vec![],
                )
                .unwrap(),
            ),
        )
        .unwrap();
        assert!(selection.claim.is_none());
        assert_eq!(selection.examined, 2);
        assert_eq!(selection.deferred_cooldowns, 2);
        assert!(selection.blocked.is_empty());
        assert_eq!(selection.pressure, SelectionPressure::None);
        assert!(!selection.exhausted);
        assert_ne!(selection.next_cursor, cursor);
        cursor = selection.next_cursor;
    }
    let useful = block_on(
        owner.client().select_http_acquisition(
            true,
            HttpClaimWindow::new(
                AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 200).unwrap(),
                NonZeroU16::new(600).unwrap(),
                cursor,
                NonZeroU8::new(2).unwrap(),
                vec![],
            )
            .unwrap(),
        ),
    )
    .unwrap();
    assert_eq!(useful.examined, 1);
    assert_eq!(useful.deferred_cooldowns, 0);
    assert_eq!(
        useful.claim.unwrap().source.expose_secret(),
        "https://unrelated.invalid/canary"
    );
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), "SELECT 1;"), (1, 1, 1, 2, 200));
    let authority = crate::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let rows: Vec<(i64,i64)> = sqlx::query_as("SELECT phase,attempts FROM acquisition_jobs WHERE request_key LIKE 'cooled-%' ORDER BY id").fetch_all(&mut c).await.unwrap();
        assert_eq!(rows, vec![(0, 0); 4]);
        c.close().await.unwrap();
    });
}

#[test]
fn expired_attempt_can_report_safety_feedback_but_cannot_authorize_more_io() {
    let (root, _scope, owner, claim) = setup_with_lease(NonZeroU16::MIN);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while time::OffsetDateTime::now_utc().unix_timestamp() < claim.lease_until {
        assert!(
            std::time::Instant::now() < deadline,
            "fixture clock did not reach lease expiry"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    assert_eq!(
        block_on(
            owner
                .client()
                .source_cooldown_gate(claim.lease, host("https://policy-private.invalid/"))
        ),
        Err(RequestError::Operation(AcquisitionError::StaleAttempt))
    );
    let policy = block_on(owner.client().record_source_cooldown(feedback(
        claim.lease,
        0,
        429,
        now,
        SourceCooldownDelay::Until(now + 300),
    )))
    .unwrap();
    assert_eq!(policy.last_job, claim.record.id);
    assert_eq!(
        block_on(
            owner
                .client()
                .source_cooldown_gate(claim.lease, host("https://policy-private.invalid/"))
        ),
        Err(RequestError::Operation(AcquisitionError::StaleAttempt))
    );
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), "SELECT 1;"), (1, 1, 1, 1, 100));
}

#[test]
fn interrupted_feedback_acknowledgement_cannot_be_masked_by_an_ordinary_network_error() {
    use std::future::Future;
    for interrupted in [
        HttpError::Timeout(HttpPhase::Total),
        HttpError::AuthorityUnavailable,
        HttpError::Cancelled,
        HttpError::Unavailable,
    ] {
        let (root, _scope, owner, claim) = setup();
        let authorization = Authorization::Acquisition(AcquisitionAuthorization {
            client: owner.client(),
            lease: claim.lease,
            record: claim.record,
            policy_pending: AtomicBool::new(false),
        });
        let (entered, waiting) = std::sync::mpsc::channel();
        let (release, proceed) = std::sync::mpsc::channel();
        owner
            .client()
            .pause_for_source_policy_test(entered, proceed)
            .unwrap();
        waiting
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let target = Target::parse("https://policy-private.invalid/canary").unwrap();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        block_on(async {
            let pending = authorization.observe_cooldown(
                &target,
                0,
                429,
                now,
                SourceCooldownDelay::Until(now + 300),
            );
            tokio::pin!(pending);
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(pending.as_mut().poll(cx)))
                    .await
                    .is_pending()
            );
            // Dropping after this poll abandons an actually admitted reply.
        });
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let (done, result) = std::sync::mpsc::sync_channel(1);
        let (_cancel, cancel) = tokio::sync::oneshot::channel();
        let capacity = Arc::new(tokio::sync::Semaphore::new(1));
        complete_request(
            Command {
                target,
                max_bytes: 100,
                output: Output {
                    sender,
                    capacity: Arc::new(tokio::sync::Semaphore::new(1)),
                },
                done,
                cancel,
                authorization: Some(authorization),
                _slot: capacity.clone().try_acquire_owned().unwrap(),
            },
            Err(interrupted),
        );
        let outcome = result
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let event = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        release.send(()).unwrap();
        block_on(owner.shutdown()).unwrap();
        assert_eq!(fixture(root.path(), "SELECT 1;"), (1, 1, 1, 1, 100));
        assert_eq!(capacity.available_permits(), 1);
        assert_eq!(outcome, Err(HttpError::SourcePolicyUnavailable));
        assert!(matches!(
            event.event,
            Event::Error(HttpError::SourcePolicyUnavailable)
        ));
    }
}
