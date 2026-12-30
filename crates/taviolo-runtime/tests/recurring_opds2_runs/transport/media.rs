use super::*;
use taviolo_runtime::{
    content::{LocalContent, StoredAsset},
    execution::{
        http::{
            HttpExecutionControl, HttpExecutionEvent, HttpExecutionLimits, HttpExecutionOutput,
            run_http,
        },
        opds_pending::{PendingOpds2ExecutionInput, PendingOpds2Run},
    },
    persistence::{
        StateAuthority,
        acquisitions::{
            AcquisitionCapacity, AcquisitionError, AcquisitionId, AcquisitionKey,
            DiscoveryEligibility, IntervalSchedulePosition, PendingOpds2ClaimDecision,
            PendingOpds2ClaimLimits, RecurringAdmissionLimits, RecurringOpds2HttpItem,
        },
        store::RequestError,
    },
};
fn runtime<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
fn network(fixtures: &[&HttpFixture]) -> HttpSourceOwner {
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
    fixtures: &[&HttpFixture],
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

fn admission_limits(f: &Fixture) -> RecurringAdmissionLimits {
    RecurringAdmissionLimits {
        max_pending: n(16),
        discovery_bounds: f.context.discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}
fn capture(
    cycle: taviolo_runtime::persistence::acquisitions::DiscoveryCycleId,
    representation: taviolo_runtime::persistence::acquisitions::Opds2RepresentationRef,
    index: usize,
) -> RecurringOpds2HttpItem {
    RecurringOpds2HttpItem {
        cycle,
        representation,
        request_key: AcquisitionKey::parse(&format!("managed-opds2-original-{index}")).unwrap(),
        max_bytes: 128,
        max_attempts: 2,
    }
}
#[test]
fn managed_opds2_originals_execute_four_then_cold_native_pending_two_without_document_refetch_and_verify_all_bytes_offline()
 {
    managed_originals(None, false);
}
#[test]
fn explicitly_selected_original_group_executes_four_then_cold_pending_two_with_no_other_collection_capture_and_all_bytes_offline()
 {
    managed_originals(Some(NonZeroU16::new(2).unwrap()), false);
}
#[test]
fn explicitly_reviewed_existing_identities_execute_four_then_cold_pending_two_preserving_original_missing_fields_links_charges_and_offline_bytes()
 {
    managed_originals(Some(NonZeroU16::new(2).unwrap()), true);
}
fn managed_originals(collection: Option<NonZeroU16>, reviewed: bool) {
    let mut media = (1..=6)
        .map(|i| {
            Some(HttpFixture::new(move |request| {
                assert!(request.starts_with(b"GET /original "));
                Reply::Raw(response(
                    200,
                    "",
                    format!("owned OPDS original {i}").as_bytes(),
                ))
            }))
        })
        .collect::<Vec<_>>();
    let mut body: serde_json::Value = serde_json::from_slice(BODY).unwrap();
    let publication = body["publications"][0].clone();
    body["publications"] = serde_json::Value::Array(
        media
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let mut p = publication.clone();
                p["metadata"]["identifier"] =
                    serde_json::json!(format!("urn:owned:managed-book:{}", i + 1));
                p["links"][0]["href"] = serde_json::json!(f.as_ref().unwrap().url("/original"));
                p
            })
            .collect(),
    );
    if collection.is_some() {
        let selected = body["publications"].take();
        let mut decoy = publication.clone();
        decoy["metadata"]["identifier"] = serde_json::json!("urn:owned:unselected-root");
        decoy["links"][0]["href"] =
            serde_json::json!("https://unselected.owned.test/never-request");
        body["publications"] = serde_json::json!([decoy]);
        body["groups"] = serde_json::json!([
            {"metadata":{"title":"unresolved unselected"},"publications":[{"metadata":{"title":"no id"},"links":[]}]},
            {"metadata":{"title":"chosen full original collection"},"publications":selected},
            {"metadata":{"title":"empty unselected"},"navigation":[{"href":"../other.json","rel":"subsection","title":"Other owned collection"}]}
        ]);
    }
    if reviewed {
        for (index, publication) in body["groups"][1]["publications"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            if index % 2 == 0 {
                publication["metadata"]
                    .as_object_mut()
                    .unwrap()
                    .remove("identifier");
            } else {
                publication["metadata"]["identifier"] =
                    serde_json::json!({"owned":"unsupported original"});
            }
        }
    }
    let original_bytes = serde_json::to_vec(&body).unwrap();
    let bytes = original_bytes.clone();
    let document = HttpFixture::new(move |request| {
        Reply::Raw(if request.starts_with(b"GET /entry ") {
            response(302, "Location: /actual/catalog.json\r\n", b"")
        } else {
            assert!(request.starts_with(b"GET /actual/catalog.json "));
            response(200, "Content-Type: application/opds+json\r\n", &bytes)
        })
    });
    let (f, run, input) = prepare(&document.url("/entry"), Opds2RunFailureDisposition::Fail);
    let source = network(&[&document]);
    let observed = source.observe_opds2_run(&f.owner, input).unwrap();
    source.shutdown().unwrap();
    assert_eq!(document.requests().len(), 2);
    document.close();
    let record = block_on(async {
        let c = f.owner.client();
        if reviewed {
            use taviolo_runtime::persistence::{
                acquisitions::{Opds2Collection, Opds2IdentityReviewInput},
                catalogue::SourceItemIdentifier,
            };
            for index in 0..6 {
                let known = c
                    .register_source_item(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        f.config.source,
                        &SourceItemIdentifier::parse(&format!(
                            "urn:owned:managed-book:{}",
                            index + 1
                        ))
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                let saved = c
                    .review_recurring_opds2_identity(
                        f.scope.principal,
                        f.scope.library,
                        true,
                        Opds2IdentityReviewInput {
                            run: run.id,
                            collection: Opds2Collection::Group(collection.unwrap()),
                            publication: NonZeroU16::new(index + 1).unwrap(),
                            identity: known.identity.id,
                        },
                    )
                    .await
                    .unwrap();
                assert!(!saved.replayed);
            }
        }
        match collection {
            None => {
                c.project_recurring_opds2_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id,
                    vec![DiscoveryEligibility::Eligible; 6],
                )
                .await
            }
            Some(group) => {
                c.project_recurring_opds2_collection(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id,
                    taviolo_runtime::persistence::acquisitions::Opds2Collection::Group(group),
                    vec![DiscoveryEligibility::Eligible; 6],
                )
                .await
            }
        }
        .unwrap()
        .record
    });
    assert_eq!(
        record.collection,
        collection.map_or(
            taviolo_runtime::persistence::acquisitions::Opds2Collection::Root,
            taviolo_runtime::persistence::acquisitions::Opds2Collection::Group
        )
    );
    assert_eq!(record.catalog, observed.catalog);
    assert_eq!(record.items.len(), 6);
    if reviewed {
        use taviolo_runtime::{
            adapters::sources::opds::OpdsIdentity,
            persistence::acquisitions::Opds2ProjectedIdentityResolution,
        };
        assert!(record.items.iter().all(|v| matches!(
            v.identity_resolution,
            Opds2ProjectedIdentityResolution::Reviewed(_)
        )));
        let raw = block_on(f.owner.client().resolve_opds2_catalog(
            f.scope.principal,
            f.scope.library,
            true,
            observed.catalog.reference,
        ))
        .unwrap()
        .unwrap();
        assert_eq!(raw.private_bytes(), original_bytes);
        for (index, publication) in raw.catalog().groups()[1].publications().iter().enumerate() {
            assert_eq!(
                publication.identity(),
                if index % 2 == 0 {
                    &OpdsIdentity::Missing
                } else {
                    &OpdsIdentity::Unsupported
                }
            );
        }
    }
    let jobs = block_on(async {
        let c = f.owner.client();
        let mut jobs = Vec::new();
        for (i, item) in record.items.iter().enumerate().take(4) {
            let a = c
                .admit_recurring_opds2_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    capture(run.trigger.cycle.id, item.representations[0], i),
                    admission_limits(&f),
                )
                .await
                .unwrap();
            assert_eq!(a.admission.charge.ordinal.get(), i as u32 + 1);
            jobs.push(a.admission.record.id);
        }
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                capture(run.trigger.cycle.id, record.items[4].representations[0], 4),
                admission_limits(&f)
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleBudgetExhausted)
        );
        jobs
    });
    // Replaying the original observation reports its current canonical charge count.
    // The original document is already stopped, so this must require no refetch.
    let replay_runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let replay_source = network(&[media[0].as_ref().unwrap()]);
    let mut host = taviolo_runtime::execution::source_observations::SourceObservationContext::new(
        &f.owner,
        &replay_source,
        &replay_runtime,
        f.scope.principal,
        f.scope.library,
        true,
    )
    .unwrap();
    let replay = host
        .plan_and_observe_opds2(
            RecurringOpds2RunInput {
                configuration: run.configuration.reference,
                ..f.input(100)
            },
            limits(),
            Opds2RunFailureDisposition::Fail,
        )
        .unwrap()
        .unwrap();
    assert!(replay.plan.replayed);
    assert_eq!(replay.plan.record.id, run.id);
    assert_eq!(replay.plan.record.trigger.cycle.admitted, 4);
    let taviolo_runtime::execution::source_observations::PlannedObservationOutcome::Replayed(
        retained,
    ) = replay.outcome.unwrap()
    else {
        panic!("completed original did not return its retained receipt");
    };
    assert_eq!(retained.run.id, observed.run.id);
    assert_eq!(retained.run.state, JobState::Completed);
    assert_eq!(retained.run.attempts, observed.run.attempts);
    assert_eq!(retained.run.configuration, observed.run.configuration);
    assert_eq!(retained.catalog, observed.catalog);
    assert_eq!(retained.http, observed.http);
    assert_eq!(retained.generation, observed.generation);
    assert_eq!(retained.recorded_at, observed.recorded_at);
    assert_eq!(observed.run.trigger.cycle.admitted, 0);
    assert_eq!(retained.run.trigger.cycle.admitted, 4);
    assert!(!host.is_halted());
    drop(host);
    assert_eq!(replay_source.health().active_requests, 0);
    replay_source.shutdown().unwrap();
    let fixtures = media
        .iter()
        .map(|f| f.as_ref().unwrap())
        .collect::<Vec<_>>();
    let mut assets = execute(&f.owner, &fixtures, &jobs)
        .into_iter()
        .map(|(job, asset)| (jobs.iter().position(|j| *j == job).unwrap(), asset))
        .collect::<Vec<_>>();
    drop(fixtures);
    for fixture in media.iter_mut().take(4) {
        let fixture = fixture.take().unwrap();
        assert_eq!(fixture.requests().len(), 1);
        fixture.close();
    }
    for fixture in media.iter().skip(4) {
        assert!(fixture.as_ref().unwrap().requests().is_empty());
    }
    let current_limits = admission_limits(&f);
    let principal = f.scope.principal;
    let library = f.scope.library;
    let interest = run.policy.interest.interest.id;
    block_on(async {
        assert_eq!(
            f.owner
                .client()
                .inspect_recurring_pending(
                    principal,
                    library,
                    true,
                    interest,
                    None,
                    NonZeroU16::new(8).unwrap()
                )
                .await
                .unwrap()
                .items
                .len(),
            2
        );
        f.owner.shutdown().await.unwrap();
    });
    offline(f.root.path(), &assets);
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (pending, claim) = block_on(async {
        let c = owner.client();
        let pending = c
            .plan_next_recurring_opds2_pending_drain(
                principal,
                library,
                true,
                RecurringOpds2RunInput {
                    schedule: run.trigger.occurrence.reference,
                    previous: Some(IntervalSchedulePosition {
                        reference: run.trigger.occurrence.reference,
                        tick: 0,
                    }),
                    observed_at: 160,
                    interest_revision: 1,
                    configuration: run.configuration.reference,
                    alias: None,
                    context: f.context,
                    adapter: run.adapter,
                    max_attempts: n(2),
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let PendingOpds2ClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_pending_drain(
                principal,
                library,
                true,
                pending.id,
                PendingOpds2ClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("cold native pending claim missing")
        };
        (pending, claim)
    });
    assert_eq!(pending.trigger.occurrence.scheduled_for, 160);
    let mut drain = PendingOpds2Run::begin(
        &owner,
        PendingOpds2ExecutionInput {
            principal,
            library,
            lease: claim.lease,
            on_failure: Opds2RunFailureDisposition::Fail,
        },
    )
    .unwrap();
    assert!(drain.try_finish().unwrap().is_none());
    assert!(
        block_on(owner.client().admit_recurring_opds2_http_item(
            principal,
            library,
            true,
            capture(
                pending.trigger.cycle.id,
                record.items[4].representations[0],
                4
            ),
            current_limits
        ))
        .is_err()
    );
    let mut remaining = Vec::new();
    for (i, item) in record.items.iter().enumerate().skip(4) {
        let a = drain
            .admit(
                capture(pending.trigger.cycle.id, item.representations[0], i),
                current_limits,
            )
            .unwrap();
        assert_eq!(a.admission.charge.observation, item.observation);
        assert_eq!(a.admission.charge.cycle, pending.trigger.cycle.id);
        remaining.push(a.admission.record.id);
    }
    assert_eq!(
        drain.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(drain);
    block_on(async {
        let c = owner.client();
        let original = c
            .admit_recurring_opds2_http_item(
                principal,
                library,
                true,
                capture(
                    pending.trigger.cycle.id,
                    record.items[4].representations[0],
                    4,
                ),
                current_limits,
            )
            .await
            .unwrap();
        assert!(original.admission.replayed);
        assert_eq!(original.admission.record.id, remaining[0]);
        let mut changed = capture(
            pending.trigger.cycle.id,
            record.items[4].representations[0],
            4,
        );
        changed.max_bytes = 129;
        assert!(
            c.admit_recurring_opds2_http_item(principal, library, true, changed, current_limits)
                .await
                .is_err()
        );
        assert!(
            c.admit_recurring_opds2_http_item(
                principal,
                library,
                true,
                capture(
                    pending.trigger.cycle.id,
                    record.items[0].representations[0],
                    0
                ),
                current_limits
            )
            .await
            .is_err()
        );
        assert!(
            c.inspect_recurring_opds2_run_observation(principal, library, true, pending.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_opds2_projection(principal, library, true, pending.trigger.cycle.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                principal,
                library,
                true,
                pending.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            c.inspect_discovery_cycle(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            4
        );
        assert_eq!(
            c.inspect_discovery_cycle(principal, library, true, pending.trigger.cycle.id)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            2
        );
        assert!(
            c.inspect_recurring_pending(
                principal,
                library,
                true,
                interest,
                None,
                NonZeroU16::new(8).unwrap()
            )
            .await
            .unwrap()
            .items
            .is_empty()
        );
    });
    let fixtures = media.iter().filter_map(|f| f.as_ref()).collect::<Vec<_>>();
    assets.extend(
        execute(&owner, &fixtures, &remaining)
            .into_iter()
            .map(|(job, asset)| (4 + remaining.iter().position(|j| *j == job).unwrap(), asset)),
    );
    drop(fixtures);
    for fixture in media.iter_mut().skip(4) {
        let fixture = fixture.take().unwrap();
        assert_eq!(fixture.requests().len(), 1);
        fixture.close();
    }
    block_on(owner.shutdown()).unwrap();
    offline(f.root.path(), &assets);
    assert_eq!(assets.len(), 6);
}
