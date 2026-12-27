use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use taviolo_core::security::Action;
use taviolo_runtime::{
    content::{ContentError, LocalContent, PartialDisposition},
    persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionClaim, AcquisitionKey, HttpAcquisitionRequest,
            SourceUri,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
};

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn path(root: &std::path::Path) -> std::path::PathBuf {
    std::fs::read_dir(root.join("content-v1/staging"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
}
fn retire(content: &LocalContent<'_>, claim: &AcquisitionClaim) {
    let mut writer = content.begin(claim.lease).unwrap();
    writer.append(0, b"retained").unwrap();
    drop(writer);
    content
        .reconcile_partial(claim.lease, PartialDisposition::RetryAt { not_before: 0 })
        .unwrap();
}

#[test]
fn retired_stage_selection_keeps_a_newer_writer_and_cursor_history() {
    use taviolo_runtime::content::{NativeCleanupState, RetiredStageId};
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "same-job");
    let first = claim(&owner, 100).unwrap();
    let content = LocalContent::open(&owner, NonZeroU16::new(2).unwrap(), NonZeroU16::MIN).unwrap();
    retire(&content, &first);
    let listed = content.retired_partials(None, NonZeroU8::MIN).unwrap();
    assert_eq!(listed.entries.len(), 1);
    let entry = listed.entries[0];
    assert_eq!(entry.job, first.record.id);
    assert_eq!(entry.generation.get(), 1);
    assert_eq!(entry.reservation_bytes, 100);
    assert_eq!(entry.retained_reservation_bytes, 100);
    assert_eq!(entry.cleanup, NativeCleanupState::Unrequested);
    assert_eq!(
        RetiredStageId::parse(&entry.id.to_string()).unwrap(),
        entry.id
    );
    assert_eq!(listed.last_examined, Some(entry.id));
    let next = claim(&owner, 200).unwrap();
    let mut writer = content.begin(next.lease).unwrap();
    writer.append(0, b"next generation stays safe").unwrap();
    let cleaned = content.cleanup_retired_partial(entry.id).unwrap();
    assert_eq!(cleaned.lease, first.lease);
    assert_eq!(cleaned.released_reservation_bytes, 100);
    assert_eq!(
        partials(root.path()),
        vec![b"next generation stays safe".to_vec()]
    );
    assert_eq!(content.cleanup_retired_partial(entry.id).unwrap(), cleaned);
    let confirmed = content
        .retired_partials(None, NonZeroU8::MIN)
        .unwrap()
        .entries[0];
    assert_eq!(confirmed.cleanup, NativeCleanupState::Confirmed);
    assert_eq!(confirmed.retained_reservation_bytes, 0);
    assert_eq!(confirmed.reservation_bytes, 100);
    assert!(
        content
            .retired_partials(Some(entry.id), NonZeroU8::MIN)
            .unwrap()
            .entries
            .is_empty()
    );
    let asset = writer.seal().unwrap().publish().unwrap().commit().unwrap();
    content
        .verify_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (0, 1, 1, 1));
}

#[test]
fn retired_stage_cursor_is_bounded_across_generations_and_bound_to_its_root() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "generations");
    let first = claim(&owner, 100).unwrap();
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    retire(&content, &first);
    let second = claim(&owner, 200).unwrap();
    retire(&content, &second);
    let page1 = content.retired_partials(None, NonZeroU8::MIN).unwrap();
    assert_eq!(page1.entries.len(), 1);
    assert_eq!(page1.entries[0].generation.get(), 1);
    let page2 = content
        .retired_partials(page1.last_examined, NonZeroU8::MIN)
        .unwrap();
    assert_eq!(page2.entries.len(), 1);
    assert_eq!(page2.entries[0].generation.get(), 2);
    assert_ne!(page1.entries[0].id, page2.entries[0].id);
    content
        .cleanup_retired_partial(page1.entries[0].id)
        .unwrap();
    let still_next = content
        .retired_partials(page1.last_examined, NonZeroU8::MIN)
        .unwrap();
    assert_eq!(still_next.entries[0].id, page2.entries[0].id);
    let foreign = tempfile::tempdir().unwrap();
    let (_, other_owner) = setup(foreign.path());
    let other = LocalContent::open(&other_owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    assert!(matches!(
        other.retired_partials(page1.last_examined, NonZeroU8::MIN),
        Err(ContentError::NotFound)
    ));
    assert_eq!(
        other.cleanup_retired_partial(page2.entries[0].id),
        Err(ContentError::NotFound)
    );
    assert!(
        other
            .retired_partials(None, NonZeroU8::MIN)
            .unwrap()
            .entries
            .is_empty()
    );
    drop(other);
    block_on(other_owner.shutdown()).unwrap();
    assert_eq!(partials(root.path()), vec![b"retained".to_vec()]);
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (100, 2, 1, 1));
}

#[test]
fn retired_stage_ids_are_canonical_bounded_selectors_not_paths() {
    use taviolo_runtime::content::RetiredStageId;
    for value in [
        "",
        "0",
        "00000000000000000000000000000000",
        "0000000000000000000000000000000A",
        "0x000000000000000000000000000001",
        "../00000000000000000000000000001",
        "00000000000000000000000000000001\n",
        "é0000000000000000000000000000001",
    ] {
        assert_eq!(
            RetiredStageId::parse(value),
            Err(ContentError::InvalidLimits)
        );
    }
    let text = "00000000000000000000000000000001";
    assert_eq!(RetiredStageId::parse(text).unwrap().to_string(), text);
}

#[test]
fn stage_selectors_cannot_delete_active_prepared_or_completed_content() {
    use taviolo_runtime::content::RetiredStageId;
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "protected");
    let claim = claim(&owner, 100).unwrap();
    let content = LocalContent::open(&owner, NonZeroU16::new(2).unwrap(), NonZeroU16::MIN).unwrap();
    let mut writer = content.begin(claim.lease).unwrap();
    writer.append(0, b"original asset").unwrap();
    let file = path(root.path());
    let id = RetiredStageId::parse(file.file_stem().unwrap().to_str().unwrap()).unwrap();
    assert_eq!(
        content.cleanup_retired_partial(id),
        Err(ContentError::NotFound)
    );
    assert!(matches!(
        content.retired_partials(Some(id), NonZeroU8::MIN),
        Err(ContentError::NotFound)
    ));
    let sealed = writer.seal().unwrap();
    assert_eq!(
        content.cleanup_retired_partial(id),
        Err(ContentError::NotFound)
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"original asset");
    drop(sealed);
    let recovered = content.recover_prepared(None, NonZeroU8::MIN).unwrap();
    assert_eq!(recovered.completed.len(), 1);
    assert_eq!(
        content.cleanup_retired_partial(id),
        Err(ContentError::NotFound)
    );
    content
        .verify_asset(
            scope.principal,
            scope.library,
            recovered.completed[0].id,
            true,
        )
        .unwrap();
    assert!(
        content
            .retired_partials(None, NonZeroU8::MIN)
            .unwrap()
            .entries
            .is_empty()
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn selector_cleanup_reports_pending_and_preserves_reappeared_confirmed_names() {
    use taviolo_runtime::content::NativeCleanupState;
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "pending");
    let claim = claim(&owner, 100).unwrap();
    let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
    retire(&content, &claim);
    let id = content
        .retired_partials(None, NonZeroU8::MIN)
        .unwrap()
        .entries[0]
        .id;
    let file = path(root.path());
    let permissions = std::fs::metadata(&file).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&file, readonly).unwrap();
    assert_eq!(
        content.cleanup_retired_partial(id),
        Err(ContentError::Integrity)
    );
    let pending = content
        .retired_partials(None, NonZeroU8::MIN)
        .unwrap()
        .entries[0];
    assert_eq!(pending.cleanup, NativeCleanupState::Pending);
    assert_eq!(pending.retained_reservation_bytes, 100);
    assert_eq!(std::fs::read(&file).unwrap(), b"retained");
    std::fs::set_permissions(&file, permissions).unwrap();
    content.cleanup_retired_partial(id).unwrap();
    std::fs::write(&file, b"reappeared, preserve").unwrap();
    assert_eq!(
        content.cleanup_retired_partial(id),
        Err(ContentError::Integrity)
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"reappeared, preserve");
    let confirmed = content
        .retired_partials(None, NonZeroU8::MIN)
        .unwrap()
        .entries[0];
    assert_eq!(confirmed.cleanup, NativeCleanupState::Confirmed);
    assert_eq!(confirmed.retained_reservation_bytes, 0);
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (0, 1, 1, 1));
}
fn database(root: &std::path::Path, sql: &'static str) -> (i64, i64, i64, i64) {
    let authority = taviolo_runtime::persistence::StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
        let result=sqlx::query_as("SELECT retained_bytes,(SELECT count(*) FROM native_stopped_attempts),(SELECT count(*) FROM native_cleanup_intents),(SELECT count(*) FROM native_cleanup_confirmations) FROM acquisition_state WHERE id=1").fetch_one(&mut c).await.unwrap();
        c.close().await.unwrap();
        result
    })
}

#[test]
fn cleanup_requires_retirement_and_never_discards_prepared_or_completed_bytes() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "first");
    let a = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    assert_eq!(
        content.cleanup_partial(a.lease),
        Err(ContentError::NotFound)
    );
    let mut writer = content.begin(a.lease).unwrap();
    writer.append(0, b"complete").unwrap();
    assert_eq!(content.cleanup_partial(a.lease), Err(ContentError::Busy));
    let sealed = writer.seal().unwrap();
    assert_eq!(content.cleanup_partial(a.lease), Err(ContentError::Busy));
    drop(sealed);
    assert_eq!(
        content.cleanup_partial(a.lease),
        Err(ContentError::NotFound)
    );
    let recovered = content
        .recover_prepared(None, NonZeroU8::new(1).unwrap())
        .unwrap();
    assert_eq!(recovered.completed.len(), 1);
    assert_eq!(
        content.cleanup_partial(a.lease),
        Err(ContentError::NotFound)
    );
    content
        .verify_asset(
            scope.principal,
            scope.library,
            recovered.completed[0].id,
            true,
        )
        .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (0, 0, 0, 0));
}

#[test]
fn cleanup_missing_file_is_explicit_and_works_without_source_keys_or_user_grants() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "first");
    let a = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    retire(&content, &a);
    std::fs::remove_file(path(root.path())).unwrap();
    assert!(claim(&owner, 100).is_none());
    block_on(
        owner
            .client()
            .revoke_local_grant(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    drop(content);
    block_on(owner.shutdown()).unwrap();
    // Only a disposable test installation is modified.
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("fixture-key-backup"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let result = content.cleanup_partial(a.lease).unwrap();
    assert_eq!(result.released_reservation_bytes, 100);
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (0, 1, 1, 1));
}

#[test]
fn failed_removal_retains_charge_and_recovery_cursor_skips_blocked_intents() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    admit(&owner, scope, "b");
    admit(&owner, scope, "unrequested");
    let a = claim(&owner, 600).unwrap();
    let b = claim(&owner, 600).unwrap();
    let untouched = claim(&owner, 600).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    retire(&content, &a);
    let first = path(root.path());
    retire(&content, &b);
    let second = std::fs::read_dir(root.path().join("content-v1/staging"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| *p != first)
        .unwrap();
    retire(&content, &untouched);
    let original = std::fs::metadata(&second).unwrap().permissions();
    for p in [&first, &second] {
        let mut permissions = std::fs::metadata(p).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(p, permissions).unwrap();
    }
    assert_eq!(
        content.cleanup_partial(a.lease),
        Err(ContentError::Integrity)
    );
    assert_eq!(
        content.cleanup_partial(b.lease),
        Err(ContentError::Integrity)
    );
    std::fs::set_permissions(&second, original).unwrap();
    let batch = content
        .recover_cleanups(None, NonZeroU8::new(1).unwrap())
        .unwrap();
    assert_eq!(batch.last_examined, Some(a.lease));
    assert_eq!(batch.blocked.len(), 1);
    assert!(batch.cleaned.is_empty());
    let batch = content
        .recover_cleanups(batch.last_examined, NonZeroU8::new(1).unwrap())
        .unwrap();
    assert_eq!(batch.last_examined, Some(b.lease));
    assert_eq!(batch.cleaned.len(), 1);
    assert!(
        content
            .recover_cleanups(batch.last_examined, NonZeroU8::new(1).unwrap())
            .unwrap()
            .last_examined
            .is_none()
    );
    assert!(first.exists());
    assert!(!second.exists());
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (200, 3, 2, 1));
}

#[test]
fn failed_confirmation_is_recovered_after_removal_without_double_release() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    let a = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    retire(&content, &a);
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(
        database(
            root.path(),
            "CREATE TRIGGER fixture_reject_cleanup BEFORE INSERT ON native_cleanup_confirmations BEGIN SELECT RAISE(ABORT,'synthetic cleanup fault'); END;"
        ),
        (100, 1, 0, 0)
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    assert_eq!(content.cleanup_partial(a.lease), Err(ContentError::Storage));
    assert!(partials(root.path()).is_empty());
    assert!(claim(&owner, 100).is_none());
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(
        database(root.path(), "DROP TRIGGER fixture_reject_cleanup;"),
        (100, 1, 1, 0)
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let batch = content
        .recover_cleanups(None, NonZeroU8::new(1).unwrap())
        .unwrap();
    assert_eq!(batch.cleaned.len(), 1);
    assert_eq!(batch.last_examined, Some(a.lease));
    content.cleanup_partial(a.lease).unwrap();
    assert!(claim(&owner, 100).is_some());
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (0, 1, 1, 1));
}

#[test]
fn ignored_cleanup_writes_never_acknowledge_intent_or_release() {
    for intent in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner) = setup(root.path());
        admit(&owner, scope, "a");
        let a = claim(&owner, 100).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        retire(&content, &a);
        let stage = path(root.path());
        drop(content);
        block_on(owner.shutdown()).unwrap();
        database(
            root.path(),
            if intent {
                "CREATE TRIGGER fixture_ignore_cleanup BEFORE INSERT ON native_cleanup_intents BEGIN SELECT RAISE(IGNORE); END;"
            } else {
                "CREATE TRIGGER fixture_ignore_cleanup BEFORE INSERT ON native_cleanup_confirmations BEGIN SELECT RAISE(IGNORE); END;"
            },
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        assert_eq!(
            content.cleanup_partial(a.lease),
            Err(ContentError::Integrity)
        );
        assert_eq!(stage.exists(), intent);
        assert!(claim(&owner, 100).is_none());
        drop(content);
        block_on(owner.shutdown()).unwrap();
        assert_eq!(
            database(root.path(), "DROP TRIGGER fixture_ignore_cleanup;"),
            (100, 1, i64::from(!intent), 0)
        );
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        content.cleanup_partial(a.lease).unwrap();
        drop(content);
        block_on(owner.shutdown()).unwrap();
        assert_eq!(database(root.path(), ""), (0, 1, 1, 1));
    }
}

#[test]
fn confirmed_cleanup_rejects_reappearing_names_and_preserves_immutable_history() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    let a = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    retire(&content, &a);
    let original = path(root.path());
    content.cleanup_partial(a.lease).unwrap();
    std::fs::write(&original, b"unexpected returned file").unwrap();
    assert_eq!(
        content.cleanup_partial(a.lease),
        Err(ContentError::Integrity)
    );
    assert_eq!(
        std::fs::read(&original).unwrap(),
        b"unexpected returned file"
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
    let authority = taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(authority.root().join("state.sqlite3"))
            .foreign_keys(true)
            .connect()
            .await
            .unwrap();
        for sql in [
            "DELETE FROM native_cleanup_intents",
            "UPDATE native_cleanup_intents SET requested_at=0",
            "INSERT OR REPLACE INTO native_cleanup_intents SELECT * FROM native_cleanup_intents",
            "DELETE FROM native_cleanup_confirmations",
            "UPDATE native_cleanup_confirmations SET observed_at=0",
            "INSERT OR REPLACE INTO native_cleanup_confirmations SELECT * FROM native_cleanup_confirmations",
        ] {
            assert!(sqlx::raw_sql(sql).execute(&mut c).await.is_err(), "{sql}");
        }
        c.close().await.unwrap();
    });
    drop(authority);
    assert_eq!(database(root.path(), ""), (0, 1, 1, 1));
}

#[cfg(unix)]
#[test]
fn cleanup_rejects_symlinks_hardlinks_and_directories_without_touching_targets() {
    use std::os::unix::fs::symlink;
    for kind in 0..3 {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner) = setup(root.path());
        admit(&owner, scope, "a");
        let a = claim(&owner, 100).unwrap();
        let content = LocalContent::open(
            &owner,
            NonZeroU16::new(1).unwrap(),
            NonZeroU16::new(1).unwrap(),
        )
        .unwrap();
        retire(&content, &a);
        let original = path(root.path());
        std::fs::remove_file(&original).unwrap();
        let target = root.path().join("preserved");
        std::fs::write(&target, b"never modify").unwrap();
        match kind {
            0 => symlink(&target, &original).unwrap(),
            1 => std::fs::hard_link(&target, &original).unwrap(),
            _ => std::fs::create_dir(&original).unwrap(),
        }
        assert_eq!(
            content.cleanup_partial(a.lease),
            Err(ContentError::Integrity)
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"never modify");
        drop(content);
        block_on(owner.shutdown()).unwrap();
        assert_eq!(database(root.path(), ""), (100, 1, 1, 0));
    }
}

#[cfg(windows)]
#[test]
fn cleanup_waits_for_windows_handles_without_releasing_unknown_bytes() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "a");
    let a = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    retire(&content, &a);
    let original = path(root.path());
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&original)
        .unwrap();
    assert_eq!(
        content.cleanup_partial(a.lease),
        Err(ContentError::Filesystem)
    );
    assert_eq!(std::fs::read(&original).unwrap(), b"retained");
    assert!(claim(&owner, 100).is_none());
    drop(held);
    content.cleanup_partial(a.lease).unwrap();
    assert!(claim(&owner, 100).is_some());
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (0, 1, 1, 1));
}
fn setup(root: &std::path::Path) -> (ProvisionedScope, StoreOwner) {
    let scope = provision_local_scope(root, &ProvisioningKey::parse("partials").unwrap()).unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(64).unwrap()).unwrap();
    block_on(
        owner
            .client()
            .grant_local_action(scope.principal, scope.library, Action::CreateJob),
    )
    .unwrap();
    (scope, owner)
}
fn admit(owner: &StoreOwner, scope: ProvisionedScope, key: &str) {
    block_on(
        owner.client().admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse(key).unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.test/private?token=synthetic".into())
                    .unwrap(),
                100,
                3,
            )
            .unwrap(),
            NonZeroU32::new(32).unwrap(),
        ),
    )
    .unwrap();
}
fn claim(owner: &StoreOwner, bytes: u64) -> Option<AcquisitionClaim> {
    block_on(owner.client().claim_http_acquisition(
        true,
        AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), bytes).unwrap(),
        NonZeroU16::new(600).unwrap(),
    ))
    .unwrap()
}
fn partials(root: &std::path::Path) -> Vec<Vec<u8>> {
    std::fs::read_dir(root.join("content-v1/staging"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect()
}

#[test]
fn cleanup_releases_once_and_preserves_a_newer_live_attempt() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    admit(&owner, scope, "first");
    let first = claim(&owner, 100).unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    let mut writer = content.begin(first.lease).unwrap();
    writer.append(0, b"retired").unwrap();
    drop(writer);
    content
        .reconcile_partial(first.lease, PartialDisposition::RetryAt { not_before: 0 })
        .unwrap();
    assert!(claim(&owner, 100).is_none());
    let next = claim(&owner, 200).unwrap();
    let mut writer = content.begin(next.lease).unwrap();
    writer.append(0, b"new bytes").unwrap();
    let receipt = content.cleanup_partial(first.lease).unwrap();
    assert_eq!(receipt.lease, first.lease);
    assert_eq!(receipt.released_reservation_bytes, 100);
    assert_eq!(content.cleanup_partial(first.lease).unwrap(), receipt);
    assert_eq!(partials(root.path()), vec![b"new bytes".to_vec()]);
    let asset = writer.seal().unwrap().publish().unwrap().commit().unwrap();
    content
        .verify_asset(scope.principal, scope.library, asset.id, true)
        .unwrap();
    assert_eq!(content.cleanup_partial(first.lease).unwrap(), receipt);
    admit(&owner, scope, "second");
    assert!(
        claim(&owner, 100).is_some(),
        "released bytes must be available"
    );
    drop(content);
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn cleanup_rejects_another_installations_lease_and_a_replaced_root() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (sa, oa) = setup(a.path());
    let (sb, ob) = setup(b.path());
    admit(&oa, sa, "a");
    admit(&ob, sb, "b");
    let ca = claim(&oa, 100).unwrap();
    let cb = claim(&ob, 100).unwrap();
    let content = LocalContent::open(
        &oa,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    retire(&content, &ca);
    assert_eq!(
        content.cleanup_partial(cb.lease),
        Err(ContentError::StaleAttempt)
    );
    let marker = a.path().join("content-v1/identity");
    let mut bytes = std::fs::read(&marker).unwrap();
    // Ordinary writes are denied while the Windows identity handle is held.
    #[cfg(unix)]
    {
        bytes[0] ^= 1;
        std::fs::write(&marker, &bytes).unwrap();
        assert_eq!(
            content.cleanup_partial(ca.lease),
            Err(ContentError::IdentityMismatch)
        );
        bytes[0] ^= 1;
        std::fs::write(&marker, &bytes).unwrap();
    }
    #[cfg(windows)]
    {
        bytes[0] ^= 1;
        assert!(std::fs::write(&marker, &bytes).is_err());
    }
    assert_eq!(partials(a.path()), vec![b"retained".to_vec()]);
    drop(content);
    block_on(oa.shutdown()).unwrap();
    block_on(ob.shutdown()).unwrap();
    assert_eq!(database(a.path(), ""), (100, 1, 0, 0));
}

#[test]
fn released_historical_reservations_do_not_overflow_live_accounting() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner) = setup(root.path());
    let maximum = i64::MAX as u64;
    block_on(
        owner.client().admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse("maximum").unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.invalid/maximum".into()).unwrap(),
                maximum,
                3,
            )
            .unwrap(),
            NonZeroU32::new(8).unwrap(),
        ),
    )
    .unwrap();
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(1).unwrap(),
        NonZeroU16::new(1).unwrap(),
    )
    .unwrap();
    for _ in 0..2 {
        let a = claim(&owner, maximum).unwrap();
        drop(content.begin(a.lease).unwrap());
        content
            .reconcile_partial(a.lease, PartialDisposition::RetryAt { not_before: 0 })
            .unwrap();
        assert!(claim(&owner, maximum).is_none());
        assert_eq!(
            content
                .cleanup_partial(a.lease)
                .unwrap()
                .released_reservation_bytes,
            maximum
        );
    }
    drop(content);
    block_on(owner.shutdown()).unwrap();
    assert_eq!(database(root.path(), ""), (0, 2, 2, 2));
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let a = claim(&owner, maximum).unwrap();
    assert_eq!(a.record.snapshot.attempts, 3);
    block_on(owner.shutdown()).unwrap();
}
