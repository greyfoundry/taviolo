use super::*;
use serde_json::json;

#[test]
fn unresolved_next_remains_distinct_from_absence_and_resolved_navigation() {
    use taviolo_runtime::adapters::sources::opds::OpdsNavigationState;
    let absent = parse_value(&catalog(json!([])));
    assert_eq!(absent.continuation_state(), OpdsNavigationState::Absent);
    for next in [
        json!({"rel":"next","href":"next{?cursor}","templated":true}),
        json!({"rel":"next","href":"urn:owned:next-catalog"}),
    ] {
        let mut value = catalog(json!([]));
        value["links"].as_array_mut().unwrap().push(next.clone());
        let page = parse_value(&value);
        assert_eq!(
            page.continuation_state(),
            OpdsNavigationState::RequiresResolution
        );
        assert!(page.continuation().is_none());
        assert_eq!(page.links()[1].private_record(), &next);
    }
    let mut resolved = catalog(json!([]));
    resolved["links"]
        .as_array_mut()
        .unwrap()
        .push(json!({"rel":"next","href":"next.json"}));
    let page = parse_value(&resolved);
    assert_eq!(page.continuation_state(), OpdsNavigationState::Resolved);
    assert_eq!(
        page.continuation().unwrap().expose_address(),
        "https://catalogue.example.test/root/next.json"
    );
}

#[test]
fn protected_and_unsupported_addresses_do_not_become_direct_download_observations() {
    let value = catalog(json!([publication(
        json!("urn:owned:resolution"),
        json!([
            {"rel":"download","href":"urn:owned:resource"},
            {"rel":"download","href":"protected{?edition}","templated":true,"properties":{"encrypted":{"scheme":"owned-unsupported"}}},
            {"rel":"download","href":"indirect{?edition}","templated":true,"properties":{"indirectAcquisition":[{"type":"application/epub+zip"}]}}
        ])
    )]));
    let page = parse_value(&value);
    let links = page.publications()[0].links();
    assert_eq!(links[0].kind(), OpdsLinkKind::UnsupportedAddress);
    assert_eq!(links[1].kind(), OpdsLinkKind::Protected);
    assert_eq!(links[2].kind(), OpdsLinkKind::Template);
    assert!(links.iter().all(|link| link.address().is_none()));
    for (index, link) in links.iter().enumerate() {
        assert_eq!(
            link.private_record(),
            &value["publications"][0]["links"][index]
        );
    }
}
