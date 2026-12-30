use super::*;
#[path = "transport/observation_host.rs"]
mod observation_host;
#[path = "transport/planned_observation_host.rs"]
mod planned_observation_host;
use std::{net::SocketAddr, time::Duration};
use taviolo_runtime::{
    persistence::acquisitions::{
        Opds2CatalogOrigin, Opds2RunClaimDecision, Opds2RunClaimLimits, Opds2RunFailureDisposition,
    },
    sources::http::{
        HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy, Opds2RunExecutionInput,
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
fn limits() -> Opds2RunClaimLimits {
    Opds2RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: OpdsLimits::new(65536, 64, 16, 4096, 4, 4096).unwrap(),
    }
}
const BODY: &[u8] = br#"{"metadata":{"title":"Owned catalog"},"links":[{"rel":"self","href":"./actual.json","type":"application/opds+json"}],"publications":[{"metadata":{"title":"Owned book","identifier":"urn:owned:book1"},"links":[{"rel":"http://opds-spec.org/acquisition/open-access","href":"../media/book.bin","type":"application/octet-stream"}]}]}"#;

fn prepare(
    uri: &str,
    on_failure: Opds2RunFailureDisposition,
) -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringOpds2RunRecord,
    Opds2RunExecutionInput,
) {
    let f = Fixture::new(IntervalCatchUp::All);
    let (run, input) = block_on(async {
        let c = f.owner.client();
        let configuration = c
            .revise_opds2_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                1,
                Opds2SourceConfigurationInput {
                    document: SourceUri::from_owned(uri.to_owned()).unwrap(),
                    limits: limits().opds,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let run = c
            .plan_next_recurring_opds2_run(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds2RunInput {
                    configuration,
                    ..f.input(100)
                },
            )
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds2RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds2_run(f.scope.principal, f.scope.library, true, run.id, limits())
            .await
            .unwrap()
        else {
            panic!("original configured OPDS2 claim missing")
        };
        let input = Opds2RunExecutionInput {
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
fn owned_opds2_http_observation_retains_actual_final_base_complete_bytes_and_stopped_original_lease()
 {
    let network = HttpFixture::new(|request| {
        Reply::Raw(if request.starts_with(b"GET /entry ") {
            response(302, "Location: /catalogs/actual.json\r\n", b"")
        } else {
            assert!(request.starts_with(b"GET /catalogs/actual.json "));
            response(200, "Content-Type: application/opds+json\r\n", BODY)
        })
    });
    let origin = format!("http://owned-opds2.test:{}", network.address.port());
    let (f, run, input) = prepare(&format!("{origin}/entry"), Opds2RunFailureDisposition::Fail);
    let http = source(&origin, network.address);
    let observed = http.observe_opds2_run(&f.owner, input).unwrap();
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
    // Catalog custody by itself still acknowledges supplied bytes, without an
    // HTTP claim. The separate owned observation above proves this actual read.
    assert_eq!(observed.catalog.origin, Opds2CatalogOrigin::Supplied);
    assert_eq!(observed.catalog.byte_count as usize, BODY.len());
    assert_eq!(observed.catalog.publications, 1);
    assert_eq!(network.requests().len(), 2);
    assert!(!format!("{observed:?}").contains("owned-opds2.test"));
    block_on(async {
        let c = f.owner.client();
        let retained = c
            .resolve_opds2_catalog(
                f.scope.principal,
                f.scope.library,
                true,
                observed.catalog.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.private_bytes(), BODY);
        assert_eq!(
            retained.document().expose_secret(),
            format!("{origin}/catalogs/actual.json")
        );
        assert!(
            c.inspect_recurring_opds2_run_lease(f.scope.principal, f.scope.library, true, run.id)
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
                .inspect_recurring_opds2_run_observation(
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

#[path = "transport/cooldown.rs"]
mod cooldown;

#[test]
fn completed_opds2_observation_replays_the_original_input_after_source_shutdown_and_cold_key_loss_without_another_read()
 {
    let network = HttpFixture::new(|_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/opds+json\r\n",
            BODY,
        ))
    });
    let address = network.address;
    let origin = format!("http://owned-keyless-opds2.test:{}", address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/catalog"),
        Opds2RunFailureDisposition::Fail,
    );
    let http = source(&origin, address);
    let original = http.observe_opds2_run(&f.owner, input).unwrap();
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
    assert_eq!(http.observe_opds2_run(&owner, input).unwrap(), original);
    assert!(
        http.observe_opds2_run(
            &owner,
            Opds2RunExecutionInput {
                on_failure: Opds2RunFailureDisposition::RetryAt { not_before: 0 },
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
                .inspect_recurring_opds2_run_observation(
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
                .inspect_recurring_opds2_run_lease(f.scope.principal, f.scope.library, true, run.id)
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

#[path = "transport/pending.rs"]
mod pending;
#[path = "transport/platform.rs"]
mod platform;
#[path = "transport/projection.rs"]
mod projection;

#[path = "transport/bounds.rs"]
mod bounds;
#[path = "transport/media.rs"]
mod media;
#[path = "transport/recovery.rs"]
mod recovery;
#[path = "transport/transactions.rs"]
mod transactions;

#[path = "transport/collections.rs"]
mod collections;

#[path = "transport/reviews.rs"]
mod reviews;

#[path = "transport/original_observation_host.rs"]
mod original_observation_host;
