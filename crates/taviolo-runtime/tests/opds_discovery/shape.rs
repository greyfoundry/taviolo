use super::*;
use serde_json::json;

#[test]
fn known_link_fields_and_actual_document_addresses_are_checked_as_supplied() {
    for link in [
        json!({"href":"one.epub","rel":["download","download"]}),
        json!({"href":"one.epub","rel":["download",42]}),
        json!({"href":"one.epub","rel":[]}),
        json!({"href":"one.epub","templated":"true"}),
        json!({"href":"one.epub","properties":[]}),
        json!({"href":"one.epub","type":42}),
        json!({"href":"one.epub","size":null}),
    ] {
        let value = catalog(json!([publication(
            json!("urn:owned:shape"),
            json!([link])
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
    let bytes = serde_json::to_vec(&catalog(json!([]))).unwrap();
    for address in [
        "relative/feed.json",
        "urn:owned:catalog",
        " https://catalogue.example.test/ ",
    ] {
        assert_eq!(
            parse_catalog(&bytes, address, limits()).unwrap_err(),
            OpdsError::InvalidAddress
        );
    }
    for href in [" one.epub", "one.epub\n", "https://"] {
        let value = catalog(json!([publication(
            json!("urn:owned:address"),
            json!([{"href":href}])
        )]));
        assert_eq!(
            parse_catalog(
                &serde_json::to_vec(&value).unwrap(),
                "https://catalogue.example.test/",
                limits()
            )
            .unwrap_err(),
            OpdsError::InvalidAddress
        );
    }
}

#[test]
fn nested_alternatives_and_source_records_remain_private_without_automatic_selection() {
    let link = json!({"rel":["download","owned-other-relation"],"href":"owned-private-one.epub","alternate":[{"href":"owned-private-other.pdf","type":"application/pdf"}],"children":[{"href":"owned-private-chapter"}],"x-owned":{"preserved":true}});
    let mut entry = publication(json!("urn:owned:private-identity"), json!([link.clone()]));
    entry["images"] = json!([{"href":"owned-private-cover.png","type":"image/png"}]);
    let mut value = catalog(json!([entry]));
    value["facets"] =
        json!([{"metadata":{"title":"Owned filter"},"links":[{"href":"owned-private-facet"}]}]);
    let page = parse_value(&value);
    let entry = &page.publications()[0];
    assert_eq!(entry.links().len(), 1);
    assert_eq!(entry.links()[0].private_record(), &link);
    assert_eq!(
        entry.links()[0].relations(),
        &["download", "owned-other-relation"]
    );
    assert_eq!(page.private_record(), &value);
    let diagnostics = format!(
        "{page:?} {entry:?} {:?} {:?} {:?} {:?}",
        entry.identity(),
        entry.publication(),
        entry.links()[0],
        entry.links()[0].address()
    );
    for private in [
        "private",
        "catalogue.example.test",
        "pdf",
        "preserved",
        "download",
    ] {
        assert!(
            !diagnostics.contains(private),
            "unexpected source data in diagnostics"
        );
    }
}
