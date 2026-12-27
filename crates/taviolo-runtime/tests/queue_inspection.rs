use sqlx::{ConnectOptions, Connection};
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use taviolo_core::{jobs::JobState, security::Action};
use taviolo_runtime::{
    content::LocalContent,
    persistence::{
        StateAuthority,
        acquisitions::{
            AcquisitionCapacity, AcquisitionError, AcquisitionId, AcquisitionKey,
            AcquisitionQueueEntry, HttpAcquisitionRequest, SourceUri,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::{RequestError, StoreOwner},
    },
};

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn scope(root: &std::path::Path, key: &str) -> ProvisionedScope {
    provision_local_scope(root, &ProvisioningKey::parse(key).unwrap()).unwrap()
}
async fn admit(owner: &StoreOwner, scope: ProvisionedScope, key: &str) -> AcquisitionId {
    owner
        .client()
        .admit_http_acquisition(
            scope.principal,
            scope.library,
            true,
            &AcquisitionKey::parse(key).unwrap(),
            HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://fixture.invalid/private-queue-input".into())
                    .unwrap(),
                256,
                3,
            )
            .unwrap(),
            NonZeroU32::new(300).unwrap(),
        )
        .await
        .unwrap()
        .record
        .id
}
async fn grant(owner: &StoreOwner, scope: ProvisionedScope) {
    owner
        .client()
        .grant_local_action(scope.principal, scope.library, Action::CreateJob)
        .await
        .unwrap();
}
fn ids(entries: &[AcquisitionQueueEntry]) -> Vec<u64> {
    entries
        .iter()
        .map(|entry| match entry {
            AcquisitionQueueEntry::Record(record) => record.id.get(),
            AcquisitionQueueEntry::Blocked(id) => id.get(),
        })
        .collect()
}

// Missing either scope predicate, cursor predicate or lookahead breaks these pages.
#[test]
fn scoped_pages_have_exact_end_and_maximum_bound_with_live_continuation() {
    let root = tempfile::tempdir().unwrap();
    let a = scope(root.path(), "queue-a");
    let b = scope(root.path(), "queue-b");
    let same_principal = ProvisionedScope {
        principal: a.principal,
        library: b.library,
    };
    let same_library = ProvisionedScope {
        principal: b.principal,
        library: a.library,
    };
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        grant(&owner, a).await;
        grant(&owner, b).await;
        grant(&owner, same_principal).await;
        grant(&owner, same_library).await;
        let client = owner.client();
        let mut expected = Vec::new();
        for n in 0..257 {
            if n == 1 {
                admit(&owner, b, "interleaved").await;
                admit(&owner, same_principal, "other-library").await;
                admit(&owner, same_library, "other-principal").await;
            }
            expected.push(admit(&owner, a, &format!("page-{n}")).await.get());
        }
        let first = client
            .list_http_acquisitions(a.principal, a.library, true, None, NonZeroU8::MAX)
            .await
            .unwrap();
        assert_eq!(ids(&first.entries), expected[..255]);
        assert_eq!(first.next_after.unwrap().get(), expected[254]);
        let second = client
            .list_http_acquisitions(
                a.principal,
                a.library,
                true,
                first.next_after,
                NonZeroU8::new(2).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ids(&second.entries), expected[255..]);
        assert_eq!(second.next_after, None);
        let last = AcquisitionId::from_u64(expected[256]).unwrap();
        let empty = client
            .list_http_acquisitions(a.principal, a.library, true, Some(last), NonZeroU8::MIN)
            .await
            .unwrap();
        assert!(empty.entries.is_empty());
        assert_eq!(empty.next_after, None);
        let added = admit(&owner, a, "later-arrival").await;
        let later = client
            .list_http_acquisitions(a.principal, a.library, true, Some(last), NonZeroU8::MIN)
            .await
            .unwrap();
        assert_eq!(ids(&later.entries), [added.get()]);
        assert_eq!(later.next_after, None);
        let other = client
            .list_http_acquisitions(b.principal, b.library, true, None, NonZeroU8::MAX)
            .await
            .unwrap();
        assert_eq!(other.entries.len(), 1);
        assert_eq!(other.next_after, None);
        for scope in [same_principal, same_library] {
            let page = client
                .list_http_acquisitions(scope.principal, scope.library, true, None, NonZeroU8::MAX)
                .await
                .unwrap();
            assert_eq!(page.entries.len(), 1);
            assert!(
                matches!(page.entries[0],AcquisitionQueueEntry::Record(record) if record.principal==scope.principal && record.library==scope.library)
            );
        }
        owner.shutdown().await.unwrap();
    });
}

// A local cursor cannot replace the current scope grant or operator permission.
#[test]
fn queue_observation_rechecks_current_permission_and_owner_lifetime() {
    let root = tempfile::tempdir().unwrap();
    let s = scope(root.path(), "queue-permission");
    let owner = StoreOwner::open(root.path(), NonZeroU16::MIN).unwrap();
    block_on(async {
        grant(&owner, s).await;
        admit(&owner, s, "visible").await;
        let client = owner.client();
        let denied = Err(RequestError::Operation(AcquisitionError::Denied));
        assert_eq!(
            client
                .list_http_acquisitions(s.principal, s.library, false, None, NonZeroU8::MIN)
                .await,
            denied
        );
        client
            .revoke_local_grant(s.principal, s.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            client
                .list_http_acquisitions(s.principal, s.library, true, None, NonZeroU8::MIN)
                .await,
            denied
        );
        grant(&owner, s).await;
        assert_eq!(
            client
                .list_http_acquisitions(s.principal, s.library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .len(),
            1
        );
        owner.shutdown().await.unwrap();
        assert!(
            client
                .list_http_acquisitions(s.principal, s.library, true, None, NonZeroU8::MIN)
                .await
                .is_err()
        );
    });
}

// Listing must not claim/retire attempts, release reservations or modify assets.
#[test]
fn metadata_observation_preserves_live_attempt_and_completed_offline_bytes() {
    let root = tempfile::tempdir().unwrap();
    let s = scope(root.path(), "queue-content");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        grant(&owner, s).await;
        let completed = admit(&owner, s, "completed").await;
        let cap = AcquisitionCapacity::new(NonZeroU16::MIN, 256).unwrap();
        let claim = owner
            .client()
            .claim_http_acquisition(true, cap, NonZeroU16::new(600).unwrap())
            .await
            .unwrap()
            .unwrap();
        let content = LocalContent::open(&owner, NonZeroU16::MIN, NonZeroU16::MIN).unwrap();
        let mut writer = content.begin(claim.lease).unwrap();
        writer.append(0, b"offline queue fixture").unwrap();
        let asset = writer.seal().unwrap().publish().unwrap().commit().unwrap();
        let running = admit(&owner, s, "running").await;
        let live = owner
            .client()
            .claim_http_acquisition(true, cap, NonZeroU16::new(600).unwrap())
            .await
            .unwrap()
            .unwrap();
        let before = owner
            .client()
            .inspect_acquisition(s.principal, s.library, true, running)
            .await
            .unwrap()
            .unwrap();
        let page = owner
            .client()
            .list_http_acquisitions(s.principal, s.library, true, None, NonZeroU8::MAX)
            .await
            .unwrap();
        assert_eq!(ids(&page.entries), [completed.get(), running.get()]);
        assert!(
            matches!(page.entries[0],AcquisitionQueueEntry::Record(r) if r.snapshot.state==JobState::Completed)
        );
        assert!(matches!(page.entries[1],AcquisitionQueueEntry::Record(r) if r==before));
        assert_eq!(
            content
                .verify_asset(s.principal, s.library, asset.id, true)
                .unwrap()
                .asset,
            asset
        );
        assert_eq!(
            owner
                .client()
                .inspect_acquisition(s.principal, s.library, true, running)
                .await
                .unwrap(),
            Some(before)
        );
        // The live reservation still prevents another claim despite ready work.
        admit(&owner, s, "ready").await;
        assert!(
            owner
                .client()
                .claim_http_acquisition(true, cap, NonZeroU16::new(600).unwrap())
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(live.lease.attempt().job.get(), u128::from(running.get()));
        drop(content);
        owner.shutdown().await.unwrap();
    });
}

// A semantically invalid metadata record is reported in place and consumes one
// page position, rather than looping forever or exposing encrypted input.
#[test]
fn damaged_metadata_pages_advance_and_end_without_source_output() {
    let root = tempfile::tempdir().unwrap();
    let s = scope(root.path(), "queue-damage");
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let (first, last) = block_on(async {
        grant(&owner, s).await;
        let first = admit(&owner, s, "damaged").await;
        let last = admit(&owner, s, "later").await;
        owner.shutdown().await.unwrap();
        (first, last)
    });
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .connect()
            .await
            .unwrap();
        // SQL permits a 16-byte zero incarnation. The existing metadata decoder
        // correctly refuses it, without weakening database or domain checks.
        // Both jobs refer to this registration; each must be reported once
        // across two bounded pages, without opening the encrypted source.
        sqlx::query("UPDATE acquisition_state SET execution_incarnation=zeroblob(16)")
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
    });
    drop(guard);
    let owner = StoreOwner::open(root.path(), NonZeroU16::MIN).unwrap();
    let page = block_on(async {
        let page = owner
            .client()
            .list_http_acquisitions(s.principal, s.library, true, None, NonZeroU8::MIN)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        page
    });
    assert_eq!(page.entries, [AcquisitionQueueEntry::Blocked(first)]);
    assert_eq!(page.next_after, Some(first));
    let owner = StoreOwner::open(root.path(), NonZeroU16::MIN).unwrap();
    block_on(async {
        let next = owner
            .client()
            .list_http_acquisitions(
                s.principal,
                s.library,
                true,
                page.next_after,
                NonZeroU8::MIN,
            )
            .await
            .unwrap();
        assert_eq!(next.entries, [AcquisitionQueueEntry::Blocked(last)]);
        assert!(!format!("{next:?}").contains("private-queue-input"));
        assert_eq!(next.next_after, None);
        owner.shutdown().await.unwrap();
    });
}
