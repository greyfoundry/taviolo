use super::*;

#[test]
fn explicit_native_reconciliation_can_retire_an_undispatched_attempt_without_refunding_its_budget()
{
    for cancel in [false, true] {
        let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
        let origin = format!("http://owned-undispatched.test:{}", network.address.port());
        let (f, run, input) = prepare(&format!("{origin}/feed"), FeedRunFailureDisposition::Fail);
        if cancel {
            block_on(f.owner.client().cancel_recurring_feed_run(
                f.scope.principal,
                f.scope.library,
                true,
                run,
            ))
            .unwrap();
        }
        assert!(
            taviolo_runtime::sources::http::reconcile_feed_run(
                &f.owner,
                f.scope.principal,
                f.scope.library,
                true,
                input.lease,
                FeedRunFailureDisposition::RetryAt { not_before: -1 }
            )
            .is_err()
        );
        assert!(
            block_on(f.owner.client().inspect_recurring_feed_run_lease(
                f.scope.principal,
                f.scope.library,
                true,
                run
            ))
            .unwrap()
            .is_some()
        );
        let stopped = taviolo_runtime::sources::http::reconcile_feed_run(
            &f.owner,
            f.scope.principal,
            f.scope.library,
            true,
            input.lease,
            FeedRunFailureDisposition::RetryAt { not_before: 0 },
        )
        .unwrap();
        assert_eq!(stopped.attempts, 1);
        assert_eq!(stopped.max_attempts.get(), 2);
        assert_eq!(
            stopped.state,
            if cancel {
                JobState::Cancelled
            } else {
                JobState::Ready { not_before: 0 }
            }
        );
        let http = source(&origin, network.address);
        assert!(
            http.observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
                .is_err()
        );
        assert!(network.requests().is_empty());
        block_on(async {
            assert!(
                f.owner
                    .client()
                    .inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run)
                    .await
                    .unwrap()
                    .is_none()
            );
        });
        http.shutdown().unwrap();
        network.close();
        block_on(f.owner.shutdown()).unwrap();
    }
}
#[test]
fn ignored_native_writes_or_deferred_commit_failure_preserve_the_whole_attempt_without_a_partial_checkpoint()
 {
    use sqlx::{ConnectOptions, Connection};
    for statement in [
        "CREATE TRIGGER owned_feed_fault BEFORE INSERT ON recurring_feed_observations BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER owned_feed_fault BEFORE INSERT ON recurring_source_pages BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER owned_feed_fault BEFORE INSERT ON recurring_feed_observation_links BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER owned_feed_fault BEFORE UPDATE ON recurring_feed_attempts WHEN NEW.stopped_at IS NOT NULL BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER owned_feed_fault BEFORE UPDATE ON recurring_feed_runs WHEN NEW.active_generation IS NULL AND OLD.active_generation IS NOT NULL BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TABLE owned_feed_commit_parent(id INTEGER PRIMARY KEY); CREATE TABLE owned_feed_commit_child(id INTEGER REFERENCES owned_feed_commit_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER owned_feed_fault AFTER INSERT ON recurring_feed_observations BEGIN INSERT INTO owned_feed_commit_child VALUES(999); END;",
    ] {
        let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
        let origin = format!("http://owned-native-fault.test:{}", network.address.port());
        let (f, run) = prepare_plan(&format!("{origin}/feed"));
        block_on(f.owner.shutdown()).unwrap();
        let guard =
            taviolo_runtime::persistence::StateAuthority::try_acquire(f.root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            sqlx::raw_sql(statement).execute(&mut c).await.unwrap();
            c.close().await.unwrap();
        });
        drop(guard);
        let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let input = block_on(async {
            let FeedRunClaimDecision::Claimed(claim) = owner
                .client()
                .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run, limits())
                .await
                .unwrap()
            else {
                panic!("owned native fault claim missing")
            };
            FeedRunExecutionInput {
                principal: f.scope.principal,
                library: f.scope.library,
                lease: claim.lease,
                limits: limits(),
                on_failure: FeedRunFailureDisposition::Fail,
            }
        });
        let http = source(&origin, network.address);
        let failure = http
            .observe_feed(&owner, input, |_| DiscoveryEligibility::Eligible)
            .unwrap_err();
        assert!(failure.record.is_none());
        assert_eq!(network.requests().len(), 1);
        block_on(async {
            let c = owner.client();
            let record = c
                .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(record.state, JobState::Running);
            assert_eq!(record.attempts, 1);
            assert_eq!(record.trigger.cycle.admitted, 0);
            assert!(
                c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run)
                    .await
                    .unwrap()
                    .is_some()
            );
            assert!(
                c.inspect_recurring_feed_run_observation(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run
                )
                .await
                .unwrap()
                .is_none()
            );
            assert!(
                c.inspect_recurring_discovery_page_head(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    record.trigger.cycle.id
                )
                .await
                .unwrap()
                .is_none()
            );
            assert!(
                c.list_http_acquisitions(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    None,
                    NonZeroU8::MIN
                )
                .await
                .unwrap()
                .entries
                .is_empty()
            );
        });
        http.shutdown().unwrap();
        network.close();
        block_on(owner.shutdown()).unwrap();
        let guard =
            taviolo_runtime::persistence::StateAuthority::try_acquire(f.root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_feed_observations),(SELECT count(*) FROM recurring_source_pages),(SELECT count(*) FROM recurring_feed_attempts WHERE stopped_at IS NOT NULL)").fetch_one(&mut c).await.unwrap();
            assert_eq!(counts, (0, 0, 0));
            assert!(
                sqlx::query("PRAGMA foreign_key_check")
                    .fetch_all(&mut c)
                    .await
                    .unwrap()
                    .is_empty()
            );
            c.close().await.unwrap();
        });
    }
}

#[test]
fn complete_observation_metadata_survives_source_key_loss_and_cannot_restart_completed_io() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!(
        "http://owned-keyless-result.test:{}",
        network.address.port()
    );
    let (f, run, input) = prepare(&format!("{origin}/feed"), FeedRunFailureDisposition::Fail);
    let http = source(&origin, network.address);
    let observed = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap();
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("saved-owned.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_recurring_feed_run_observation(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap(),
            Some(observed)
        );
        assert!(
            c.inspect_recurring_feed_run_lease(f.scope.principal, f.scope.library, true, run)
                .await
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, run, limits())
                .await
                .unwrap(),
            FeedRunClaimDecision::Deferred(_)
        ));
        assert!(!f.root.path().join("acquisition.key").exists());
        owner.shutdown().await.unwrap();
    });
}
