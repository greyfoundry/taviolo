use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;
use taviolo_runtime::{
    content::LocalContent,
    persistence::{StateAuthority, acquisitions::AcquisitionCapacity},
};

#[test]
fn four_managed_media_jobs_use_native_transport_and_verify_after_source_and_store_closure() {
    managed_media(false);
}
#[test]
fn six_four_two_native_pending_drain_survives_cold_reopen_without_feed_rediscovery() {
    managed_media(true);
}
fn managed_media(drain_pending: bool) {
    let media = HttpFixture::new(|request| {
        let path = request.split(|&b| b == b' ').nth(1).unwrap();
        let index: u8 = std::str::from_utf8(path)
            .unwrap()
            .strip_prefix("/media/")
            .unwrap()
            .parse()
            .unwrap();
        assert!(index < 6);
        Reply::Raw(response(200, "", &[index; 4]))
    });
    let media_origin = format!("http://owned-managed-media.test:{}", media.address.port());
    let feed = body(&media_origin);
    let source = HttpFixture::new(move |request| {
        assert!(request.starts_with(b"GET /feed "));
        Reply::Raw(response(200, "", &feed))
    });
    let source_origin = format!("http://owned-managed-feed.test:{}", source.address.port());
    let f = Setup::new(format!("{source_origin}/feed"));
    let observed = f.observe(&source, &source_origin);
    assert_eq!(source.requests().len(), 1);
    source.close();
    block_on(f.owner.client().grant_local_action(
        f.scope.principal,
        f.scope.library,
        Action::ReadCatalogue,
    ))
    .unwrap();
    let mut jobs = std::collections::BTreeMap::new();
    block_on(async {
        let c = f.owner.client();
        for index in 0..4 {
            let admitted = c
                .admit_recurring_feed_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    observed.run.id,
                    item(&observed, index),
                    admission_limits(),
                )
                .await
                .unwrap();
            assert!(
                jobs.insert(admitted.admission.charge.job.get(), index as u8)
                    .is_none()
            );
        }
    });
    let http = media_owner(&media, &media_origin);
    let content =
        LocalContent::open(&f.owner, NonZeroU16::new(2).unwrap(), NonZeroU16::MIN).unwrap();
    let mut assets = Vec::new();
    for _ in 0..4 {
        let claim = block_on(f.owner.client().claim_http_acquisition(
            true,
            AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 16384).unwrap(),
            NonZeroU16::new(600).unwrap(),
        ))
        .unwrap()
        .unwrap();
        let index = jobs[&claim.record.id.get()];
        let asset = http.acquire(&content, claim).unwrap();
        assert_eq!(asset.byte_length, 4);
        let mut reader = content
            .open_asset(f.scope.principal, f.scope.library, asset.id, true)
            .unwrap();
        let mut actual = Vec::new();
        let mut verified = false;
        while let Some(chunk) = reader.next_chunk().unwrap() {
            actual.extend_from_slice(chunk.bytes());
            verified |= chunk.verified();
        }
        assert!(verified);
        assert_eq!(actual, vec![index; 4]);
        drop(reader);
        assert_eq!(
            content
                .verify_asset(f.scope.principal, f.scope.library, asset.id, true)
                .unwrap()
                .asset
                .sha256,
            asset.sha256
        );
        assets.push((index, asset));
    }
    assert_eq!(media.requests().len(), 4);
    http.shutdown().unwrap();
    drop(content);
    block_on(f.owner.shutdown()).unwrap();
    let guard = StateAuthority::try_acquire(f._root.path()).unwrap();
    for (index, asset) in &assets {
        let digest = asset
            .sha256
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect::<String>();
        // This fixed layout belongs only to the fresh owned test store.
        let file =
            std::fs::File::open(guard.root().join("content-v1/objects").join(digest)).unwrap();
        let mut bytes = Vec::new();
        file.take(5).read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, vec![*index; 4]);
        assert_eq!(Sha256::digest(&bytes).as_slice(), asset.sha256);
    }
    drop(guard);
    let owner = StoreOwner::open(f._root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let pending = c
            .inspect_recurring_pending(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.policy.interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 2);
        let stored = c
            .list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stored.entries.len(), 4);
        assert!(
            stored
                .entries
                .iter()
                .all(|job| matches!(job, taviolo_runtime::persistence::acquisitions::AcquisitionQueueEntry::Record(record) if record.snapshot.state == JobState::Completed))
        );
        assert_eq!(
            c.inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, observed.run.id)
                .await
                .unwrap()
                .unwrap()
                .attempts,
            1
        );
    });
    if drain_pending {
        use taviolo_runtime::{
            execution::recurring::{PendingFeedExecutionInput, PendingFeedRun},
            persistence::acquisitions::{
                IntervalSchedulePosition, PendingFeedClaimDecision, PendingFeedClaimLimits,
            },
        };
        let (claim, stored_page) = block_on(async {
            let c = owner.client();
            let mut plan = f.plan;
            plan.previous = Some(IntervalSchedulePosition {
                reference: plan.schedule,
                tick: 0,
            });
            plan.observed_at = 160;
            let run = c
                .plan_next_recurring_feed_pending_drain(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    plan,
                )
                .await
                .unwrap()
                .unwrap()
                .record;
            let PendingFeedClaimDecision::Claimed(claim) = c
                .claim_recurring_feed_pending_drain(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id,
                    PendingFeedClaimLimits {
                        max_active: NonZeroU16::MIN,
                        lease_seconds: NonZeroU16::new(600).unwrap(),
                    },
                )
                .await
                .unwrap()
            else {
                panic!("pending native claim unavailable")
            };
            let page = c
                .inspect_recurring_source_page(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    observed.page.page.reference,
                )
                .await
                .unwrap()
                .unwrap();
            (claim, page)
        });
        let mut work = PendingFeedRun::begin(
            &owner,
            PendingFeedExecutionInput {
                principal: f.scope.principal,
                library: f.scope.library,
                lease: claim.lease,
                on_failure: FeedRunFailureDisposition::Fail,
            },
        )
        .unwrap();
        assert!(work.try_finish().unwrap().is_none());
        for (index, saved) in stored_page.items.iter().enumerate().skip(4) {
            let admitted = work
                .admit(
                    RecurringSourceHttpItem {
                        cycle: claim.record.trigger.cycle.id,
                        representation: saved.representations[0],
                        request_key: AcquisitionKey::parse(&format!("owned-managed-media-{index}"))
                            .unwrap(),
                        max_bytes: 1024,
                        max_attempts: 2,
                    },
                    admission_limits(),
                )
                .unwrap();
            assert_eq!(
                admitted.admission.charge.observation.page,
                stored_page.page.reference
            );
            assert_eq!(admitted.admission.charge.ordinal.get(), (index - 3) as u32);
            assert!(
                jobs.insert(admitted.admission.charge.job.get(), index as u8)
                    .is_none()
            );
        }
        assert_eq!(
            work.try_finish().unwrap().unwrap().state,
            JobState::Completed
        );
        drop(work);
        let http = media_owner(&media, &media_origin);
        let content =
            LocalContent::open(&owner, NonZeroU16::new(2).unwrap(), NonZeroU16::MIN).unwrap();
        for _ in 0..2 {
            let claim = block_on(owner.client().claim_http_acquisition(
                true,
                AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 16384).unwrap(),
                NonZeroU16::new(600).unwrap(),
            ))
            .unwrap()
            .unwrap();
            let index = jobs[&claim.record.id.get()];
            let asset = http.acquire(&content, claim).unwrap();
            assert_eq!(asset.byte_length, 4);
            assert_eq!(
                content
                    .verify_asset(f.scope.principal, f.scope.library, asset.id, true)
                    .unwrap()
                    .asset
                    .sha256,
                asset.sha256
            );
            assets.push((index, asset));
        }
        http.shutdown().unwrap();
        drop(content);
        block_on(async {
            let c = owner.client();
            assert!(
                c.inspect_recurring_feed_run_observation(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    claim.record.id
                )
                .await
                .unwrap()
                .is_none()
            );
            assert_eq!(
                c.inspect_recurring_pending(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    observed.run.policy.interest.interest.id,
                    None,
                    NonZeroU16::new(16).unwrap()
                )
                .await
                .unwrap()
                .items
                .len(),
                0
            );
            let original = c
                .inspect_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    observed.run.id,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(original.trigger.cycle.admitted, 4);
            assert_eq!(original.attempts, 1);
            let second = c
                .inspect_recurring_feed_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    claim.record.id,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(second.trigger.cycle.admitted, 2);
            assert!(second.trigger.cycle.closed);
            assert_eq!(second.attempts, 1);
        });
    }
    assert_eq!(media.requests().len(), if drain_pending { 6 } else { 4 });
    media.close();
    block_on(owner.shutdown()).unwrap();
    let guard = StateAuthority::try_acquire(f._root.path()).unwrap();
    let mut total = 0;
    for (index, asset) in &assets {
        let digest = asset
            .sha256
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect::<String>();
        let file =
            std::fs::File::open(guard.root().join("content-v1/objects").join(digest)).unwrap();
        let mut bytes = Vec::new();
        file.take(5).read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, vec![*index; 4]);
        assert_eq!(Sha256::digest(&bytes).as_slice(), asset.sha256);
        total += bytes.len();
    }
    assert_eq!(total, if drain_pending { 24 } else { 16 });
}
fn media_owner(media: &HttpFixture, media_origin: &str) -> HttpSourceOwner {
    HttpSourceOwner::new(
        NetworkPolicy::new(
            &[media.address.port()],
            vec![PinnedOrigin::new(media_origin, &[media.address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::new(2).unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(10),
            0,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap()
}
