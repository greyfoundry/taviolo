use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use taviolo_core::{jobs::JobState, security::Action};
use taviolo_runtime::content::{LocalContent, PartialDisposition};
use taviolo_runtime::persistence::store::RequestError;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionCapacity, AcquisitionError, AcquisitionKey, HttpAcquisitionRequest,
        HttpClaimWindow, SelectionPressure, SourceHost, SourceUri,
    },
    local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
    store::StoreOwner,
};

fn fixture(root: &std::path::Path, sql: &'static str) -> (i64, i64, i64) {
    let guard = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
        let counts=sqlx::query_as("SELECT active_attempts,reserved_bytes,retained_bytes FROM acquisition_state WHERE id=1").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        counts
    })
}
fn host(source: &str) -> SourceHost {
    SourceHost::from_source(&SourceUri::from_owned(source.into()).unwrap()).unwrap()
}

#[test]
fn piped_source_input_is_one_bounded_complete_utf8_line() {
    for ending in ["", "\n", "\r\n"] {
        let source =
            SourceUri::from_reader(format!("https://fixture.test/a{ending}").as_bytes()).unwrap();
        assert_eq!(source.expose_secret(), "https://fixture.test/a");
    }
    let prefix = "https://fixture.test/";
    let exact = format!("{prefix}{}\r\n", "x".repeat(8192 - prefix.len()));
    assert_eq!(
        SourceUri::from_reader(exact.as_bytes())
            .unwrap()
            .expose_secret()
            .len(),
        8192
    );
    for bad in [
        b"https://fixture.test/a\nhttps://fixture.test/b".to_vec(),
        b"https://fixture.test/\xff".to_vec(),
        b" https://fixture.test/".to_vec(),
        b"https://fixture.test/\r".to_vec(),
        vec![b'x'; 8195],
    ] {
        assert!(SourceUri::from_reader(bad.as_slice()).is_err());
    }
    struct Broken(bool);
    impl std::io::Read for Broken {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if self.0 {
                return Err(std::io::Error::other("private source input detail"));
            }
            self.0 = true;
            let value = b"https://fixture.test/a";
            buffer[..value.len()].copy_from_slice(value);
            Ok(value.len())
        }
    }
    assert_eq!(
        SourceUri::from_reader(Broken(false)).unwrap_err(),
        AcquisitionError::InvalidSource
    );
}

#[test]
fn target_window_never_claims_an_older_unrelated_job() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let mut ids = Vec::new();
    for index in 0..3 {
        ids.push(
            block_on(
                owner.client().admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    &AcquisitionKey::parse(&format!("target-{index}")).unwrap(),
                    HttpAcquisitionRequest::new(
                        SourceUri::from_owned(format!("https://target.test/{index}")).unwrap(),
                        100,
                        3,
                    )
                    .unwrap(),
                    NonZeroU32::new(8).unwrap(),
                ),
            )
            .unwrap()
            .record
            .id,
        );
    }
    let chosen = block_on(
        owner
            .client()
            .select_http_acquisition(true, limited(2, 200, None).only_job(ids[2])),
    )
    .unwrap();
    assert_eq!(chosen.examined, 1);
    assert_eq!(chosen.claim.unwrap().record.id, ids[2]);
    for id in &ids[..2] {
        assert_eq!(
            block_on(
                owner
                    .client()
                    .inspect_acquisition(scope.principal, scope.library, true, *id)
            )
            .unwrap()
            .unwrap()
            .snapshot
            .attempts,
            0
        );
    }
    let again = block_on(
        owner
            .client()
            .select_http_acquisition(true, limited(2, 200, None).only_job(ids[2])),
    )
    .unwrap();
    assert!(again.claim.is_none());
    assert!(again.exhausted);
    block_on(owner.shutdown()).unwrap();
}
fn limited(
    slots: u16,
    bytes: u64,
    cursor: Option<taviolo_runtime::persistence::acquisitions::AcquisitionScanCursor>,
) -> HttpClaimWindow {
    HttpClaimWindow::new(
        AcquisitionCapacity::new(NonZeroU16::new(slots).unwrap(), bytes).unwrap(),
        NonZeroU16::new(600).unwrap(),
        cursor,
        NonZeroU8::new(8).unwrap(),
        vec![],
    )
    .unwrap()
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
fn setup(root: &std::path::Path) -> (ProvisionedScope, StoreOwner) {
    let scope = provision_local_scope(root, &ProvisioningKey::parse("selection").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(32).unwrap()).unwrap();
    block_on(
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    (scope, owner)
}
fn admit(
    owner: &StoreOwner,
    scope: ProvisionedScope,
    key: &str,
    source: &str,
    bytes: u64,
) -> taviolo_runtime::persistence::acquisitions::AcquisitionRecord {
    block_on(
        owner.client().admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse(key).unwrap(),
            HttpAcquisitionRequest::new(SourceUri::from_owned(source.into()).unwrap(), bytes, 3)
                .unwrap(),
            NonZeroU32::new(100000).unwrap(),
        ),
    )
    .unwrap()
    .record
}
fn window(
    hosts: Vec<SourceHost>,
    cursor: Option<taviolo_runtime::persistence::acquisitions::AcquisitionScanCursor>,
    limit: u8,
) -> HttpClaimWindow {
    HttpClaimWindow::new(
        AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
        NonZeroU16::new(600).unwrap(),
        cursor,
        NonZeroU8::new(limit).unwrap(),
        hosts,
    )
    .unwrap()
}
#[test]
fn constrained_host_is_skipped_without_consuming_its_attempt_or_bytes() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let a = admit(
        &owner,
        scope,
        "a",
        "https://BUSY.test./private?token=synthetic",
        100,
    );
    let expected = a.snapshot;
    let b = admit(&owner, scope, "b", "https://useful.test/next", 100);
    let host = SourceHost::from_source(
        &SourceUri::from_owned("http://busy.test:8080/other".into()).unwrap(),
    )
    .unwrap();
    let result = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![host], None, 8)),
    )
    .unwrap();
    assert_eq!(result.examined, 2);
    assert_eq!(result.deferred_hosts, 1);
    assert!(result.blocked.is_empty());
    assert_eq!(result.claim.unwrap().record.id, b.id);
    let a = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        a.id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(a.snapshot, expected);
    assert_eq!(a.snapshot.attempts, 0);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn original_host_groups_are_bounded_canonical_and_redacted() {
    let first = host("https://SYNTHETIC-HOST.test./secret?token=synthetic");
    assert_eq!(
        first,
        host("http://user:synthetic@synthetic-host.test:8080/other")
    );
    assert_ne!(first, host("https://another.test/"));
    assert_eq!(
        host("https://[::ffff:127.0.0.1]:123/"),
        host("http://127.0.0.1/")
    );
    assert_eq!(
        host("https://bücher.test/"),
        host("http://xn--bcher-kva.test/")
    );
    assert_eq!(format!("{first:?}"), "SourceHost([REDACTED])");
    assert!(
        HttpClaimWindow::new(
            AcquisitionCapacity::new(NonZeroU16::new(1).unwrap(), 100).unwrap(),
            NonZeroU16::new(1).unwrap(),
            None,
            NonZeroU8::new(1).unwrap(),
            vec![first; 257]
        )
        .is_err()
    );
}

#[test]
fn bounded_windows_advance_past_hosts_and_do_not_hoard_claims() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let busy = host("https://busy.test/");
    for key in ["a", "b", "c"] {
        admit(&owner, scope, key, "https://busy.test/private", 100);
    }
    let useful = admit(&owner, scope, "d", "https://useful.test/private", 100);
    let first = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![busy.clone()], None, 2)),
    )
    .unwrap();
    assert_eq!(first.examined, 2);
    assert_eq!(first.deferred_hosts, 2);
    assert!(first.claim.is_none());
    assert!(!first.exhausted);
    let second = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![busy], first.next_cursor, 2)),
    )
    .unwrap();
    assert_eq!(second.examined, 2);
    assert_eq!(second.deferred_hosts, 1);
    assert_eq!(second.claim.unwrap().record.id, useful.id);
    let last = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![], second.next_cursor, 2)),
    )
    .unwrap();
    assert!(last.exhausted);
    assert!(last.next_cursor.is_none());
    assert_eq!(last.examined, 0);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), ""), (1, 100, 0));
}

#[test]
fn new_arrivals_with_earlier_deadlines_cannot_extend_a_saved_sweep() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    for key in ["a", "b", "c"] {
        admit(&owner, scope, key, "https://busy.test/private", 100);
    }
    block_on(owner.shutdown()).unwrap();
    fixture(
        root.path(),
        "UPDATE acquisition_jobs SET not_before=CASE request_key WHEN 'a' THEN 0 WHEN 'b' THEN 10 ELSE 20 END;",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let busy = host("https://busy.test/");
    let first = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![busy.clone()], None, 1)),
    )
    .unwrap();
    let mut cursor = first.next_cursor;
    let fresh = admit(&owner, scope, "fresh", "https://new.test/", 100);
    block_on(owner.shutdown()).unwrap();
    fixture(
        root.path(),
        "UPDATE acquisition_jobs SET not_before=5 WHERE request_key='fresh';",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let mut examined = 0;
    for _ in 0..3 {
        let step = block_on(
            owner
                .client()
                .select_http_acquisition(true, window(vec![busy.clone()], cursor, 1)),
        )
        .unwrap();
        assert!(step.claim.is_none(), "new jobs wait for the next sweep");
        examined += step.examined;
        cursor = step.next_cursor;
        if step.exhausted {
            break;
        }
    }
    assert!(cursor.is_none());
    assert_eq!(examined, 2);
    let next = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![busy], None, 8)),
    )
    .unwrap();
    assert_eq!(next.claim.unwrap().record.id, fresh.id);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn one_corrupt_payload_does_not_block_a_later_valid_request() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let a = admit(&owner, scope, "a", "https://corrupt.test/", 100);
    let b = admit(&owner, scope, "b", "https://useful.test/", 100);
    block_on(owner.shutdown()).unwrap();
    fixture(
        root.path(),
        "DELETE FROM acquisition_inputs WHERE job_id=1; INSERT INTO acquisition_inputs VALUES(1,zeroblob(41));",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let first = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![], None, 1)),
    )
    .unwrap();
    assert_eq!(first.blocked.len(), 1);
    assert_eq!(first.blocked[0].job, a.id);
    assert_eq!(first.blocked[0].error, AcquisitionError::Integrity);
    assert!(first.claim.is_none());
    let next = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![], first.next_cursor, 1)),
    )
    .unwrap();
    assert_eq!(next.claim.unwrap().record.id, b.id);
    let original = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        a.id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(original.snapshot, a.snapshot);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), ""), (1, 100, 0));
}

#[test]
fn retained_bytes_and_slot_pressure_prevent_new_claims_with_observable_reasons() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a", "https://a.test/", 100);
    admit(&owner, scope, "b", "https://b.test/", 100);
    let a = block_on(
        owner
            .client()
            .select_http_acquisition(true, limited(1, 100, None)),
    )
    .unwrap()
    .claim
    .unwrap();
    let slots = block_on(
        owner
            .client()
            .select_http_acquisition(true, limited(1, 200, None)),
    )
    .unwrap();
    assert_eq!(slots.pressure, SelectionPressure::Slots);
    assert_eq!(slots.examined, 0);
    assert!(slots.claim.is_none());
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    drop(content.begin(a.lease).unwrap());
    content
        .reconcile_partial(a.lease, PartialDisposition::Fail)
        .unwrap();
    let bytes = block_on(
        owner
            .client()
            .select_http_acquisition(true, limited(1, 100, None)),
    )
    .unwrap();
    assert_eq!(bytes.pressure, SelectionPressure::Bytes);
    assert_eq!(bytes.examined, 0);
    assert!(bytes.claim.is_none());
    admit(&owner, scope, "small", "https://small.test/", 50);
    let fit = block_on(
        owner
            .client()
            .select_http_acquisition(true, limited(1, 150, None)),
    )
    .unwrap();
    assert_eq!(fit.deferred_bytes, 1);
    assert_eq!(fit.claim.unwrap().record.max_bytes, 50);
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), ""), (1, 50, 100));
}

#[test]
fn competing_selections_commit_each_generation_once_and_obey_global_slots() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    for n in 0..8 {
        admit(&owner, scope, &format!("job{n}"), "https://same.test/", 100);
    }
    block_on(async {
        let clients: Vec<_> = (0..8).map(|_| owner.client()).collect();
        let values = futures_util::future::join_all(
            clients
                .iter()
                .map(|c| c.select_http_acquisition(true, window(vec![], None, 8))),
        )
        .await;
        let mut ids = Vec::new();
        let mut limited = 0;
        for value in values {
            let value = value.unwrap();
            if let Some(claim) = value.claim {
                assert_eq!(claim.record.snapshot.attempts, 1);
                ids.push(claim.record.id.get());
            } else {
                assert_eq!(value.pressure, SelectionPressure::Slots);
                limited += 1;
            }
        }
        assert_eq!(limited, 4);
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 4);
    });
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), ""), (4, 400, 0));
}

#[test]
fn ignored_or_failed_attempt_insert_rolls_back_the_selected_job() {
    for ignore in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner) = setup(root.path());
        let a = admit(&owner, scope, "a", "https://a.test/", 100);
        block_on(owner.shutdown()).unwrap();
        fixture(
            root.path(),
            if ignore {
                "CREATE TRIGGER fixture_reject_selection BEFORE INSERT ON acquisition_attempts BEGIN SELECT RAISE(IGNORE); END;"
            } else {
                "CREATE TRIGGER fixture_reject_selection BEFORE INSERT ON acquisition_attempts BEGIN SELECT RAISE(ABORT,'synthetic selection fault'); END;"
            },
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let result = block_on(
            owner
                .client()
                .select_http_acquisition(true, window(vec![], None, 8)),
        );
        assert!(matches!(
            result,
            Err(RequestError::Operation(
                AcquisitionError::Integrity | AcquisitionError::Storage
            ))
        ));
        assert_eq!(
            block_on(owner.client().inspect_acquisition(
                scope.principal,
                scope.library,
                true,
                a.id
            ))
            .unwrap()
            .unwrap()
            .snapshot,
            a.snapshot
        );
        block_on(owner.shutdown()).unwrap();
        assert_eq!(
            fixture(root.path(), "DROP TRIGGER fixture_reject_selection;"),
            (0, 0, 0)
        );
    }
}

#[test]
fn unavailable_master_key_is_an_error_and_does_not_skip_the_queue() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a", "https://a.test/", 100);
    block_on(owner.shutdown()).unwrap();
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("fixture-key-backup"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    assert!(matches!(
        block_on(
            owner
                .client()
                .select_http_acquisition(true, window(vec![], None, 8))
        ),
        Err(RequestError::Operation(AcquisitionError::KeyUnavailable))
    ));
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), ""), (0, 0, 0));
}

#[test]
fn empty_and_denied_selection_never_initializes_source_material() {
    let root = tempfile::tempdir().unwrap();
    let (_, owner) = setup(root.path());
    assert!(matches!(
        block_on(
            owner
                .client()
                .select_http_acquisition(false, window(vec![], None, 8))
        ),
        Err(RequestError::Operation(AcquisitionError::Denied))
    ));
    let empty = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![], None, 8)),
    )
    .unwrap();
    assert!(empty.exhausted);
    assert!(empty.next_cursor.is_none());
    assert_eq!(empty.examined, 0);
    assert!(!root.path().join("acquisition.key").exists());
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn fifty_thousand_corrupt_due_rows_produce_only_bounded_admission_output() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "valid", "https://valid.test/", 100);
    block_on(owner.shutdown()).unwrap();
    // Synthetic scheduling/database pressure, not a capacity or crypto benchmark.
    fixture(
        root.path(),
        "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<50000) INSERT INTO acquisition_jobs(principal_id,library_id,request_key,max_bytes,max_attempts,attempts,phase,not_before,cancel_requested,created_at) SELECT 1,1,'fixture.'||x,100,1,0,0,0,0,0 FROM n;",
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let mut cursor = None;
    for _ in 0..2 {
        let batch = block_on(
            owner
                .client()
                .select_http_acquisition(true, window(vec![], cursor, 255)),
        )
        .unwrap();
        assert_eq!(batch.examined, 255);
        assert_eq!(batch.blocked.len(), 255);
        assert!(batch.claim.is_none());
        assert!(!batch.exhausted);
        assert_ne!(batch.next_cursor, cursor);
        cursor = batch.next_cursor;
    }
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), ""), (0, 0, 0));
}

#[test]
fn cancelled_and_revoked_candidates_advance_without_reserving_work() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let a = admit(&owner, scope, "a", "https://a.test/", 100);
    let b = admit(&owner, scope, "b", "https://b.test/", 100);
    block_on(
        owner
            .client()
            .cancel_acquisition(scope.principal, scope.library, true, a.id),
    )
    .unwrap();
    block_on(
        owner
            .client()
            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    let batch = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![], None, 8)),
    )
    .unwrap();
    assert!(batch.claim.is_none());
    assert!(batch.exhausted);
    assert_eq!(batch.examined, 1);
    assert_eq!(batch.blocked[0].job, b.id);
    assert_eq!(batch.blocked[0].error, AcquisitionError::Denied);
    block_on(
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    assert_eq!(
        block_on(
            owner
                .client()
                .inspect_acquisition(scope.principal, scope.library, true, a.id)
        )
        .unwrap()
        .unwrap()
        .snapshot
        .state,
        JobState::Cancelled
    );
    let next = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![], None, 8)),
    )
    .unwrap();
    assert_eq!(next.claim.unwrap().record.id, b.id);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), ""), (1, 100, 0));
}

#[test]
fn selection_cursor_from_another_installation_is_rejected_before_claiming() {
    let a = tempfile::tempdir().unwrap();
    let (scope, oa) = setup(a.path());
    admit(&oa, scope, "a", "https://busy.test/", 100);
    let old = block_on(
        oa.client()
            .select_http_acquisition(true, window(vec![host("https://busy.test/")], None, 1)),
    )
    .unwrap();
    assert!(old.next_cursor.is_some());
    let b = tempfile::tempdir().unwrap();
    let (scope, ob) = setup(b.path());
    let original = admit(&ob, scope, "b", "https://b.test/", 100);
    assert!(matches!(
        block_on(
            ob.client()
                .select_http_acquisition(true, window(vec![], old.next_cursor, 8))
        ),
        Err(RequestError::Operation(AcquisitionError::Conflict))
    ));
    assert_eq!(
        block_on(ob.client().inspect_acquisition(
            scope.principal,
            scope.library,
            true,
            original.id
        ))
        .unwrap()
        .unwrap()
        .snapshot,
        original.snapshot
    );
    block_on(oa.shutdown()).unwrap();
    block_on(ob.shutdown()).unwrap();
    assert_eq!(fixture(b.path(), ""), (0, 0, 0));
}

#[test]
#[ignore = "owned selected-claim IPC fixture invoked by process recovery test"]
fn selected_claim_child() {
    let root = std::env::var_os("TAVIOLO_SELECTION_TEST_ROOT").unwrap();
    let root = std::path::Path::new(&root);
    let (scope, owner) = setup(root);
    admit(&owner, scope, "a", "https://fixture.invalid/selected", 100);
    let selected = block_on(
        owner
            .client()
            .select_http_acquisition(true, window(vec![], None, 8)),
    )
    .unwrap();
    assert!(selected.claim.is_some());
    std::fs::write(root.join("selection-checkpoint"), b"committed").unwrap();
    loop {
        std::thread::park();
    }
}

#[test]
fn process_kill_retains_selected_claim_until_explicit_native_recovery() {
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};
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
                "selected_claim_child",
                "--nocapture",
            ])
            .env("TAVIOLO_SELECTION_TEST_ROOT", root.path())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while std::fs::read(root.path().join("selection-checkpoint"))
        .ok()
        .as_deref()
        != Some(b"committed".as_slice())
    {
        assert!(Instant::now() < deadline, "selection checkpoint deadline");
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "selection child exited early"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read(root.path().join("selection-checkpoint")).unwrap(),
        b"committed"
    );
    child.0.kill().unwrap();
    assert!(
        child
            .0
            .wait_timeout(Duration::from_secs(30))
            .unwrap()
            .is_some()
    );
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("fixture-key-backup"),
    )
    .unwrap();
    let scope =
        provision_local_scope(root.path(), &ProvisioningKey::parse("selection").unwrap()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let id = taviolo_runtime::persistence::acquisitions::AcquisitionId::from_u64(1).unwrap();
    let record = block_on(owner.client().inspect_acquisition(
        scope.principal,
        scope.library,
        true,
        id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(record.snapshot.state, JobState::Running);
    assert_eq!(record.snapshot.attempts, 1);
    let blocked = block_on(
        owner
            .client()
            .select_http_acquisition(true, limited(1, 100, None)),
    )
    .unwrap();
    assert_eq!(blocked.pressure, SelectionPressure::Slots);
    assert!(blocked.claim.is_none());
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let recovered = content
        .recover_partials(None, NonZeroU8::new(1).unwrap(), PartialDisposition::Fail)
        .unwrap();
    assert_eq!(recovered.reconciled.len(), 1);
    assert_eq!(
        recovered.reconciled[0].record.snapshot.state,
        JobState::Failed
    );
    assert_eq!(recovered.reconciled[0].retained_reservation_bytes, 0);
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(fixture(root.path(), ""), (0, 0, 0));
}
