use std::num::NonZeroU16;
use std::time::Duration;
use std::{
    net::SocketAddr,
    num::{NonZeroU32, NonZeroU64},
    path::Path,
};
use taviolo_core::security::Action;
use taviolo_runtime::sources::http::{
    HttpAcquisitionError, HttpDns, HttpError, HttpLimits, HttpPhase, HttpSourceOwner, HttpTrust,
    NetworkPolicy, PinnedOrigin,
};
use taviolo_runtime::{
    content::LocalContent,
    persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionClaim, AcquisitionKey, HttpAcquisitionRequest,
            SourceUri,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};

#[path = "support/http_source.rs"]
mod support;
use support::{Fixture, Reply, response};

#[test]
#[ignore = "owned committed-cooldown fixture invoked and killed by bounded parent test"]
fn committed_cooldown_child() {
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_HTTP_COOLDOWN_ROOT").unwrap());
    let fixture = Fixture::new(|_| Reply::Raw(response(429, "Retry-After: 172800\r\n", b"")));
    let origin = format!("http://killed-cooldown.test:{}", fixture.address.port());
    let (scope, owner, claim) = setup(&root, &format!("{origin}/first"), 100);
    block_on(
        owner.client().admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse("pending-after-kill").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned(format!("{origin}/second")).unwrap(),
                100,
                3,
            )
            .unwrap(),
            NonZeroU32::new(32).unwrap(),
        ),
    )
    .unwrap();
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let network = source(&[(origin, fixture.address)], 1);
    assert!(matches!(
        network.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::HttpStatus {
            status: 429,
            ..
        }))
    ));
    assert_eq!(fixture.requests().len(), 1);
    let policies = block_on(
        owner
            .client()
            .list_source_cooldowns(None, std::num::NonZeroU8::MIN),
    )
    .unwrap();
    assert_eq!(policies.entries.len(), 1);
    let mut checkpoint = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("cooldown-checkpoint"))
        .unwrap();
    use std::io::Write;
    checkpoint.write_all(b"committed").unwrap();
    checkpoint.sync_all().unwrap();
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[test]
fn process_kill_preserves_committed_cooldown_and_does_not_free_the_unknown_attempt() {
    use std::num::NonZeroU8;
    use std::process::{Child, Command, Stdio};
    use std::time::Instant;
    use taviolo_core::jobs::JobState;
    use taviolo_runtime::persistence::acquisitions::{AcquisitionId, HttpClaimWindow};
    use wait_timeout::ChildExt;
    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "committed_cooldown_child",
                "--nocapture",
            ])
            .env("TAVIOLO_HTTP_COOLDOWN_ROOT", root.path())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while std::fs::read(root.path().join("cooldown-checkpoint"))
        .ok()
        .as_deref()
        != Some(b"committed".as_slice())
    {
        assert!(
            Instant::now() < deadline,
            "committed cooldown checkpoint deadline"
        );
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "cooldown child exited before checkpoint"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    child.0.kill().unwrap();
    assert!(
        child
            .0
            .wait_timeout(Duration::from_secs(30))
            .unwrap()
            .is_some()
    );
    let scope = provision_local_scope(root.path(), &ProvisioningKey::parse("http-native").unwrap())
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let policies = block_on(owner.client().list_source_cooldowns(None, NonZeroU8::MIN)).unwrap();
    assert_eq!(policies.entries.len(), 1);
    assert!(
        policies.entries[0].not_before.unwrap()
            > time::OffsetDateTime::now_utc().unix_timestamp() + 86400
    );
    let selection = block_on(
        owner.client().select_http_acquisition(
            true,
            HttpClaimWindow::new(
                AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 200).unwrap(),
                NonZeroU16::new(600).unwrap(),
                None,
                NonZeroU8::new(8).unwrap(),
                vec![],
            )
            .unwrap(),
        ),
    )
    .unwrap();
    assert!(selection.claim.is_none());
    assert_eq!(selection.deferred_cooldowns, 1);
    let running = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        AcquisitionId::from_u64(1).unwrap(),
    ))
    .unwrap()
    .unwrap();
    let pending = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        AcquisitionId::from_u64(2).unwrap(),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(running.snapshot.state, JobState::Running);
    assert_eq!(running.snapshot.attempts, 1);
    assert_eq!(
        pending.snapshot.state,
        JobState::Ready {
            not_before: pending.created_at
        }
    );
    assert_eq!(pending.snapshot.attempts, 0);
    let pressure = block_on(
        owner.client().select_http_acquisition(
            true,
            HttpClaimWindow::new(
                AcquisitionCapacity::new(NonZeroU16::MIN, 100).unwrap(),
                NonZeroU16::new(600).unwrap(),
                None,
                NonZeroU8::MIN,
                vec![],
            )
            .unwrap(),
        ),
    )
    .unwrap();
    assert_eq!(
        pressure.pressure,
        taviolo_runtime::persistence::acquisitions::SelectionPressure::Slots
    );
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn http_cooldown_survives_restart_without_claiming_another_job_for_that_host() {
    use std::num::NonZeroU8;
    use taviolo_runtime::{
        content::PartialDisposition, persistence::acquisitions::HttpClaimWindow,
    };
    let fixture = Fixture::new(|_| Reply::Raw(response(429, "Retry-After: 172800\r\n", b"")));
    let origin = format!("http://private-cooldown.test:{}", fixture.address.port());
    let root = tempfile::tempdir().unwrap();
    let before = time::OffsetDateTime::now_utc().unix_timestamp();
    let (scope, owner, claim) = setup(root.path(), &format!("{origin}/private-canary"), 100);
    let lease = claim.lease;
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let source = source(&[(origin.clone(), fixture.address)], 1);
    assert!(matches!(
        source.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::HttpStatus {
            status: 429,
            ..
        }))
    ));
    source.shutdown().unwrap();
    content
        .reconcile_partial(lease, PartialDisposition::Fail)
        .unwrap();
    let queued = block_on(
        owner.client().admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse("same-host").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned(format!("{origin}/another-private")).unwrap(),
                100,
                3,
            )
            .unwrap(),
            NonZeroU32::new(32).unwrap(),
        ),
    )
    .unwrap()
    .record;
    drop(content);
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let selection = block_on(
        owner.client().select_http_acquisition(
            true,
            HttpClaimWindow::new(
                AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
                NonZeroU16::new(600).unwrap(),
                None,
                NonZeroU8::new(8).unwrap(),
                vec![],
            )
            .unwrap(),
        ),
    )
    .unwrap();
    assert!(
        selection.claim.is_none(),
        "a committed cooldown must survive restart without reserving a new attempt"
    );
    assert_eq!(selection.deferred_cooldowns, 1);
    let policy = block_on(owner.client().list_source_cooldowns(None, NonZeroU8::MIN)).unwrap();
    assert_eq!(policy.entries.len(), 1);
    assert_eq!(policy.entries[0].last_status, 429);
    assert!(policy.entries[0].not_before.unwrap() >= before + 172800);
    assert_eq!(
        policy.entries[0].scope,
        taviolo_runtime::persistence::acquisitions::SourceCooldownScope::Host
    );
    let current = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        queued.id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(current.snapshot.attempts, 0);
    assert_eq!(fixture.requests().len(), 1);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn redirect_delay_is_job_scoped_and_cannot_pause_an_unrelated_target_job() {
    use taviolo_runtime::{
        content::PartialDisposition, persistence::acquisitions::SourceCooldownScope,
    };
    let target = Fixture::new(|_| Reply::Raw(response(200, "", b"independent target bytes")));
    let target_origin = format!("http://independent-target.test:{}", target.address.port());
    let location = format!("Location: {target_origin}/redirected\r\nRetry-After: 172800\r\n");
    let redirect = Fixture::new(move |_| Reply::Raw(response(302, &location, b"")));
    let origin = format!("http://delayed-redirect.test:{}", redirect.address.port());
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), &format!("{origin}/original"), 100);
    let lease = claim.lease;
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let network = source(
        &[
            (origin, redirect.address),
            (target_origin.clone(), target.address),
        ],
        2,
    );
    assert!(matches!(
        network.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::RedirectDeferred {
            not_before: Some(_)
        }))
    ));
    assert_eq!(redirect.requests().len(), 1);
    assert!(target.requests().is_empty());
    let listed = block_on(
        owner
            .client()
            .list_source_cooldowns(None, std::num::NonZeroU8::MIN),
    )
    .unwrap();
    assert_eq!(listed.entries.len(), 1);
    assert_eq!(listed.entries[0].scope, SourceCooldownScope::Job);
    assert_eq!(listed.entries[0].last_status, 302);
    queue_cooldown_fixture(
        &owner,
        scope,
        "independent",
        &format!("{target_origin}/direct"),
    );
    let independent = block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
        NonZeroU16::new(600).unwrap(),
    ))
    .unwrap()
    .unwrap();
    let asset = network.acquire(&content, independent).unwrap();
    assert_eq!(asset.byte_length, b"independent target bytes".len() as u64);
    content
        .verify_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    assert_eq!(target.requests().len(), 1);
    content
        .reconcile_partial(lease, PartialDisposition::Fail)
        .unwrap();
    network.shutdown().unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

fn queue_cooldown_fixture(owner: &StoreOwner, scope: ProvisionedScope, key: &str, uri: &str) {
    block_on(owner.client().admit_http_acquisition(
        scope.principal,
        scope.library,
        true,
        &AcquisitionKey::parse(key).unwrap(),
        HttpAcquisitionRequest::new(SourceUri::from_owned(uri.into()).unwrap(), 100, 3).unwrap(),
        NonZeroU32::new(32).unwrap(),
    ))
    .unwrap();
}

#[test]
fn redirected_connection_cannot_bypass_a_cooldown_for_its_actual_target() {
    use taviolo_runtime::content::PartialDisposition;
    let target = Fixture::new(|_| Reply::Raw(response(429, "Retry-After: 172800\r\n", b"")));
    let target_origin = format!("http://rate-limited-target.test:{}", target.address.port());
    let location = format!("Location: {target_origin}/redirected\r\n");
    let redirect = Fixture::new(move |_| Reply::Raw(response(302, &location, b"")));
    let origin = format!("http://unlimited-origin.test:{}", redirect.address.port());
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), &format!("{target_origin}/initial"), 100);
    let first = claim.lease;
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let network = source(
        &[
            (origin.clone(), redirect.address),
            (target_origin, target.address),
        ],
        2,
    );
    assert!(matches!(
        network.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::HttpStatus {
            status: 429,
            ..
        }))
    ));
    content
        .reconcile_partial(first, PartialDisposition::Fail)
        .unwrap();
    queue_cooldown_fixture(&owner, scope, "redirected", &format!("{origin}/try"));
    let claim = block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
        NonZeroU16::new(600).unwrap(),
    ))
    .unwrap()
    .unwrap();
    let second = claim.lease;
    assert!(matches!(
        network.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::SourceCooldown {
            not_before: Some(_)
        }))
    ));
    assert_eq!(target.requests().len(), 1);
    assert_eq!(redirect.requests().len(), 1);
    content
        .reconcile_partial(second, PartialDisposition::Fail)
        .unwrap();
    network.shutdown().unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn checked_policy_clear_does_not_clear_newer_feedback_or_release_partial_bytes() {
    use taviolo_runtime::{
        content::PartialDisposition,
        persistence::{acquisitions::AcquisitionError, store::RequestError},
    };
    let fixture = Fixture::new(|_| Reply::Raw(response(503, "Retry-After: 172800\r\n", b"")));
    let origin = format!("http://clear-policy.test:{}", fixture.address.port());
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, claim) = setup(root.path(), &format!("{origin}/first"), 100);
    let first = claim.lease;
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    let network = source(&[(origin.clone(), fixture.address)], 1);
    assert!(matches!(
        network.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::HttpStatus {
            status: 503,
            ..
        }))
    ));
    content
        .reconcile_partial(first, PartialDisposition::Fail)
        .unwrap();
    let client = owner.client();
    let one = block_on(client.list_source_cooldowns(None, std::num::NonZeroU8::MIN))
        .unwrap()
        .entries[0];
    assert_eq!(one.revision.get(), 1);
    let cleared = block_on(client.clear_source_cooldown(one.id, 1)).unwrap();
    assert_eq!(cleared.revision.get(), 2);
    assert_eq!(cleared.not_before, Some(0));
    assert_eq!(
        block_on(client.clear_source_cooldown(one.id, 1)),
        Err(RequestError::Operation(AcquisitionError::CooldownConflict))
    );
    queue_cooldown_fixture(&owner, scope, "new-response", &format!("{origin}/second"));
    let claim = block_on(client.claim_http_acquisition(
        true,
        AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
        NonZeroU16::new(600).unwrap(),
    ))
    .unwrap()
    .unwrap();
    let second = claim.lease;
    assert!(matches!(
        network.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::HttpStatus {
            status: 503,
            ..
        }))
    ));
    let latest = block_on(client.list_source_cooldowns(None, std::num::NonZeroU8::MIN))
        .unwrap()
        .entries[0];
    assert_eq!(latest.id, one.id);
    assert_eq!(latest.revision.get(), 3);
    assert!(latest.not_before.unwrap() >= one.not_before.unwrap());
    assert_eq!(
        block_on(client.clear_source_cooldown(one.id, 2)),
        Err(RequestError::Operation(AcquisitionError::CooldownConflict))
    );
    assert_eq!(
        block_on(client.list_source_cooldowns(None, std::num::NonZeroU8::MIN))
            .unwrap()
            .entries[0],
        latest
    );
    let retained = content
        .retired_partials(None, std::num::NonZeroU8::MIN)
        .unwrap()
        .entries[0];
    assert_eq!(retained.retained_reservation_bytes, 100);
    content
        .reconcile_partial(second, PartialDisposition::Fail)
        .unwrap();
    network.shutdown().unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
    let database = std::fs::read(root.path().join("state.sqlite3")).unwrap();
    assert!(
        !database
            .windows(b"clear-policy.test".len())
            .any(|w| w == b"clear-policy.test")
    );
}

#[test]
fn selected_useful_request_acquires_and_reopens_offline_without_claiming_busy_host() {
    use std::num::NonZeroU8;
    use taviolo_runtime::persistence::acquisitions::{HttpClaimWindow, SourceHost};
    let expected = b"selected native fixture bytes";
    let fixture = Fixture::new(|_| Reply::Raw(response(200, "", b"selected native fixture bytes")));
    let origin = format!("http://content.test:{}", fixture.address.port());
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("selected-http").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (busy, wanted) = block_on(async {
        let client = owner.client();
        client
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let busy = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("busy").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned("https://busy.test/private".into()).unwrap(),
                    100,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap()
            .record;
        let wanted = client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("useful").unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned(format!("{origin}/file")).unwrap(),
                    100,
                    3,
                )
                .unwrap(),
                NonZeroU32::new(8).unwrap(),
            )
            .await
            .unwrap()
            .record;
        (busy, wanted)
    });
    let excluded =
        SourceHost::from_source(&SourceUri::from_owned("http://busy.test:8080/".into()).unwrap())
            .unwrap();
    let selection = block_on(
        owner.client().select_http_acquisition(
            true,
            HttpClaimWindow::new(
                AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 200).unwrap(),
                NonZeroU16::new(600).unwrap(),
                None,
                NonZeroU8::new(8).unwrap(),
                vec![excluded],
            )
            .unwrap(),
        ),
    )
    .unwrap();
    assert_eq!(selection.deferred_hosts, 1);
    let claim = selection.claim.unwrap();
    assert_eq!(claim.record.id, wanted.id);
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let source = source(&[(origin, fixture.address)], 1);
    let asset = source.acquire(&content, claim).unwrap();
    assert_eq!(asset.byte_length, expected.len() as u64);
    assert_eq!(
        block_on(
            owner
                .client()
                .inspect_acquisition(scope.principal, scope.library, true, busy.id)
        )
        .unwrap()
        .unwrap()
        .snapshot,
        busy.snapshot
    );
    assert_eq!(fixture.requests().len(), 1);
    drop(content);
    source.shutdown().unwrap();
    block_on(owner.shutdown()).unwrap();
    fixture.close();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut reader = content
        .open_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    let mut bytes = Vec::new();
    let mut verified = false;
    while let Some(chunk) = reader.next_chunk().unwrap() {
        bytes.extend_from_slice(chunk.bytes());
        verified |= chunk.verified();
    }
    assert!(verified);
    assert_eq!(bytes, expected);
    drop(reader);
    content
        .verify_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn interrupted_http_retries_with_retained_bytes_and_commits_only_the_complete_attempt() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use taviolo_runtime::content::PartialDisposition;
    let requests = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&requests);
    let (gate, held) = tokio::sync::watch::channel(false);
    let fixture = Fixture::new(move |_| {
        if count.fetch_add(1, Ordering::AcqRel) == 0 {
            Reply::Hold {
                prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\npartial".to_vec(),
                suffix: vec![],
                gate: held.clone(),
            }
        } else {
            Reply::Raw(response(200, "", b"complete representation"))
        }
    });
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, first) = setup(root.path(), &fixture.url("/file"), 100);
    let lease = first.lease;
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let source = source(&[(fixture.url(""), fixture.address)], 2);
    std::thread::scope(|threads| {
        let running = threads.spawn(|| source.acquire(&content, first));
        wait_for(|| {
            std::fs::read_dir(root.path().join("content-v1/staging"))
                .unwrap()
                .any(|entry| std::fs::read(entry.unwrap().path()).unwrap().len() == 7)
        });
        assert_eq!(
            content.reconcile_partial(lease, PartialDisposition::Fail),
            Err(taviolo_runtime::content::ContentError::Busy)
        );
        gate.send(true).unwrap();
        assert_eq!(
            running.join().unwrap(),
            Err(HttpAcquisitionError::Source(HttpError::Protocol))
        );
    });
    let retired = content
        .reconcile_partial(lease, PartialDisposition::RetryAt { not_before: 0 })
        .unwrap();
    assert_eq!(retired.retained_reservation_bytes, 100);
    let next = block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 200).unwrap(),
        NonZeroU16::new(600).unwrap(),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(next.record.snapshot.attempts, 2);
    let asset = source.acquire(&content, next).unwrap();
    content
        .verify_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    assert_eq!(
        content
            .reconcile_partial(lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap(),
        retired
    );
    let retained = std::fs::read_dir(root.path().join("content-v1/staging"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(retained, vec![b"partial".to_vec()]);
    drop(content);
    source.shutdown().unwrap();
    block_on(owner.shutdown()).unwrap();
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
fn limits(active: u16) -> HttpLimits {
    HttpLimits::new(
        NonZeroU16::new(active).unwrap(),
        Duration::from_secs(3),
        Duration::from_secs(5),
        Duration::from_secs(20),
        4,
    )
    .unwrap()
}
fn source(origins: &[(String, SocketAddr)], active: u16) -> HttpSourceOwner {
    let ports = origins
        .iter()
        .map(|(_, address)| address.port())
        .collect::<Vec<_>>();
    let pins = origins
        .iter()
        .map(|(origin, address)| PinnedOrigin::new(origin, &[address.ip()]).unwrap())
        .collect();
    HttpSourceOwner::new(
        NetworkPolicy::new(&ports, pins).unwrap(),
        HttpTrust::bundled().unwrap(),
        limits(active),
        HttpDns::system(),
    )
    .unwrap()
}
fn collect(source: &HttpSourceOwner, uri: &str, max: u64) -> Result<Vec<u8>, HttpError> {
    let mut read = source.read(
        SourceUri::from_owned(uri.into()).unwrap(),
        NonZeroU64::new(max).unwrap(),
    )?;
    let mut bytes = Vec::new();
    while let Some(chunk) = read.next_chunk()? {
        assert_eq!(chunk.offset(), bytes.len() as u64);
        assert!(chunk.bytes().len() <= taviolo_runtime::content::MAX_CHUNK);
        assert_eq!(format!("{chunk:?}"), "HttpChunk([REDACTED])");
        bytes.extend_from_slice(chunk.bytes());
    }
    assert_eq!(read.finish()?.byte_length, bytes.len() as u64);
    Ok(bytes)
}
fn setup(root: &Path, uri: &str, max: u64) -> (ProvisionedScope, StoreOwner, AcquisitionClaim) {
    let scope =
        provision_local_scope(root, &ProvisioningKey::parse("http-native").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(128).unwrap()).unwrap();
    let claim = block_on(async {
        let client = owner.client();
        client
            .grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        client
            .admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse("http-native").unwrap(),
                HttpAcquisitionRequest::new(SourceUri::from_owned(uri.into()).unwrap(), max, 3)
                    .unwrap(),
                NonZeroU32::new(32).unwrap(),
            )
            .await
            .unwrap();
        client
            .claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), max * 4).unwrap(),
                NonZeroU16::new(600).unwrap(),
            )
            .await
            .unwrap()
            .unwrap()
    });
    (scope, owner, claim)
}

#[test]
fn acquisition_does_not_accept_a_changed_source_for_a_genuine_lease() {
    let expected = Fixture::new(|_| Reply::Raw(response(200, "", b"original bytes")));
    let changed = Fixture::new(|_| Reply::Raw(response(200, "", b"different bytes")));
    let original = expected.url("/original");
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, mut claim) = setup(root.path(), &original, 100);
    let id = claim.record.id;
    claim.source = SourceUri::from_owned(changed.url("/changed")).unwrap();
    let source = source(
        &[
            (expected.url(""), expected.address),
            (changed.url(""), changed.address),
        ],
        2,
    );
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    assert_eq!(
        source.acquire(&content, claim),
        Err(HttpAcquisitionError::Source(HttpError::ClaimMismatch))
    );
    assert!(expected.requests().is_empty());
    assert!(changed.requests().is_empty());
    assert!(
        content
            .acquisition_result(scope.principal, scope.library, id, true)
            .unwrap()
            .is_none()
    );
    drop(content);
    source.shutdown().unwrap();
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn real_native_http_acquisition_reopens_offline_with_an_unavailable_source() {
    for bytes in [
        vec![0x5a; 2 * taviolo_runtime::content::MAX_CHUNK + 17],
        vec![],
    ] {
        let served = bytes.clone();
        let fixture = Fixture::new(move |_| Reply::Raw(response(200, "", &served)));
        let address = fixture.address;
        let origin = format!("http://content.test:{}", address.port());
        let uri = format!("{origin}/file?token=synthetic#fragment");
        let root = tempfile::tempdir().unwrap();
        let (scope, owner, claim) = setup(root.path(), &uri, bytes.len() as u64 + 1);
        let id = claim.record.id;
        let source = source(&[(origin, address)], 2);
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let asset = source.acquire(&content, claim).unwrap();
        assert_eq!(asset.byte_length, bytes.len() as u64);
        assert_eq!(
            content
                .acquisition_result(scope.principal, scope.library, id, true)
                .unwrap(),
            Some(asset)
        );
        let requests = fixture.requests();
        assert_eq!(requests.len(), 1);
        let request = std::str::from_utf8(&requests[0]).unwrap();
        assert!(request.starts_with("GET /file?token=synthetic HTTP/1.1\r\n"));
        assert!(!request.contains("fragment"));
        assert!(!request.to_lowercase().contains("authorization:"));
        assert!(!request.to_lowercase().contains("cookie:"));
        assert!(request.to_lowercase().contains("accept-encoding: identity"));
        drop(content);
        source.shutdown().unwrap();
        block_on(owner.shutdown()).unwrap();
        fixture.close();
        assert!(std::net::TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_err());
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let mut reader = content
            .open_asset(scope.principal, scope.library, asset.id, true)
            .unwrap();
        let mut actual = Vec::new();
        let mut verified = false;
        while let Some(chunk) = reader.next_chunk().unwrap() {
            actual.extend_from_slice(chunk.bytes());
            verified |= chunk.verified();
        }
        assert!(verified);
        assert_eq!(actual, bytes);
        drop(reader);
        content
            .verify_asset(scope.principal, scope.library, asset.id, true)
            .unwrap();
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn framing_status_encoding_and_actual_byte_limits_are_enforced() {
    let fixture = Fixture::new(|request| {
        let request = std::str::from_utf8(request).unwrap();
        let raw = if request.starts_with("GET /chunked ") {
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n".to_vec()
        } else if request.starts_with("GET /short ") {
            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nshort".to_vec()
        } else if request.starts_with("GET /close ") {
            b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nclosed".to_vec()
        } else if request.starts_with("GET /gzip ") {
            response(200, "Content-Encoding: gzip\r\n", b"encoded")
        } else if request.starts_with("GET /partial ") {
            response(206, "", b"partial")
        } else if request.starts_with("GET /headers-large ") {
            response(
                200,
                &format!("X-Large: {}\r\n", "x".repeat(17000)),
                b"must not be exposed",
            )
        } else if request.starts_with("GET /headers-many ") {
            response(
                200,
                &"X-Field: value\r\n".repeat(65),
                b"must not be exposed",
            )
        } else if request.starts_with("GET /bad-chunk ") {
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nNOTHEX\r\nsecret".to_vec()
        } else if request.starts_with("GET /429 ") {
            response(429, "Retry-After: 7\r\n", b"sensitive remote error")
        } else if request.starts_with("GET /date ") {
            response(
                503,
                &format!(
                    "Retry-After: {}\r\n",
                    httpdate::fmt_http_date(
                        std::time::SystemTime::now() + Duration::from_secs(7 * 86400)
                    )
                ),
                b"sensitive remote error",
            )
        } else {
            response(500, "", b"sensitive remote error")
        };
        Reply::Raw(raw)
    });
    let source = source(&[(fixture.url(""), fixture.address)], 2);
    assert_eq!(
        collect(&source, &fixture.url("/chunked"), 5).unwrap(),
        b"abcde"
    );
    assert_eq!(
        collect(&source, &fixture.url("/close"), 6).unwrap(),
        b"closed"
    );
    for (path, max, error) in [
        ("/chunked", 4, HttpError::TooLarge),
        ("/short", 100, HttpError::Protocol),
        ("/short", 10, HttpError::TooLarge),
        ("/gzip", 100, HttpError::Encoding),
        ("/partial", 100, HttpError::Protocol),
        ("/headers-large", 100, HttpError::Protocol),
        ("/headers-many", 100, HttpError::Protocol),
        ("/bad-chunk", 100, HttpError::Protocol),
        (
            "/429",
            100,
            HttpError::HttpStatus {
                status: 429,
                retry_after: Some(7),
            },
        ),
        (
            "/date",
            100,
            HttpError::HttpStatus {
                status: 503,
                retry_after: Some(86400),
            },
        ),
        (
            "/500",
            100,
            HttpError::HttpStatus {
                status: 500,
                retry_after: None,
            },
        ),
    ] {
        assert_eq!(collect(&source, &fixture.url(path), max), Err(error));
        assert!(!format!("{error:?}: {error}").contains("sensitive"));
        assert!(std::error::Error::source(&error).is_none());
    }
    source.shutdown().unwrap();
}

#[test]
fn redirects_recheck_private_destinations_and_do_not_follow_loops_forever() {
    let secret = Fixture::new(|_| Reply::Raw(response(200, "", b"must never be requested")));
    let private = secret.url("/private");
    let fixture = Fixture::new(move |request| {
        let request = std::str::from_utf8(request).unwrap();
        let location = if request.starts_with("GET /private ") {
            private.as_str()
        } else if request.starts_with("GET /start ") {
            "/final"
        } else {
            "/loop"
        };
        if request.starts_with("GET /final ") {
            Reply::Raw(response(200, "", b"redirected bytes"))
        } else {
            Reply::Raw(response(302, &format!("Location: {location}\r\n"), b""))
        }
    });
    let policy = NetworkPolicy::new(
        &[fixture.address.port(), secret.address.port()],
        vec![PinnedOrigin::new(&fixture.url(""), &[fixture.address.ip()]).unwrap()],
    )
    .unwrap();
    let source = HttpSourceOwner::new(
        policy,
        HttpTrust::bundled().unwrap(),
        limits(2),
        HttpDns::system(),
    )
    .unwrap();
    assert_eq!(
        collect(&source, &fixture.url("/start"), 100).unwrap(),
        b"redirected bytes"
    );
    assert_eq!(
        collect(&source, &fixture.url("/private"), 100),
        Err(HttpError::PolicyDenied)
    );
    assert!(secret.requests().is_empty());
    let before = fixture.requests().len();
    assert_eq!(
        collect(&source, &fixture.url("/loop"), 100),
        Err(HttpError::Redirect)
    );
    assert_eq!(fixture.requests().len() - before, 5);
    source.shutdown().unwrap();
}

#[test]
fn native_http_source_has_bounded_owned_composition() {
    let policy = NetworkPolicy::new(&[80, 443], vec![]).unwrap();
    let limits = HttpLimits::new(
        NonZeroU16::new(2).unwrap(),
        Duration::from_secs(5),
        Duration::from_secs(10),
        Duration::from_secs(60),
        3,
    )
    .unwrap();
    let source = HttpSourceOwner::new(
        policy,
        HttpTrust::bundled().unwrap(),
        limits,
        HttpDns::system(),
    )
    .unwrap();
    assert_eq!(source.health().request_capacity, 2);
    assert!(
        PinnedOrigin::new(
            "http://169.254.169.254",
            &["169.254.169.254".parse().unwrap()]
        )
        .is_err()
    );
    source.shutdown().unwrap();
}

fn wait_for(mut condition: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while !condition() {
        assert!(
            std::time::Instant::now() < deadline,
            "controlled fixture deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn tls_config(expired: bool) -> (std::sync::Arc<rustls::ServerConfig>, Vec<u8>) {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut parameters = rcgen::CertificateParams::new(vec!["content.test".into()]).unwrap();
    if expired {
        parameters.not_before = rcgen::date_time_ymd(2000, 1, 1);
        parameters.not_after = rcgen::date_time_ymd(2001, 1, 1);
    }
    let cert = parameters.self_signed(&key).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.der().clone()],
        rustls_pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
    )
    .unwrap();
    (std::sync::Arc::new(config), cert.der().to_vec())
}

#[test]
fn real_https_requires_trust_name_and_validity_and_never_downgrades() {
    for expired in [false, true] {
        let http = Fixture::new(|_| Reply::Raw(response(200, "", b"insecure")));
        let downgrade = http.url("/private");
        let (config, certificate) = tls_config(expired);
        let tls = Fixture::tls(
            move |request| {
                if request.starts_with(b"GET /downgrade ") {
                    Reply::Raw(response(302, &format!("Location: {downgrade}\r\n"), b""))
                } else {
                    Reply::Raw(response(200, "", b"verified tls"))
                }
            },
            config,
        );
        let origin = format!("https://content.test:{}", tls.address.port());
        let wrong = format!("https://other.test:{}", tls.address.port());
        let policy = || {
            NetworkPolicy::new(
                &[tls.address.port(), http.address.port()],
                vec![
                    PinnedOrigin::new(&origin, &[tls.address.ip()]).unwrap(),
                    PinnedOrigin::new(&wrong, &[tls.address.ip()]).unwrap(),
                    PinnedOrigin::new(&http.url(""), &[http.address.ip()]).unwrap(),
                ],
            )
            .unwrap()
        };
        let untrusted = HttpSourceOwner::new(
            policy(),
            HttpTrust::bundled().unwrap(),
            limits(2),
            HttpDns::system(),
        )
        .unwrap();
        assert_eq!(
            collect(&untrusted, &format!("{origin}/file"), 100),
            Err(HttpError::Tls)
        );
        untrusted.shutdown().unwrap();
        let trusted = HttpSourceOwner::new(
            policy(),
            HttpTrust::from_der(&[certificate]).unwrap(),
            limits(2),
            HttpDns::system(),
        )
        .unwrap();
        assert_eq!(
            collect(&trusted, &format!("{wrong}/file"), 100),
            Err(HttpError::Tls)
        );
        if expired {
            assert_eq!(
                collect(&trusted, &format!("{origin}/file"), 100),
                Err(HttpError::Tls)
            );
            assert!(tls.requests().is_empty());
        } else {
            assert_eq!(
                collect(&trusted, &format!("{origin}/file"), 100).unwrap(),
                b"verified tls"
            );
            assert_eq!(
                collect(&trusted, &format!("{origin}/downgrade"), 100),
                Err(HttpError::Redirect)
            );
        }
        assert!(http.requests().is_empty());
        trusted.shutdown().unwrap();
    }
}

#[test]
fn explicit_ipv6_loopback_binding_uses_the_bound_transport() {
    let fixture = Fixture::ipv6(|_| Reply::Raw(response(200, "", b"ipv6")));
    let source = source(&[(fixture.url(""), fixture.address)], 2);
    assert_eq!(
        collect(&source, &fixture.url("/file"), 10).unwrap(),
        b"ipv6"
    );
    assert!(
        std::str::from_utf8(&fixture.requests()[0])
            .unwrap()
            .contains(&format!("host: {}", fixture.address))
    );
    source.shutdown().unwrap();
}

#[test]
fn shared_worker_admission_backpressure_cancel_and_stop_are_bounded() {
    shared_worker_scenario(false);
}
fn shared_worker_scenario(inject_parent_failure: bool) {
    let (gate, held) = tokio::sync::watch::channel(false);
    let fixture = Fixture::new(move |request| {
        if request.starts_with(b"GET /fast ") {
            return Reply::Raw(response(200, "", b"fast"));
        }
        Reply::Hold {
            prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\na".to_vec(),
            suffix: vec![],
            gate: held.clone(),
        }
    });
    let source = source(&[(fixture.url(""), fixture.address)], 17);
    std::thread::scope(|scope| {
        let (ready, seen) = std::sync::mpsc::channel();
        let mut releases = Vec::new();
        for _ in 0..16 {
            let source = &source;
            let uri = fixture.url("/held");
            let ready = ready.clone();
            let (release, waiting) = std::sync::mpsc::sync_channel(1);
            releases.push(release);
            scope.spawn(move || {
                let read = source
                    .read(
                        SourceUri::from_owned(uri).unwrap(),
                        NonZeroU64::new(1000000).unwrap(),
                    )
                    .unwrap();
                ready.send(()).unwrap();
                // A parent panic drops its scoped senders. Always stop the
                // owned read before reporting a release timeout or unwinding.
                let released = waiting.recv_timeout(Duration::from_secs(8));
                read.cancel().unwrap();
                assert!(
                    !matches!(released, Err(std::sync::mpsc::RecvTimeoutError::Timeout)),
                    "reader release deadline"
                );
            });
        }
        for _ in 0..16 {
            seen.recv_timeout(Duration::from_secs(8)).unwrap();
        }
        assert!(
            !inject_parent_failure,
            "synthetic parent assertion after readiness"
        );
        assert_eq!(source.health().active_requests, 16);
        assert_eq!(
            collect(&source, &fixture.url("/fast"), 10).unwrap(),
            b"fast"
        );
        let extra = source
            .read(
                SourceUri::from_owned(fixture.url("/held")).unwrap(),
                NonZeroU64::new(1000000).unwrap(),
            )
            .unwrap();
        assert_eq!(source.health().active_requests, 17);
        assert_eq!(
            source
                .read(
                    SourceUri::from_owned(fixture.url("/fast")).unwrap(),
                    NonZeroU64::new(10).unwrap()
                )
                .unwrap_err(),
            HttpError::Busy
        );
        drop(extra);
        for release in releases {
            release.send(()).unwrap();
        }
    });
    wait_for(|| source.health().active_requests == 0 && fixture.active() == 0);
    let mut read = source
        .read(
            SourceUri::from_owned(fixture.url("/held")).unwrap(),
            NonZeroU64::new(1000000).unwrap(),
        )
        .unwrap();
    source.stop();
    // Already-buffered bytes may precede the stopped error, but cannot become EOF.
    loop {
        match read.next_chunk() {
            Ok(Some(_)) => {}
            Err(HttpError::Unavailable) => break,
            other => panic!("unexpected stop outcome: {other:?}"),
        }
    }
    assert_eq!(read.finish(), Err(HttpError::Unavailable));
    source.shutdown().unwrap();
    wait_for(|| fixture.active() == 0);
    drop(gate);
}

#[test]
#[ignore = "owned HTTP unwind IPC fixture invoked by bounded parent test"]
fn shared_worker_parent_unwind_child() {
    assert_eq!(std::env::var("TAVIOLO_HTTP_TEST_UNWIND").unwrap(), "1");
    let failure = std::panic::catch_unwind(|| shared_worker_scenario(true))
        .expect_err("synthetic parent failure");
    assert_eq!(
        failure.downcast_ref::<&str>().copied(),
        Some("synthetic parent assertion after readiness")
    );
}

#[test]
fn shared_worker_fixture_parent_failure_cannot_strand_readers() {
    use std::process::{Child, Command, Stdio};
    use wait_timeout::ChildExt;
    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut child = OwnedChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "shared_worker_parent_unwind_child",
                "--nocapture",
            ])
            .env("TAVIOLO_HTTP_TEST_UNWIND", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let status = child.0.wait_timeout(Duration::from_secs(12)).unwrap();
    if status.is_none() {
        child.0.kill().unwrap();
        child.0.wait().unwrap();
    }
    assert!(
        status.is_some(),
        "parent assertion stranded owned HTTP readers past the process deadline"
    );
    assert!(status.unwrap().success());
}

#[test]
fn header_idle_and_total_deadlines_close_real_transports() {
    let (_gate, held) = tokio::sync::watch::channel(false);
    let fixture = Fixture::new(move |request| {
        if request.starts_with(b"GET /headers ") {
            return Reply::Stall;
        }
        Reply::Hold {
            prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n".to_vec(),
            suffix: vec![],
            gate: held.clone(),
        }
    });
    for (path, phase, idle, total, expected) in [
        ("/headers", 200, 3000, 5000, HttpPhase::Headers),
        ("/body", 3000, 200, 5000, HttpPhase::Body),
        ("/body", 3000, 3000, 200, HttpPhase::Total),
    ] {
        let source = HttpSourceOwner::new(
            NetworkPolicy::new(
                &[fixture.address.port()],
                vec![PinnedOrigin::new(&fixture.url(""), &[fixture.address.ip()]).unwrap()],
            )
            .unwrap(),
            HttpTrust::bundled().unwrap(),
            HttpLimits::new(
                NonZeroU16::new(2).unwrap(),
                Duration::from_millis(phase),
                Duration::from_millis(idle),
                Duration::from_millis(total),
                0,
            )
            .unwrap(),
            HttpDns::system(),
        )
        .unwrap();
        assert_eq!(
            collect(&source, &fixture.url(path), 100),
            Err(HttpError::Timeout(expected))
        );
        source.shutdown().unwrap();
        wait_for(|| fixture.active() == 0);
    }
}

#[test]
fn current_grant_revocation_or_cancellation_stops_a_held_acquisition() {
    for revoke in [false, true] {
        let (_gate, held) = tokio::sync::watch::channel(false);
        let fixture = Fixture::new(move |_| Reply::Hold {
            prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\npartial".to_vec(),
            suffix: vec![],
            gate: held.clone(),
        });
        let root = tempfile::tempdir().unwrap();
        let (scope, owner, claim) = setup(root.path(), &fixture.url("/file"), 100);
        let id = claim.record.id;
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        let source = HttpSourceOwner::new(
            NetworkPolicy::new(
                &[fixture.address.port()],
                vec![PinnedOrigin::new(&fixture.url(""), &[fixture.address.ip()]).unwrap()],
            )
            .unwrap(),
            HttpTrust::bundled().unwrap(),
            HttpLimits::new(
                NonZeroU16::new(2).unwrap(),
                Duration::from_secs(1),
                Duration::from_secs(10),
                Duration::from_secs(20),
                0,
            )
            .unwrap(),
            HttpDns::system(),
        )
        .unwrap();
        std::thread::scope(|threads| {
            let execution = threads.spawn(|| source.acquire(&content, claim));
            let staging = root.path().join("content-v1/staging");
            wait_for(|| {
                std::fs::read_dir(&staging)
                    .unwrap()
                    .any(|entry| std::fs::read(entry.unwrap().path()).unwrap().len() == 7)
            });
            block_on(async {
                if revoke {
                    assert!(
                        owner
                            .client()
                            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
                            .await
                            .unwrap()
                    );
                } else {
                    owner
                        .client()
                        .cancel_acquisition(scope.principal, scope.library, true, id)
                        .await
                        .unwrap()
                        .unwrap();
                }
            });
            let error = execution.join().unwrap().unwrap_err();
            assert!(
                matches!(
                    error,
                    HttpAcquisitionError::Source(
                        HttpError::PermissionDenied | HttpError::Cancelled
                    ) | HttpAcquisitionError::Content(
                        taviolo_runtime::content::ContentError::Denied
                            | taviolo_runtime::content::ContentError::Cancelled
                    )
                ),
                "{error:?}"
            );
        });
        assert!(
            content
                .acquisition_result(scope.principal, scope.library, id, true)
                .unwrap()
                .is_none()
        );
        source.shutdown().unwrap();
        wait_for(|| fixture.active() == 0);
        let partials = std::fs::read_dir(root.path().join("content-v1/staging"))
            .unwrap()
            .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(partials, vec![b"partial".to_vec()]);
        assert!(
            std::fs::read_dir(root.path().join("content-v1/objects"))
                .unwrap()
                .next()
                .is_none()
        );
        drop(content);
        block_on(owner.shutdown()).unwrap();
    }
}

#[test]
fn accepted_response_location_is_private_owned_and_available_once_without_consuming_body() {
    let fixture = Fixture::new(|_| Reply::Raw(response(200, "", b"owned body")));
    let network = source(&[(fixture.url(""), fixture.address)], 1);
    let address = fixture.url("/direct?owned-private-location");
    let mut read = network
        .read(
            SourceUri::from_owned(address.clone()).unwrap(),
            NonZeroU64::new(64).unwrap(),
        )
        .unwrap();
    let info = read.response();
    let copied = info;
    assert_eq!(read.response(), copied);
    assert!(!format!("{read:?} {info:?}").contains("owned-private-location"));
    let location = read.take_response_location().unwrap();
    assert_eq!(location.expose_secret(), address);
    assert_eq!(format!("{location:?}"), "SourceUri([REDACTED])");
    assert!(read.take_response_location().is_none());
    assert_eq!(read.response(), info);
    let mut body = Vec::new();
    while let Some(chunk) = read.next_chunk().unwrap() {
        assert_eq!(chunk.offset(), body.len() as u64);
        body.extend_from_slice(chunk.bytes());
    }
    let completed = read.finish().unwrap();
    assert_eq!(completed.byte_length, 10);
    assert_eq!(completed.status, info.status);
    assert_eq!(completed.redirects, 0);
    network.shutdown().unwrap();
    fixture.close();
    assert_eq!(body, b"owned body");
    assert_eq!(location.expose_secret(), address);
}

#[test]
fn redirected_feed_uses_final_retrieval_location_for_relative_enclosures_and_navigation() {
    use taviolo_runtime::adapters::sources::feeds::{FeedLimits, parse_feed};
    const FEED: &[u8] = br#"<feed xmlns="http://www.w3.org/2005/Atom"><link rel="next" href="?cursor=owned-next"/>
      <entry><id>urn:owned:redirect-feed</id><link rel="enclosure" href="media/clip.bin"/></entry></feed>"#;
    let fixture = Fixture::new(|request| {
        if request.starts_with(b"GET /start?owned-initial ") {
            Reply::Raw(response(302, "Location: /moved/bridge\r\n", b""))
        } else if request.starts_with(b"GET /moved/bridge ") {
            Reply::Raw(response(
                307,
                "Location: ../archive/feed.xml?owned-final\r\n",
                b"",
            ))
        } else if request.starts_with(b"GET /archive/feed.xml?owned-final ") {
            Reply::Raw(response(
                200,
                "Content-Type: application/atom+xml\r\n",
                FEED,
            ))
        } else if request.starts_with(b"GET /archive/media/clip.bin ") {
            Reply::Raw(response(200, "", b"owned representation bytes"))
        } else {
            Reply::Raw(response(404, "", b""))
        }
    });
    let network = source(&[(fixture.url(""), fixture.address)], 1);
    let mut read = network
        .read(
            SourceUri::from_owned(fixture.url("/start?owned-initial")).unwrap(),
            NonZeroU64::new(4096).unwrap(),
        )
        .unwrap();
    assert_eq!(read.response().redirects, 2);
    let location = read.take_response_location().unwrap();
    assert_eq!(
        location.expose_secret(),
        fixture.url("/archive/feed.xml?owned-final")
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = read.next_chunk().unwrap() {
        bytes.extend_from_slice(chunk.bytes());
    }
    assert_eq!(read.finish().unwrap().byte_length, FEED.len() as u64);
    let page = parse_feed(
        &bytes,
        location.expose_secret(),
        FeedLimits::new(4096, 1, 8, 256, 2).unwrap(),
    )
    .unwrap();
    assert_eq!(
        page.continuation().unwrap().expose_address(),
        fixture.url("/archive/feed.xml?cursor=owned-next")
    );
    let (mut entries, _) = page.into_parts();
    let uri = entries
        .remove(0)
        .into_representations()
        .remove(0)
        .into_address()
        .into_source_uri()
        .unwrap();
    assert_eq!(uri.expose_secret(), fixture.url("/archive/media/clip.bin"));
    let media = collect(&network, uri.expose_secret(), 64).unwrap();
    assert_eq!(fixture.requests().len(), 4);
    network.shutdown().unwrap();
    fixture.close();
    assert_eq!(bytes, FEED);
    assert_eq!(media, b"owned representation bytes");
}

#[test]
fn taking_response_location_does_not_complete_an_unread_body_or_remove_cancel_and_drop_ownership() {
    for finish_mode in [0, 1, 2] {
        let (_gate, held) = tokio::sync::watch::channel(false);
        let fixture = Fixture::new(move |_| Reply::Hold {
            prefix: b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nx".to_vec(),
            suffix: b"yz!".to_vec(),
            gate: held.clone(),
        });
        let network = source(&[(fixture.url(""), fixture.address)], 1);
        let address = fixture.url("/held?owned-location");
        let mut read = network
            .read(
                SourceUri::from_owned(address.clone()).unwrap(),
                NonZeroU64::new(4).unwrap(),
            )
            .unwrap();
        assert_eq!(read.response().content_length, Some(4));
        let location = read.take_response_location().unwrap();
        assert_eq!(location.expose_secret(), address);
        assert!(read.take_response_location().is_none());
        match finish_mode {
            0 => assert_eq!(read.finish(), Err(HttpError::Incomplete)),
            1 => read.cancel().unwrap(),
            _ => drop(read),
        }
        // The existing shutdown and fixture close acknowledge actual worker/socket joins.
        network.shutdown().unwrap();
        fixture.close();
        assert_eq!(location.expose_secret(), address);
    }
}

#[test]
fn response_location_tracks_the_final_owned_origin_without_changing_uri_free_response_metadata() {
    let final_fixture = Fixture::new(|_| Reply::Raw(response(200, "", b"owned final origin")));
    let final_origin = format!(
        "http://final-location.test:{}",
        final_fixture.address.port()
    );
    let expected = format!("{final_origin}/archive/feed?owned-final-origin");
    let redirect = expected.clone();
    let initial_fixture =
        Fixture::new(move |_| Reply::Raw(response(308, &format!("Location: {redirect}\r\n"), b"")));
    let initial_origin = format!(
        "http://initial-location.test:{}",
        initial_fixture.address.port()
    );
    let network = source(
        &[
            (initial_origin.clone(), initial_fixture.address),
            (final_origin, final_fixture.address),
        ],
        1,
    );
    let mut read = network
        .read(
            SourceUri::from_owned(format!("{initial_origin}/start?owned-original-origin")).unwrap(),
            NonZeroU64::new(64).unwrap(),
        )
        .unwrap();
    let before = read.response();
    let location = read.take_response_location().unwrap();
    assert_eq!(location.expose_secret(), expected);
    assert_eq!(read.response(), before);
    assert_eq!(before.redirects, 1);
    assert!(!format!("{before:?} {read:?} {location:?}").contains("location.test"));
    let mut bytes = Vec::new();
    while let Some(chunk) = read.next_chunk().unwrap() {
        bytes.extend_from_slice(chunk.bytes());
    }
    assert_eq!(read.finish().unwrap().byte_length, 18);
    assert_eq!(initial_fixture.requests().len(), 1);
    assert_eq!(final_fixture.requests().len(), 1);
    network.shutdown().unwrap();
    initial_fixture.close();
    final_fixture.close();
    assert_eq!(bytes, b"owned final origin");
}
