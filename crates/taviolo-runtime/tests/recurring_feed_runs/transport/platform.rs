use super::*;
#[test]
fn owned_header_timeout_records_a_definitive_stopped_failure_and_releases_transport_capacity() {
    use taviolo_runtime::sources::http::{FeedRunFailure, HttpError, HttpPhase};
    let network = HttpFixture::new(|_| Reply::Stall);
    let origin = format!("http://owned-timeout.test:{}", network.address.port());
    let (f, _run, input) = prepare(&format!("{origin}/feed"), FeedRunFailureDisposition::Fail);
    let http = source(&origin, network.address);
    let failure = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap_err();
    assert_eq!(
        failure.failure,
        FeedRunFailure::Source(HttpError::Timeout(HttpPhase::Headers))
    );
    assert_eq!(failure.record.unwrap().state, JobState::Failed);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn configured_feed_uses_existing_verified_tls_transport_with_owned_trust() {
    let key = rcgen::KeyPair::generate().unwrap();
    let parameters = rcgen::CertificateParams::new(vec!["owned-feed-tls.test".into()]).unwrap();
    let certificate = parameters.self_signed(&key).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![certificate.der().clone()],
        rustls_pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
    )
    .unwrap();
    let network = HttpFixture::tls(
        |_| Reply::Raw(response(200, "", BODY)),
        std::sync::Arc::new(config),
    );
    let origin = format!("https://owned-feed-tls.test:{}", network.address.port());
    let (f, _run, input) = prepare(&format!("{origin}/feed"), FeedRunFailureDisposition::Fail);
    let http = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[network.address.port()],
            vec![PinnedOrigin::new(&origin, &[network.address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::from_der(&[certificate.der().to_vec()]).unwrap(),
        HttpLimits::new(
            NonZeroU16::MIN,
            Duration::from_secs(3),
            Duration::from_secs(3),
            Duration::from_secs(10),
            4,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap();
    let observed = http
        .observe_feed(&f.owner, input, |_| DiscoveryEligibility::Eligible)
        .unwrap();
    assert_eq!(observed.run.state, JobState::Completed);
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
