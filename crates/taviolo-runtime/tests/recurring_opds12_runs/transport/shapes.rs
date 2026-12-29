use super::*;
use taviolo_runtime::adapters::sources::opds::Opds12DocumentKind;
fn shape(bytes: &[u8], kind: Opds12DocumentKind, entries: u16) {
    let expected = bytes.to_vec();
    let body = expected.clone();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/atom+xml\r\n",
            &body,
        ))
    });
    let origin = format!("http://owned-opds12-shape.test:{}", network.address.port());
    let (f, run, input) = prepare(
        &format!("{origin}/shape.xml"),
        Opds12RunFailureDisposition::Fail,
    );
    let http = source(&origin, network.address);
    let result = http.observe_opds12_run(&f.owner, input).unwrap();
    assert_eq!(result.document.kind, kind);
    assert_eq!(result.document.entries, entries);
    assert_eq!(result.document.origin, Opds12DocumentOrigin::Supplied);
    assert_eq!(result.http.byte_length, expected.len() as u64);
    assert_eq!(result.run.state, JobState::Completed);
    assert_eq!(result.run.trigger.cycle.admitted, 0);
    assert!(!result.run.trigger.cycle.closed);
    block_on(async {
        let c = f.owner.client();
        let retained = c
            .resolve_opds12_document(
                f.scope.principal,
                f.scope.library,
                true,
                result.document.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.private_bytes(), expected);
        assert_eq!(
            retained.document().expose_secret(),
            format!("{origin}/shape.xml")
        );
        assert!(
            c.inspect_recurring_discovery_page_head(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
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
    assert_eq!(network.requests().len(), 1);
    http.shutdown().unwrap();
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
#[test]
fn original_acquisition_feed_is_retained_without_admission_or_provider_exhaustion() {
    shape(
        include_bytes!("../../opds12_fixtures/acquisition.xml"),
        Opds12DocumentKind::AcquisitionFeed,
        2,
    );
}
#[test]
fn original_navigation_feed_is_retained_without_turning_navigation_into_capture() {
    shape(
        include_bytes!("../../opds12_fixtures/navigation.xml"),
        Opds12DocumentKind::NavigationFeed,
        2,
    );
}
#[test]
fn original_standalone_entry_is_a_distinct_owned_document() {
    shape(
        include_bytes!("../../opds12_fixtures/entry.xml"),
        Opds12DocumentKind::StandaloneEntry,
        1,
    );
}
#[test]
fn complete_empty_feed_is_observed_without_claiming_source_exhaustion() {
    shape(br#"<feed xmlns="http://www.w3.org/2005/Atom"><id>urn:owned:empty</id><title>Owned empty</title></feed>"#,Opds12DocumentKind::UnclassifiedFeed,0);
}
#[test]
fn complete_mixed_feed_keeps_both_original_entries_without_a_partial_canonical_page() {
    let bytes=std::str::from_utf8(BODY).unwrap().replace("</feed>",r#"<entry><id>urn:owned:section</id><title>Owned section</title><link rel="subsection" href="section.xml" type="application/atom+xml"/></entry></feed>"#);
    shape(bytes.as_bytes(), Opds12DocumentKind::MixedFeed, 2);
}
