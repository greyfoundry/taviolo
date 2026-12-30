use super::*;
use taviolo_runtime::persistence::acquisitions::DiscoveryEligibility;

#[test]
fn owned_xml_projection_keeps_original_document_entry_and_link_after_joined_transport() {
    let network = HttpFixture::new(|_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/atom+xml\r\n",
            BODY,
        ))
    });
    let origin = format!(
        "http://owned-xml-projection.test:{}",
        network.address.port()
    );
    let (f, run, input) = prepare_projection(
        &format!("{origin}/catalogs/source.xml"),
        Opds12RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let observed = http.observe_opds12_run(&f.owner, input).unwrap();
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(async {
        let c = f.owner.client();
        let saved = c
            .project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.record.document.reference, observed.document.reference);
        assert_eq!(saved.record.page.observations.len(), 1);
        assert_eq!(
            saved.record.page.observations[0]
                .identifier
                .expose_identifier(),
            "urn:owned:book1"
        );
        assert_eq!(saved.record.page.observations[0].published_at, None);
        assert_eq!(
            saved.record.items[0].kind,
            taviolo_runtime::adapters::sources::opds::Opds12EntryKind::Acquisition
        );
        assert_eq!(saved.record.items[0].representations.len(), 1);
        assert_eq!(saved.record.page.cycle.admitted, 0);
        let resolved = c
            .resolve_opds12_representation(
                f.scope.principal,
                f.scope.library,
                true,
                saved.record.items[0].representations[0],
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.source.unwrap().expose_secret(),
            format!("{origin}/editions/owned.epub")
        );
        assert_eq!(
            c.inspect_opds12_projection(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap(),
            Some(saved.record.clone())
        );
        let replay = c
            .project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, saved.record);
        f.owner.shutdown().await.unwrap();
    });
}

#[path = "projection/contracts.rs"]
mod contracts;
#[path = "projection/supplied.rs"]
mod supplied;

pub(super) fn observed(
    body: Vec<u8>,
) -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringOpds12RunRecord,
) {
    let network = HttpFixture::new(move |_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/atom+xml\r\n",
            &body,
        ))
    });
    let origin = format!("http://owned-projection.test:{}", network.address.port());
    let (f, run, input) = prepare_projection(
        &format!("{origin}/actual.xml"),
        Opds12RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let observed = http.observe_opds12_run(&f.owner, input).unwrap();
    assert_eq!(observed.run.id, run.id);
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    (f, run)
}
pub(super) fn xml(entries: &str) -> Vec<u8> {
    format!(r#"<feed xmlns="http://www.w3.org/2005/Atom" xml:base="editions/"><link rel="next" href="next.xml"/>{entries}</feed>"#).into_bytes()
}
pub(super) fn entry(id: &str, published: &str, links: &str) -> String {
    format!("<entry><id>{id}</id><updated>2030-01-01T00:00:00Z</updated>{published}{links}</entry>")
}

#[path = "projection/shapes.rs"]
mod shapes;
#[path = "projection/transactions.rs"]
mod transactions;

// Every new case gets an independent copied owned baseline and a fresh native owner.
// Only disposable setup is shared; original context, assertions and deadlines are retained.
struct ProjectionSeed {
    root: tempfile::TempDir,
    scope: taviolo_runtime::persistence::local_authority::ProvisionedScope,
    interest: taviolo_runtime::persistence::recurring_interests::RecurringInterestSnapshot,
    schedule: taviolo_runtime::persistence::acquisitions::IntervalScheduleRecord,
    config: taviolo_runtime::persistence::acquisitions::Opds12SourceConfigurationRef,
    context: RecurringInterestContext,
}
fn projection_fixture() -> Fixture {
    static SEED: std::sync::OnceLock<ProjectionSeed> = std::sync::OnceLock::new();
    let seed = SEED.get_or_init(|| {
        let f = Fixture::new(IntervalCatchUp::All);
        let Fixture {
            root,
            scope,
            owner,
            interest,
            schedule,
            config,
            context,
        } = f;
        block_on(owner.shutdown()).unwrap();
        let authority =
            taviolo_runtime::persistence::StateAuthority::try_acquire(root.path()).unwrap();
        drop(authority);
        ProjectionSeed {
            root,
            scope,
            interest,
            schedule,
            config,
            context,
        }
    });
    let root = tempfile::tempdir().unwrap();
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            assert!(!path.is_symlink());
            let name = entry.file_name();
            let dest = to.join(&name);
            if path.is_dir() {
                std::fs::create_dir(&dest).unwrap();
                copy(&path, &dest)
            } else if name != "instance.lock" {
                if name.to_str().unwrap().ends_with("-wal") {
                    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
                    continue;
                }
                if name.to_str().unwrap().ends_with("-shm") {
                    continue;
                }
                std::fs::copy(&path, &dest).unwrap();
            }
        }
    }
    copy(seed.root.path(), root.path());
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    Fixture {
        root,
        scope: seed.scope,
        owner,
        interest: seed.interest.clone(),
        schedule: seed.schedule,
        config: seed.config,
        context: seed.context,
    }
}

pub(super) fn prepare_projection(
    uri: &str,
    on_failure: Opds12RunFailureDisposition,
) -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringOpds12RunRecord,
    Opds12RunExecutionInput,
) {
    let f = projection_fixture();
    let (run, input) = block_on(async {
        let c = f.owner.client();
        let configuration = c
            .revise_opds12_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                1,
                Opds12SourceConfigurationInput {
                    document: SourceUri::from_owned(uri.to_owned()).unwrap(),
                    limits: limits().opds,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let run = c
            .plan_next_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    configuration,
                    ..f.input(100)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("original configured OPDS 1.2 claim missing")
        };
        let input = Opds12RunExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: claim.lease,
            limits: limits(),
            on_failure,
        };
        (run, input)
    });
    (f, run, input)
}

#[path = "projection/metadata.rs"]
mod metadata;

#[path = "projection/admission.rs"]
mod admission;

#[path = "projection/admission_native.rs"]
mod admission_native;

#[path = "projection/admission_metadata.rs"]
mod admission_metadata;

#[path = "projection/admission_transfer.rs"]
mod admission_transfer;

#[path = "projection/reviews.rs"]
mod reviews;
