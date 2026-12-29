use super::*;
use std::{num::NonZeroU64, time::Duration};
use taviolo_runtime::{
    content::{LocalContent, StoredAsset},
    execution::http::{
        HttpExecutionControl, HttpExecutionEvent, HttpExecutionLimits, HttpExecutionOutput,
        run_http,
    },
    persistence::{
        StateAuthority,
        acquisitions::{
            AcquisitionCapacity, AcquisitionId, IntervalPolicy, IntervalScheduleKey,
            IntervalSchedulePosition,
        },
    },
    sources::http::{HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy, PinnedOrigin},
};
#[path = "../support/http_source.rs"]
#[expect(
    dead_code,
    reason = "Other owned protocol fixtures are exercised by their own targets."
)]
mod http_source;
use http_source::{Fixture, Reply, response};

fn runtime<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
fn network(fixtures: &[&Fixture]) -> HttpSourceOwner {
    let ports = fixtures
        .iter()
        .map(|f| f.address.port())
        .collect::<Vec<_>>();
    let pins = fixtures
        .iter()
        .map(|f| PinnedOrigin::new(&f.url(""), &[f.address.ip()]).unwrap())
        .collect();
    HttpSourceOwner::new(
        NetworkPolicy::new(&ports, pins).unwrap(),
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
fn execute(
    owner: &StoreOwner,
    fixtures: &[&Fixture],
    jobs: &[AcquisitionId],
) -> Vec<(AcquisitionId, StoredAsset)> {
    let content = LocalContent::open(
        owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap();
    let source = network(fixtures);
    let control = HttpExecutionControl::new();
    struct Stop<'a>(&'a HttpExecutionControl);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.stop();
        }
    }
    let (output, mut events) = HttpExecutionOutput::channel(NonZeroU16::new(16).unwrap()).unwrap();
    let limits = HttpExecutionLimits::new(
        NonZeroU16::new(2).unwrap(),
        AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 256).unwrap(),
        NonZeroU16::new(8).unwrap(),
        NonZeroU8::new(16).unwrap(),
        Duration::from_secs(1),
    )
    .unwrap();
    let (report, assets) = std::thread::scope(|threads| {
        let _stop = Stop(&control);
        let task = threads.spawn(|| run_http(&content, source, limits, &control, output, true));
        let mut assets = Vec::new();
        while assets.len() < jobs.len() {
            let event = runtime(async {
                tokio::time::timeout(Duration::from_secs(10), events.recv()).await
            })
            .unwrap()
            .unwrap();
            match event {
                HttpExecutionEvent::Finished { lease, result } => {
                    let job = AcquisitionId::from_u64(lease.attempt().job.get() as u64).unwrap();
                    assert!(
                        jobs.contains(&job) && !assets.iter().any(|(prior, _)| *prior == job),
                        "unexpected or duplicate original completion"
                    );
                    assets.push((job, result.unwrap()));
                }
                HttpExecutionEvent::Pressure(_) => {}
                other => panic!("owned original HTTP admission did not complete: {other:?}"),
            }
        }
        control.stop();
        (task.join().unwrap(), assets)
    });
    assert_eq!(report.fault, None);
    assert_eq!(report.claimed, jobs.len() as u64);
    assert_eq!(report.stored, jobs.len() as u64);
    assert_eq!(report.failed, 0);
    assert!(report.uncertain.is_empty() && report.undelivered.is_empty());
    drop(content);
    assets
}
fn offline(root: &std::path::Path, assets: &[(usize, StoredAsset)]) {
    let authority = StateAuthority::try_acquire(root).unwrap();
    for (index, asset) in assets {
        let digest = asset
            .sha256
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect::<String>();
        let actual =
            std::fs::read(authority.root().join("content-v1/objects").join(digest)).unwrap();
        assert_eq!(
            actual,
            format!("owned OPDS original {}", index + 1).as_bytes()
        );
        assert_eq!(actual.len() as u64, asset.byte_length);
    }
}

#[test]
fn owned_opds_originals_execute_four_then_cold_anchored_two_without_catalog_rediscovery_and_verify_offline()
 {
    let mut media = (1..=6)
        .map(|i| {
            Some(Fixture::new(move |request| {
                assert!(
                    request.starts_with(b"GET /original "),
                    "only explicitly selected original may be requested"
                );
                Reply::Raw(response(
                    200,
                    "",
                    format!("owned OPDS original {i}").as_bytes(),
                ))
            }))
        })
        .collect::<Vec<_>>();
    let urls = media
        .iter()
        .map(|f| f.as_ref().unwrap().url("/original"))
        .collect::<Vec<_>>();
    let mut body: serde_json::Value = serde_json::from_slice(&catalog_bytes()).unwrap();
    for (index, url) in urls.iter().enumerate() {
        body["publications"][index]["links"] = serde_json::json!([{"href":url,"rel":"http://opds-spec.org/acquisition/open-access","type":"application/octet-stream","size":999999}]);
    }
    let supplied = serde_json::to_vec(&body).unwrap();
    let bytes = supplied.clone();
    let document_source = Fixture::new(move |request| {
        if request.starts_with(b"GET /start ") {
            return Reply::Raw(response(302, "Location: /actual/catalog.json\r\n", b""));
        }
        assert!(request.starts_with(b"GET /actual/catalog.json "));
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            &bytes,
        ))
    });
    // Real normal SDK transport is positively stopped before supplied custody.
    // Its external receipt is not relabelled as a native managed OPDS run.
    let source = network(&[&document_source]);
    let mut read = source
        .read(
            SourceUri::from_owned(document_source.url("/start")).unwrap(),
            NonZeroU64::new(4194304).unwrap(),
        )
        .unwrap();
    let base = read.take_response_location().unwrap();
    assert_eq!(
        base.expose_secret(),
        document_source.url("/actual/catalog.json")
    );
    let mut original = Vec::new();
    while let Some(chunk) = read.next_chunk().unwrap() {
        original.extend_from_slice(chunk.bytes());
    }
    assert_eq!(read.finish().unwrap().byte_length, original.len() as u64);
    source.shutdown().unwrap();
    assert_eq!(original, supplied);
    let setup = Setup::with_inputs(
        original,
        document_source.url("/start"),
        base.expose_secret().to_owned(),
    );
    let scope = setup.scope;
    assert_eq!(document_source.requests().len(), 2);
    document_source.close();
    let (schedule, first, record, jobs) = block_on(async {
        let c = setup.owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::ReadCatalogue)
            .await
            .unwrap();
        let schedule = c
            .revise_interval_schedule(
                scope.principal,
                scope.library,
                true,
                &IntervalScheduleKey::parse("owned-opds-anchored").unwrap(),
                0,
                IntervalPolicy::new(100, n(60), IntervalCatchUp::All, n(4)).unwrap(),
            )
            .await
            .unwrap()
            .schedule
            .reference;
        let first = c
            .plan_next_interval_cycle(scope.principal, scope.library, true, schedule, None, 100)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.occurrence.scheduled_for, 100);
        bind(&c, scope, setup.interest, first.cycle.id, 1).await;
        let record = c
            .project_supplied_opds2_catalog(
                scope.principal,
                scope.library,
                true,
                Opds2ProjectionInput {
                    cycle: first.cycle.id,
                    catalog: setup.catalog,
                    eligibility: vec![DiscoveryEligibility::Eligible; 6],
                },
            )
            .await
            .unwrap()
            .record;
        assert_eq!(record.page.observations.len(), 6);
        let mut jobs = Vec::new();
        for (i, item) in record.items.iter().enumerate().take(4) {
            let receipt = c
                .admit_recurring_opds2_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    capture(
                        first.cycle.id,
                        item.representations[0],
                        &format!("owned-opds-media-{}", i + 1),
                    ),
                    limits(),
                )
                .await
                .unwrap();
            assert_eq!(receipt.admission.charge.ordinal.get(), (i + 1) as u32);
            jobs.push(receipt.admission.record.id);
        }
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(
                    first.cycle.id,
                    record.items[4].representations[0],
                    "owned-opds-no-first-fifth"
                ),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleBudgetExhausted)
        );
        (schedule, first, record, jobs)
    });
    let active = media
        .iter()
        .map(|f| f.as_ref().unwrap())
        .collect::<Vec<_>>();
    let first_assets = execute(&setup.owner, &active, &jobs)
        .into_iter()
        .map(|(job, asset)| (jobs.iter().position(|v| *v == job).unwrap(), asset))
        .collect::<Vec<_>>();
    drop(active);
    for fixture in media.iter_mut().take(4) {
        let fixture = fixture.take().unwrap();
        assert_eq!(fixture.requests().len(), 1);
        fixture.close();
    }
    assert!(
        media[4].as_ref().unwrap().requests().is_empty()
            && media[5].as_ref().unwrap().requests().is_empty()
    );
    block_on(async {
        let c = setup.owner.client();
        assert_eq!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                setup.interest,
                None,
                NonZeroU16::new(8).unwrap()
            )
            .await
            .unwrap()
            .items
            .len(),
            2
        );
        c.close_discovery_cycle(scope.principal, scope.library, true, first.cycle.id)
            .await
            .unwrap();
        setup.owner.shutdown().await.unwrap();
    });
    // Each of these four original producers and the catalog producer is stopped.
    // The two not-yet-requested producers remain available for their original URIs.
    offline(setup.root.path(), &first_assets);
    let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (second, pending_jobs) = block_on(async {
        let c = owner.client();
        let second = c
            .plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                schedule,
                Some(IntervalSchedulePosition {
                    reference: schedule,
                    tick: first.occurrence.tick,
                }),
                160,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.occurrence.scheduled_for, 160);
        assert_eq!(second.occurrence.tick, first.occurrence.tick + 1);
        bind(&c, scope, setup.interest, second.cycle.id, 1).await;
        let mut pending_jobs = Vec::new();
        for (i, item) in record.items.iter().enumerate().take(6).skip(4) {
            pending_jobs.push(
                c.admit_recurring_opds2_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    capture(
                        second.cycle.id,
                        item.representations[0],
                        &format!("owned-opds-media-{}", i + 1),
                    ),
                    limits(),
                )
                .await
                .unwrap()
                .admission
                .record
                .id,
            );
        }
        assert!(
            c.inspect_opds2_projection(scope.principal, scope.library, true, second.cycle.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                scope.principal,
                scope.library,
                true,
                second.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, first.cycle.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            4
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, second.cycle.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            2
        );
        let original = c
            .admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                capture(
                    first.cycle.id,
                    record.items[0].representations[0],
                    "owned-opds-media-1",
                ),
                limits(),
            )
            .await
            .unwrap();
        assert!(original.admission.replayed);
        assert_eq!(original.admission.record.id, jobs[0]);
        (second, pending_jobs)
    });
    let active = media.iter().filter_map(|f| f.as_ref()).collect::<Vec<_>>();
    let pending_assets = execute(&owner, &active, &pending_jobs)
        .into_iter()
        .map(|(job, asset)| {
            (
                4 + pending_jobs.iter().position(|v| *v == job).unwrap(),
                asset,
            )
        })
        .collect::<Vec<_>>();
    drop(active);
    for fixture in media.iter_mut().skip(4) {
        let fixture = fixture.take().unwrap();
        assert_eq!(fixture.requests().len(), 1);
        fixture.close();
    }
    block_on(async {
        let c = owner.client();
        assert!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                setup.interest,
                None,
                NonZeroU16::new(8).unwrap()
            )
            .await
            .unwrap()
            .items
            .is_empty()
        );
        assert_eq!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            6
        );
        c.close_discovery_cycle(scope.principal, scope.library, true, second.cycle.id)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    let mut assets = first_assets;
    assets.extend(pending_assets);
    assert_eq!(assets.len(), 6);
    // All six original producers are now stopped; owner close is acknowledged.
    offline(setup.root.path(), &assets);
}
