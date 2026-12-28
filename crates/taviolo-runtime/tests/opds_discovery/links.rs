use super::*;
use serde_json::json;
#[test]
fn interaction_indirect_protected_and_template_links_are_observations_not_direct_downloads() {
    let value = catalog(json!([publication(
        json!("urn:owned:links"),
        json!([
            {"rel":"buy","href":"purchase","type":"text/html"},
            {"rel":"borrow","href":"loan"},{"rel":"subscribe","href":"subscription"},
            {"rel":"acquisition","href":"unspecified"},
            {"rel":"download","href":"indirect","properties":{"indirectAcquisition":[{"type":"application/epub+zip"}]}},
            {"rel":"download","href":"protected","properties":{"encrypted":{"scheme":"owned-unsupported"}}},
            {"rel":"download","href":"priced","properties":{"price":{"currency":"USD","value":0}}},
            {"rel":"download","href":"resource{?owned}","templated":true},
            {"rel":"preview","href":"sample.epub"},
            {"rel":["download","buy"],"href":"ambiguous"}
        ])
    )]));
    let page = parse_value(&value);
    let links = page.publications()[0].links();
    assert_eq!(
        links.iter().map(|l| l.kind()).collect::<Vec<_>>(),
        vec![
            OpdsLinkKind::InteractionRequired,
            OpdsLinkKind::InteractionRequired,
            OpdsLinkKind::InteractionRequired,
            OpdsLinkKind::InteractionRequired,
            OpdsLinkKind::Indirect,
            OpdsLinkKind::Protected,
            OpdsLinkKind::InteractionRequired,
            OpdsLinkKind::Template,
            OpdsLinkKind::Preview,
            OpdsLinkKind::InteractionRequired
        ]
    );
    assert!(links[7].address().is_none());
    assert_eq!(links[7].private_href(), "resource{?owned}");
    assert_eq!(
        links[4].private_record()["properties"],
        value["publications"][0]["links"][4]["properties"]
    );
}
#[test]
fn ambiguous_next_links_refuse_the_catalog_and_missing_next_does_not_fabricate_one() {
    let mut value = catalog(json!([]));
    value["links"] = json!([{"rel":"self","href":"feed.json"},{"rel":"next","href":"one.json"},{"rel":"next","href":"two.json"}]);
    assert_eq!(
        parse_catalog(
            &serde_json::to_vec(&value).unwrap(),
            "https://catalogue.example.test/",
            limits()
        )
        .unwrap_err(),
        OpdsError::AmbiguousNavigation
    );
    assert!(parse_value(&catalog(json!([]))).continuation().is_none());
}
#[test]
fn original_size_is_not_coerced_from_negative_fractional_or_text_values() {
    for size in [json!(-1), json!(1.5), json!("42"), json!(0)] {
        let value = catalog(json!([publication(
            json!("urn:owned:size"),
            json!([{"rel":"download","href":"one.epub","size":size}])
        )]));
        assert_eq!(
            parse_catalog(
                &serde_json::to_vec(&value).unwrap(),
                "https://catalogue.example.test/",
                limits()
            )
            .unwrap_err(),
            OpdsError::InvalidDocument
        );
    }
}
