//! Actual owned process termination preserves an interrupted source attempt as uncertain.
use super::*;
use taviolo_core::security::{LibraryId, PrincipalId};
use taviolo_runtime::persistence::acquisitions::{FeedRunDeferReason, RecurringFeedRunId};

#[test]
#[ignore = "owned feed-run HTTP child, invoked and killed by bounded parent fixture"]
fn feed_run_transport_child() {
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_FEED_RUN_TEST_ROOT").unwrap());
    let principal = PrincipalId(
        std::env::var("TAVIOLO_FEED_RUN_TEST_PRINCIPAL")
            .unwrap()
            .parse()
            .unwrap(),
    );
    let library = LibraryId(
        std::env::var("TAVIOLO_FEED_RUN_TEST_LIBRARY")
            .unwrap()
            .parse()
            .unwrap(),
    );
    let id = RecurringFeedRunId::from_u64(
        std::env::var("TAVIOLO_FEED_RUN_TEST_ID")
            .unwrap()
            .parse()
            .unwrap(),
    )
    .unwrap();
    let address: SocketAddr = std::env::var("TAVIOLO_FEED_RUN_TEST_ADDRESS")
        .unwrap()
        .parse()
        .unwrap();
    let origin = format!("http://owned-process-feed.test:{}", address.port());
    let owner = StoreOwner::open(&root, NonZeroU16::new(16).unwrap()).unwrap();
    let input = block_on(async {
        let FeedRunClaimDecision::Claimed(claim) = owner
            .client()
            .claim_recurring_feed_run(principal, library, true, id, limits())
            .await
            .unwrap()
        else {
            panic!("owned child due feed claim missing")
        };
        FeedRunExecutionInput {
            principal,
            library,
            lease: claim.lease,
            limits: limits(),
            on_failure: FeedRunFailureDisposition::RetryAt { not_before: 0 },
        }
    });
    let http = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[address.port()],
            vec![PinnedOrigin::new(&origin, &[address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::MIN,
            Duration::from_secs(10),
            Duration::from_secs(60),
            Duration::from_secs(120),
            4,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap();
    let _ = http.observe_feed(&owner, input, |_| DiscoveryEligibility::Eligible);
    panic!("owned child returned before parent terminated its held HTTP request");
}

#[test]
fn killing_the_actual_owned_feed_reader_preserves_budget_until_explicit_reconciliation_and_a_new_generation()
 {
    use std::process::{Child, Command, Stdio};
    use wait_timeout::ChildExt;
    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let (_release, gate) = tokio::sync::watch::channel(false);
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let requests = count.clone();
    let network = HttpFixture::new(move |_| {
        if requests.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            Reply::Hold {
                prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n<rss".to_vec(),
                suffix: Vec::new(),
                gate: gate.clone(),
            }
        } else {
            Reply::Raw(response(200, "", BODY))
        }
    });
    let origin = format!("http://owned-process-feed.test:{}", network.address.port());
    let (f, id) = prepare_plan(&format!("{origin}/feed"));
    block_on(f.owner.shutdown()).unwrap();
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "transport::process::feed_run_transport_child",
                "--nocapture",
            ])
            .env("TAVIOLO_FEED_RUN_TEST_ROOT", f.root.path())
            .env(
                "TAVIOLO_FEED_RUN_TEST_PRINCIPAL",
                f.scope.principal.0.to_string(),
            )
            .env(
                "TAVIOLO_FEED_RUN_TEST_LIBRARY",
                f.scope.library.0.to_string(),
            )
            .env("TAVIOLO_FEED_RUN_TEST_ID", id.get().to_string())
            .env("TAVIOLO_FEED_RUN_TEST_ADDRESS", network.address.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while network.requests().is_empty() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned feed child exited before real request readiness"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "owned feed child request readiness deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(taviolo_runtime::persistence::StateAuthority::try_acquire(f.root.path()).is_err());
    child.0.kill().unwrap();
    let status = child
        .0
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert!(!status.success());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while network.active() != 0 {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(network.requests().len(), 1);
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let previous = block_on(owner.client().inspect_recurring_feed_run_lease(
        f.scope.principal,
        f.scope.library,
        true,
        id,
    ))
    .unwrap()
    .unwrap()
    .lease;
    assert!(
        taviolo_runtime::sources::http::reconcile_feed_run(
            &owner,
            f.scope.principal,
            f.scope.library,
            true,
            previous,
            FeedRunFailureDisposition::RetryAt { not_before: 0 }
        )
        .is_err()
    );
    block_on(async {
        let c = owner.client();
        let original = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original.state, JobState::Running);
        assert_eq!(original.attempts, 1);
        assert_eq!(original.max_attempts.get(), 2);
        assert!(
            c.inspect_recurring_feed_run_observation(f.scope.principal, f.scope.library, true, id)
                .await
                .unwrap()
                .is_none()
        );
        let recovered = c
            .recover_recurring_feed_runs(f.scope.principal, f.scope.library, true, NonZeroU8::MIN)
            .await
            .unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(
            recovered[0].state,
            JobState::Reconciling {
                cancel_requested: false
            }
        );
        assert_eq!(recovered[0].attempts, 1);
        assert!(matches!(
            c.claim_recurring_feed_run(f.scope.principal, f.scope.library, true, id, limits())
                .await
                .unwrap(),
            FeedRunClaimDecision::Deferred(FeedRunDeferReason::AlreadyHeld)
        ));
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
    let stopped = taviolo_runtime::sources::http::reconcile_feed_run(
        &owner,
        f.scope.principal,
        f.scope.library,
        true,
        previous,
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    )
    .unwrap();
    assert_eq!(stopped.state, JobState::Ready { not_before: 0 });
    assert_eq!(stopped.attempts, 1);
    assert_eq!(stopped.max_attempts.get(), 2);
    let input = block_on(async {
        let FeedRunClaimDecision::Claimed(claim) = owner
            .client()
            .claim_recurring_feed_run(f.scope.principal, f.scope.library, true, id, limits())
            .await
            .unwrap()
        else {
            panic!("explicit reconciled retry missing")
        };
        assert_eq!(claim.lease.attempt().generation.get(), 2);
        FeedRunExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: claim.lease,
            limits: limits(),
            on_failure: FeedRunFailureDisposition::Fail,
        }
    });
    let replay = taviolo_runtime::sources::http::reconcile_feed_run(
        &owner,
        f.scope.principal,
        f.scope.library,
        true,
        previous,
        FeedRunFailureDisposition::RetryAt { not_before: 0 },
    )
    .unwrap();
    assert_eq!(replay, stopped);
    assert!(
        taviolo_runtime::sources::http::reconcile_feed_run(
            &owner,
            f.scope.principal,
            f.scope.library,
            true,
            previous,
            FeedRunFailureDisposition::Fail
        )
        .is_err()
    );
    let active = block_on(owner.client().inspect_recurring_feed_run_lease(
        f.scope.principal,
        f.scope.library,
        true,
        id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(active.lease, input.lease);
    assert_eq!(active.record.attempts, 2);
    assert_eq!(active.record.state, JobState::Running);
    let http = source(&origin, network.address);
    let observed = http
        .observe_feed(&owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap();
    assert_eq!(observed.run.state, JobState::Completed);
    assert_eq!(observed.run.attempts, 2);
    assert_eq!(observed.generation.get(), 2);
    assert_eq!(network.requests().len(), 2);
    http.shutdown().unwrap();
    network.close();
    block_on(owner.shutdown()).unwrap();
}
