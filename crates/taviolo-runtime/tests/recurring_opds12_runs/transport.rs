use super::*;
#[path = "transport/observation_host.rs"]
mod observation_host;
#[path = "transport/planned_observation_host.rs"]
mod planned_observation_host;
use std::{net::SocketAddr, time::Duration};
use taviolo_runtime::{
    persistence::acquisitions::{
        Opds12DocumentOrigin, Opds12RunClaimDecision, Opds12RunClaimLimits,
        Opds12RunFailureDisposition,
    },
    sources::http::{
        HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy, Opds12RunExecutionInput,
        PinnedOrigin,
    },
};
#[path = "../support/http_source.rs"]
mod support;
use support::{Fixture as HttpFixture, Reply, response};

fn source(origin: &str, address: SocketAddr) -> HttpSourceOwner {
    HttpSourceOwner::new(
        NetworkPolicy::new(
            &[address.port()],
            vec![PinnedOrigin::new(origin, &[address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::new(2).unwrap(),
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(10),
            4,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap()
}
fn limits() -> Opds12RunClaimLimits {
    Opds12RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: Opds12Limits::new(Opds12Bounds {
            bytes: 65536,
            entries: 64,
            depth: 16,
            text: 4096,
            links: 4,
            events: 4096,
            attributes: 32,
            namespaces: 128,
        })
        .unwrap(),
    }
}
const BODY: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xml:base="../">
<id>urn:owned:feed</id><title>Owned source</title><updated>2026-12-01T00:00:00Z</updated>
<entry xml:base="editions/"><id>urn:owned:book1</id><title>Owned book</title><updated>2026-12-01T00:00:00Z</updated>
<link rel="http://opds-spec.org/acquisition/open-access" href="owned.epub" type="application/epub+zip"/>
</entry></feed>"#;

fn prepare(
    uri: &str,
    on_failure: Opds12RunFailureDisposition,
) -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringOpds12RunRecord,
    Opds12RunExecutionInput,
) {
    let f = Fixture::new(IntervalCatchUp::All);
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

#[test]
fn owned_opds12_http_observation_retains_actual_final_base_complete_bytes_and_stopped_original_lease()
 {
    let network = HttpFixture::new(|request| {
        Reply::Raw(if request.starts_with(b"GET /entry ") {
            response(302, "Location: /catalogs/actual.xml\r\n", b"")
        } else {
            assert!(request.starts_with(b"GET /catalogs/actual.xml "));
            response(200, "Content-Type: application/atom+xml\r\n", BODY)
        })
    });
    let origin = format!("http://owned-opds12.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/entry"),
        Opds12RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let observed = http.observe_opds12_run(&f.owner, input).unwrap();
    assert_eq!(observed.run.id, run.id);
    assert_eq!(
        observed.run.configuration.reference,
        run.configuration.reference
    );
    assert_eq!(observed.run.state, JobState::Completed);
    assert_eq!(observed.run.attempts, 1);
    assert_eq!(observed.generation.get(), 1);
    assert_eq!(observed.http.status, 200);
    assert_eq!(observed.http.redirects, 1);
    assert_eq!(observed.http.byte_length, BODY.len() as u64);
    // Supplied XML custody keeps its meaning; this distinct receipt proves the joined read.
    assert_eq!(observed.document.origin, Opds12DocumentOrigin::Supplied);
    assert_eq!(observed.document.byte_count as usize, BODY.len());
    assert_eq!(observed.document.entries, 1);
    assert_eq!(network.requests().len(), 2);
    assert!(!format!("{observed:?}").contains("owned-opds12.test"));
    block_on(async {
        let c = f.owner.client();
        let retained = c
            .resolve_opds12_document(
                f.scope.principal,
                f.scope.library,
                true,
                observed.document.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.private_bytes(), BODY);
        assert_eq!(
            retained.document().expose_secret(),
            format!("{origin}/catalogs/actual.xml")
        );
        assert_eq!(retained.observation().entries().len(), 1);
        assert_eq!(
            retained.observation().entries()[0].links()[0]
                .address()
                .unwrap()
                .expose_address(),
            format!("{origin}/editions/owned.epub")
        );
        assert_eq!(observed.run.trigger.cycle.admitted, 0);
        assert!(!observed.run.trigger.cycle.closed);
        assert!(
            c.inspect_recurring_opds12_run_lease(f.scope.principal, f.scope.library, true, run.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::MIN
            )
            .await
            .unwrap()
            .entries
            .is_empty()
        );
    });
    http.shutdown().unwrap();
    assert_eq!(network.active(), 0);
    network.close();
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert_eq!(
            owner
                .client()
                .inspect_recurring_opds12_run_observation(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .unwrap(),
            observed
        );
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn completed_opds12_observation_replays_the_original_input_after_source_shutdown_and_cold_key_loss_without_another_read()
 {
    let network = HttpFixture::new(|_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/atom+xml\r\n",
            BODY,
        ))
    });
    let address = network.address;
    let origin = format!("http://owned-keyless-opds12.test:{}", address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds12RunFailureDisposition::Fail,
    );
    let http = source(&origin, address);
    let original = http.observe_opds12_run(&f.owner, input).unwrap();
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
    std::fs::rename(
        f.root.path().join("acquisition.key"),
        f.root.path().join("retained-original.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let http = source(&origin, address);
    assert_eq!(http.observe_opds12_run(&owner, input).unwrap(), original);
    assert!(
        http.observe_opds12_run(
            &owner,
            Opds12RunExecutionInput {
                on_failure: Opds12RunFailureDisposition::RetryAt { not_before: 0 },
                ..input
            }
        )
        .is_err()
    );
    assert!(!f.root.path().join("acquisition.key").exists());
    block_on(async {
        assert_eq!(
            owner
                .client()
                .inspect_recurring_opds12_run_observation(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .unwrap(),
            original
        );
        assert!(
            owner
                .client()
                .inspect_recurring_opds12_run_lease(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .is_none()
        );
        owner.shutdown().await.unwrap();
    });
    http.shutdown().unwrap();
}

#[path = "transport/lifecycle.rs"]
mod lifecycle;

#[path = "transport/platform.rs"]
mod platform;

#[path = "transport/bounds.rs"]
mod bounds;

#[path = "transport/cooldown.rs"]
mod cooldown;

#[path = "transport/transactions.rs"]
mod transactions;

#[path = "transport/recovery.rs"]
mod recovery;

#[path = "transport/shapes.rs"]
mod shapes;

#[path = "transport/cross_feed.rs"]
mod cross_feed;
#[path = "transport/cross_json.rs"]
mod cross_json;

#[path = "transport/projection.rs"]
mod projection;

#[path = "transport/pending.rs"]
mod pending;

#[path = "transport/original_observation_host.rs"]
mod original_observation_host;
