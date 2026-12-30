//! Original XML selection reaches the existing joined HTTP execution and verified content owner.
use super::super::projection::prepare_projection;
use super::candidates::{capture, plan_claim};
use super::*;
use taviolo_runtime::{
    adapters::sources::opds::OpdsIdentity,
    persistence::{
        acquisitions::{
            DiscoveryEligibility, Opds12IdentityReviewInput, Opds12ProjectedIdentityResolution,
            RecurringAdmissionLimits,
        },
        catalogue::SourceItemIdentifier,
    },
};
fn admission_limits() -> RecurringAdmissionLimits {
    RecurringAdmissionLimits {
        max_pending: n(16),
        discovery_bounds: context().discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}
use taviolo_runtime::{
    content::LocalContent,
    execution::http::{
        HttpExecutionControl, HttpExecutionEvent, HttpExecutionLimits, HttpExecutionOutput,
        run_http,
    },
    persistence::{StateAuthority, acquisitions::AcquisitionCapacity},
};

#[test]
fn native_pending_reviewed_xml_link_admission_finishes_before_actual_joined_transfer_and_cold_offline_verification()
 {
    const MEDIA: &[u8] = b"owned XML original offline bytes";
    let body = std::str::from_utf8(BODY)
        .unwrap()
        .replace("<id>urn:owned:book1</id>", "")
        .replace(
            "type=\"application/epub+zip\"",
            "type=\"application/epub+zip\" length=\"9999999\"",
        );
    assert!(!body.contains("urn:owned:book1"));
    let original = body.as_bytes().to_vec();
    let network = HttpFixture::new(move |request| {
        if request.starts_with(b"GET /catalogs/source.xml ") {
            Reply::Raw(response(
                200,
                "Content-Type: application/atom+xml\r\n",
                body.as_bytes(),
            ))
        } else {
            assert!(
                request.starts_with(b"GET /editions/owned.epub "),
                "only the selected original XML link may be captured"
            );
            Reply::Raw(response(
                200,
                "Content-Type: application/epub+zip\r\n",
                MEDIA,
            ))
        }
    });
    let origin = format!("http://owned-xml-capture.test:{}", network.address.port());
    let (f, run, observation) = prepare_projection(
        &format!("{origin}/catalogs/source.xml"),
        Opds12RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let observed = http.observe_opds12_run(&f.owner, observation).unwrap();
    http.shutdown().unwrap();
    assert_eq!(network.requests().len(), 1);
    let scope = f.scope;
    let reference = block_on(async {
        let c = f.owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::ReadCatalogue)
            .await
            .unwrap();
        let identity = c
            .register_source_item(
                scope.principal,
                scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:reviewed-offline-xml").unwrap(),
            )
            .await
            .unwrap()
            .identity
            .id;
        let review = c
            .review_recurring_opds12_identity(
                scope.principal,
                scope.library,
                true,
                Opds12IdentityReviewInput {
                    run: run.id,
                    entry: NonZeroU16::MIN,
                    identity,
                },
            )
            .await
            .unwrap();
        assert!(!review.replayed);
        let raw = c
            .resolve_opds12_document(
                scope.principal,
                scope.library,
                true,
                observed.document.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(raw.private_bytes(), original);
        assert_eq!(
            raw.observation().entries()[0].identity(),
            &OpdsIdentity::Missing
        );
        let record = c
            .project_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap()
            .record;
        let Opds12ProjectedIdentityResolution::Reviewed(stored) =
            &record.items[0].identity_resolution
        else {
            panic!("reviewed XML provenance missing")
        };
        assert_eq!(stored.as_ref(), &review.record);
        record.items[0].representations[0]
    });
    let claim = plan_claim(&f, &run, 0);
    let destination = claim.record.trigger.cycle.id;
    let input = || capture(destination, reference, "owned-pending-offline-xml");
    let mut pending = PendingOpds12Run::begin(
        &f.owner,
        PendingOpds12ExecutionInput {
            principal: scope.principal,
            library: scope.library,
            lease: claim.lease,
            on_failure: Opds12RunFailureDisposition::Fail,
        },
    )
    .unwrap();
    let saved = pending.admit(input(), admission_limits()).unwrap();
    assert!(!saved.admission.replayed);
    assert_eq!(
        saved.admission.record.snapshot.state,
        JobState::Ready {
            not_before: saved.admission.record.created_at
        }
    );
    let charge = saved.admission.charge;
    assert_eq!(charge.observation, reference.observation);
    assert_eq!(charge.cycle, destination);
    assert_ne!(charge.cycle, reference.observation.page.cycle);
    assert_eq!(
        pending.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(pending);
    block_on(f.owner.shutdown()).unwrap();
    assert_eq!(
        network.requests().len(),
        1,
        "selection and admission perform no network IO"
    );
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let replay = block_on(owner.client().admit_recurring_opds12_http_item(
        scope.principal,
        scope.library,
        true,
        input(),
        admission_limits(),
    ))
    .unwrap();
    assert!(replay.admission.replayed);
    assert_eq!(replay.admission.charge, charge);
    assert_eq!(
        network.requests().len(),
        1,
        "cold recovery does not rediscover XML"
    );
    let content = LocalContent::open(
        &owner,
        NonZeroU16::new(2).unwrap(),
        NonZeroU16::new(2).unwrap(),
    )
    .unwrap();
    let control = HttpExecutionControl::new();
    struct Stop<'a>(&'a HttpExecutionControl);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.stop();
        }
    }
    let (output, mut events) = HttpExecutionOutput::channel(NonZeroU16::new(16).unwrap()).unwrap();
    // Two 4096-byte HTTP intents fit the finite aggregate reservation; XML length stays metadata.
    let limits = HttpExecutionLimits::new(
        NonZeroU16::new(2).unwrap(),
        AcquisitionCapacity::new(NonZeroU16::new(2).unwrap(), 8192).unwrap(),
        NonZeroU16::new(8).unwrap(),
        NonZeroU8::new(16).unwrap(),
        Duration::from_secs(1),
    )
    .unwrap();
    let http = source(&origin, network.address);
    let (report, asset) = std::thread::scope(|threads| {
        let _stop = Stop(&control);
        let task = threads.spawn(|| run_http(&content, http, limits, &control, output, true));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let asset = loop {
            let now = std::time::Instant::now();
            assert!(now < deadline, "owned original XML capture deadline");
            let event = runtime
                .block_on(async {
                    tokio::time::timeout(deadline.saturating_duration_since(now), events.recv())
                        .await
                })
                .unwrap()
                .unwrap();
            match event {
                HttpExecutionEvent::Finished { lease, result } => {
                    assert_eq!(lease.attempt().job.get() as u64, charge.job.get());
                    break result.unwrap();
                }
                HttpExecutionEvent::Pressure(_) => {}
                other => panic!("owned original XML capture did not finish: {other:?}"),
            }
        };
        control.stop();
        (task.join().unwrap(), asset)
    });
    assert_eq!(report.fault, None);
    assert_eq!(report.claimed, 1);
    assert_eq!(report.stored, 1);
    assert_eq!(report.failed, 0);
    assert!(report.uncertain.is_empty() && report.undelivered.is_empty());
    assert_eq!(asset.byte_length, MEDIA.len() as u64);
    assert_eq!(network.requests().len(), 2);
    network.close();
    drop(content);
    block_on(owner.shutdown()).unwrap();
    // Both source and native owners are positively closed before inspecting the actual file.
    let authority = StateAuthority::try_acquire(f.root.path()).unwrap();
    let digest = asset
        .sha256
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect::<String>();
    let bytes = std::fs::read(authority.root().join("content-v1/objects").join(digest)).unwrap();
    assert_eq!(bytes, MEDIA);
    assert_eq!(bytes.len() as u64, asset.byte_length);
    drop(authority);
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let replay = owner
            .client()
            .admit_recurring_opds12_http_item(
                scope.principal,
                scope.library,
                true,
                input(),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, charge);
        assert_eq!(replay.admission.record.snapshot.state, JobState::Completed);
        owner.shutdown().await.unwrap();
    });
}
