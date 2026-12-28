use super::*;
use std::{num::NonZeroU64, time::Duration};
use taviolo_runtime::{
    adapters::sources::feeds::{FeedIdentity, FeedLimits, PublicationState, parse_feed},
    content::LocalContent,
    execution::http::{
        HttpExecutionControl, HttpExecutionEvent, HttpExecutionLimits, HttpExecutionOutput,
        run_http,
    },
    persistence::acquisitions::AcquisitionCapacity,
    sources::http::{HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy, PinnedOrigin},
};
#[path = "../support/http_source.rs"]
#[allow(dead_code)]
mod support;
use support::{Fixture, Reply, response};

fn runtime<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
fn network(fixture: &Fixture) -> HttpSourceOwner {
    HttpSourceOwner::new(
        NetworkPolicy::new(
            &[fixture.address.port()],
            vec![PinnedOrigin::new(&fixture.url(""), &[fixture.address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::new(2).unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(5),
            Duration::from_secs(30),
            1,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap()
}

#[test]
fn owned_feed_fetch_parse_durable_six_four_two_admission_and_real_media_execution_verify_offline_without_rediscovery()
 {
    let fixture = Fixture::new(|request| {
        if request.starts_with(b"GET /start ") {
            return Reply::Raw(response(302, "Location: /archive/feed.xml\r\n", b""));
        }
        if request.starts_with(b"GET /archive/feed.xml ") {
            let entries = (1..=6).map(|i| format!("<entry><id>urn:owned:durable-feed:{i}</id><link rel=\"enclosure\" href=\"media/item-{i}\" type=\"application/octet-stream\"/></entry>")).collect::<String>();
            return Reply::Raw(response(
                200,
                "Content-Type: application/atom+xml\r\n",
                format!("<feed xmlns=\"http://www.w3.org/2005/Atom\">{entries}</feed>").as_bytes(),
            ));
        }
        for i in 1..=6 {
            if request.starts_with(format!("GET /archive/media/item-{i} ").as_bytes()) {
                return Reply::Raw(response(
                    200,
                    "",
                    format!("owned durable source media {i}").as_bytes(),
                ));
            }
        }
        Reply::Raw(response(404, "", b""))
    });
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, interest, cycle) = super::fixture(root.path());
    block_on(owner.client().grant_local_action(
        scope.principal,
        scope.library,
        Action::ReadCatalogue,
    ))
    .unwrap();
    let source = network(&fixture);
    let mut read = source
        .read(
            SourceUri::from_owned(fixture.url("/start")).unwrap(),
            NonZeroU64::new(16 * 1024).unwrap(),
        )
        .unwrap();
    let document = read.take_response_location().unwrap();
    assert_eq!(document.expose_secret(), fixture.url("/archive/feed.xml"));
    let mut bytes = Vec::new();
    while let Some(chunk) = read.next_chunk().unwrap() {
        bytes.extend_from_slice(chunk.bytes());
    }
    assert_eq!(read.finish().unwrap().byte_length, bytes.len() as u64);
    source.shutdown().unwrap();
    let parsed = parse_feed(
        &bytes,
        document.expose_secret(),
        FeedLimits::new(16 * 1024, 6, 8, 1024, 2).unwrap(),
    )
    .unwrap();
    let (entries, next) = parsed.into_parts();
    assert_eq!(entries.len(), 6);
    assert!(next.is_none());
    let mut input = RecurringSourcePageInput {
        // Exhausted describes this controlled one-document traversal; no next
        // address alone never establishes general provider completeness.
        page: RecurringPageInput {
            cycle,
            key: DiscoveryPageKey::parse("owned-feed-document").unwrap(),
            expected_previous: 0,
            observed_at: 123,
            end: DiscoveryPageEnd::Exhausted,
            items: Vec::new(),
        },
        adapter: SourceAdapterTag::parse("atom1-owned/v1").unwrap(),
        document,
        continuation: None,
        items: Vec::new(),
    };
    for entry in entries {
        let FeedIdentity::Explicit(identifier) = entry.identity() else {
            panic!("owned feed identity must resolve before any page commit");
        };
        assert_eq!(entry.publication().state(), PublicationState::Missing);
        input.page.items.push(RecurringPageItemInput {
            identifier: identifier.clone(),
            eligibility: DiscoveryEligibility::Eligible,
            published_at: None,
        });
        let publication = SourcePublicationInput {
            raw: entry.publication().raw().map(str::to_owned),
            unix_seconds: None,
        };
        let representations = entry
            .into_representations()
            .into_iter()
            .map(|r| {
                let media_type = r.media_type().map(str::to_owned);
                let declared_length = r.byte_length();
                SourceRepresentationInput {
                    source: r.into_address().into_source_uri().unwrap(),
                    media_type,
                    declared_length,
                }
            })
            .collect();
        input.items.push(SourceItemMaterialInput {
            publication,
            representations,
        });
    }
    let saved = block_on(owner.client().record_recurring_source_page(
        scope.principal,
        scope.library,
        true,
        input,
    ))
    .unwrap();
    let references = saved
        .record
        .items
        .iter()
        .map(|i| i.representations[0])
        .collect::<Vec<_>>();
    let make_intent = |cycle, i| RecurringSourceHttpItem {
        cycle,
        representation: references[i],
        request_key: AcquisitionKey::parse(&format!("owned-feed-media-{i}")).unwrap(),
        max_bytes: 1024,
        max_attempts: 2,
    };
    let mut jobs = Vec::new();
    for i in 0..4 {
        jobs.push(
            block_on(owner.client().admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                make_intent(cycle, i),
                limits(),
            ))
            .unwrap()
            .admission
            .record
            .id,
        );
    }
    block_on(
        owner
            .client()
            .close_discovery_cycle(scope.principal, scope.library, true, cycle),
    )
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let later = block_on(owner.client().open_discovery_cycle(
        scope.principal,
        scope.library,
        true,
        &DiscoveryCycleKey::parse("owned-feed-later").unwrap(),
        n(4),
    ))
    .unwrap()
    .cycle
    .id;
    block_on(bind(&owner.client(), scope, interest, later));
    for i in 4..6 {
        jobs.push(
            block_on(owner.client().admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                make_intent(later, i),
                limits(),
            ))
            .unwrap()
            .admission
            .record
            .id,
        );
    }
    assert!(
        block_on(owner.client().inspect_recurring_discovery_page_head(
            scope.principal,
            scope.library,
            true,
            later
        ))
        .unwrap()
        .is_none()
    );
    assert_eq!(fixture.requests().len(), 2); // one traversal, including its redirect
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap();
    let source = network(&fixture);
    let control = HttpExecutionControl::new();
    struct Stop<'a>(&'a HttpExecutionControl);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.stop();
        }
    }
    let (output, mut events) = HttpExecutionOutput::channel(NonZeroU16::new(4).unwrap()).unwrap();
    let execution_limits = HttpExecutionLimits::new(
        NonZeroU16::new(2).unwrap(),
        AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 2048).unwrap(),
        NonZeroU16::new(8).unwrap(),
        NonZeroU8::new(8).unwrap(),
        Duration::from_secs(1),
    )
    .unwrap();
    let (report, assets) = std::thread::scope(|threads| {
        let _stop = Stop(&control);
        let execution =
            threads.spawn(|| run_http(&content, source, execution_limits, &control, output, true));
        let mut assets = Vec::new();
        while assets.len() < 6 {
            if let HttpExecutionEvent::Finished { lease, result } = runtime(async {
                tokio::time::timeout(Duration::from_secs(10), events.recv()).await
            })
            .unwrap()
            .unwrap()
            {
                let job = taviolo_runtime::persistence::acquisitions::AcquisitionId::from_u64(
                    lease.attempt().job.get() as u64,
                )
                .unwrap();
                let index = jobs.iter().position(|v| *v == job).unwrap();
                assert!(
                    !assets.iter().any(|(old, _)| *old == index),
                    "duplicate completion"
                );
                assets.push((index, result.unwrap()));
            }
        }
        control.stop();
        (execution.join().unwrap(), assets)
    });
    assert_eq!(report.fault, None);
    assert_eq!(report.claimed, 6);
    assert_eq!(report.stored, 6);
    assert_eq!(report.failed, 0);
    assert!(report.uncertain.is_empty());
    assert!(report.undelivered.is_empty());
    let requests = fixture.requests();
    assert_eq!(requests.len(), 8);
    assert_eq!(
        requests
            .iter()
            .filter(|v| v.starts_with(b"GET /archive/feed.xml "))
            .count(),
        1
    );
    fixture.close(); // all sources stopped, execution joined, before byte verification
    drop(content);
    block_on(owner.shutdown()).unwrap();
    for (index, asset) in assets {
        let digest = asset
            .sha256
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect::<String>();
        let actual = std::fs::read(root.path().join("content-v1/objects").join(digest)).unwrap();
        assert_eq!(
            actual,
            format!("owned durable source media {}", index + 1).as_bytes()
        );
        assert_eq!(actual.len() as u64, asset.byte_length);
    }
}
