use super::*;
use serde_json::json;

#[test]
fn identifiers_are_exact_and_missing_or_unsupported_entries_are_retained_without_fallback() {
    let mut missing = publication(serde_json::Value::Null, json!([]));
    missing["metadata"]
        .as_object_mut()
        .unwrap()
        .remove("identifier");
    let values = json!([
        publication(json!("urn:owned:Épisode"), json!([])),
        publication(json!("urn:owned:E\u{301}pisode"), json!([])),
        missing,
        publication(json!(" padded "), json!([])),
        publication(json!(42), json!([]))
    ]);
    let page = parse_value(&catalog(values));
    assert_eq!(page.publications().len(), 5);
    for (index, expected) in [(0, "urn:owned:Épisode"), (1, "urn:owned:E\u{301}pisode")] {
        let OpdsIdentity::Explicit(id) = page.publications()[index].identity() else {
            panic!("explicit ID changed")
        };
        assert_eq!(id.expose_identifier(), expected);
    }
    assert!(matches!(
        page.publications()[2].identity(),
        OpdsIdentity::Missing
    ));
    assert!(matches!(
        page.publications()[3].identity(),
        OpdsIdentity::Unsupported
    ));
    assert!(matches!(
        page.publications()[4].identity(),
        OpdsIdentity::Unsupported
    ));
}
#[test]
fn duplicate_supported_identity_refuses_the_collection_without_a_partial_result() {
    let value = catalog(json!([
        publication(json!("urn:owned:duplicate"), json!([])),
        publication(json!("urn:owned:duplicate"), json!([]))
    ]));
    assert_eq!(
        parse_catalog(
            &serde_json::to_vec(&value).unwrap(),
            "https://catalogue.example.test/",
            limits()
        )
        .unwrap_err(),
        OpdsError::DuplicateIdentity
    );
}
#[test]
fn group_boundaries_and_repeated_identity_in_separate_collections_remain_explicit() {
    let shared = publication(
        json!("urn:owned:shared"),
        json!([{"rel":"download","href":"one.epub"}]),
    );
    let value = json!({"metadata":{"title":{"en":"Owned catalog","fr":"Catalogue local"}},"links":[{"rel":"self","href":"different/canonical.json"}],"groups":[{"metadata":{"title":"Owned first group"},"publications":[shared.clone()]},{"metadata":{"title":"Owned second group"},"publications":[shared]}],"x-owned":{"preserved":[42,true,null]}});
    let page = parse_value(&value);
    assert!(page.publications().is_empty());
    assert_eq!(page.groups().len(), 2);
    for group in page.groups() {
        assert_eq!(group.publications().len(), 1);
        assert_eq!(
            group.publications()[0].links()[0]
                .address()
                .unwrap()
                .expose_address(),
            "https://catalogue.example.test/root/one.epub"
        );
    }
    assert_eq!(page.private_record()["x-owned"], value["x-owned"]);
    assert_eq!(
        page.document().expose_address(),
        "https://catalogue.example.test/root/feed.json"
    );
}
#[test]
fn publication_date_only_negative_and_unknown_values_are_distinct_without_modified_fallback() {
    let mut entries = Vec::new();
    for (index, date) in [
        Some(json!("2026-12-28")),
        Some(json!("1969-12-31T23:59:59Z")),
        Some(json!("date unknown")),
        Some(serde_json::Value::Null),
        None,
    ]
    .into_iter()
    .enumerate()
    {
        let mut p = publication(json!(format!("urn:owned:time-{index}")), json!([]));
        p["metadata"]["modified"] = json!("2030-01-01T00:00:00Z");
        if let Some(date) = date {
            p["metadata"]["published"] = date;
        }
        entries.push(p);
    }
    let page = parse_value(&catalog(json!(entries)));
    let date = page.publications()[0].publication();
    assert_eq!(date.raw(), Some("2026-12-28"));
    assert!(
        matches!(date.state(),OpdsPublicationState::DateOnly(value) if value.year()==2026&&u8::from(value.month())==12&&value.day()==28)
    );
    assert_eq!(
        page.publications()[1].publication().state(),
        OpdsPublicationState::Known(-1)
    );
    assert_eq!(
        page.publications()[2].publication().state(),
        OpdsPublicationState::Unrecognized
    );
    assert_eq!(
        page.publications()[2].publication().raw(),
        Some("date unknown")
    );
    assert_eq!(
        page.publications()[3].publication().state(),
        OpdsPublicationState::Missing
    );
    assert_eq!(
        page.publications()[4].publication().state(),
        OpdsPublicationState::Missing
    );
    assert!(
        page.publications()[3].private_record()["metadata"]
            .get("published")
            .unwrap()
            .is_null()
    );
    assert!(
        page.publications()[4].private_record()["metadata"]
            .get("published")
            .is_none()
    );
}
#[test]
fn navigation_only_and_empty_observations_do_not_create_publications_or_claim_exhaustion() {
    let value = json!({"metadata":{"title":"Owned navigation"},"links":[{"rel":"self","href":"feed.json"}],"navigation":[{"href":"next-catalog.json","title":"Owned category","type":"application/opds+json"}]});
    let page = parse_value(&value);
    assert!(page.publications().is_empty());
    assert_eq!(page.navigation().len(), 1);
    assert!(page.continuation().is_none());
    let empty = parse_value(&catalog(json!([])));
    assert!(empty.publications().is_empty());
    assert!(empty.continuation().is_none());
}
#[test]
fn required_shape_types_and_complete_json_are_checked_without_leaking_input() {
    for body in [
        r#"{}"#,
        r#"{"metadata":{"title":"Owned"},"links":[],"publications":[]}"#,
        r#"{"metadata":{"title":"Owned"},"links":[{"rel":"self","href":"feed"}]}"#,
        r#"{"metadata":{"title":"Owned"},"links":[{"rel":"self","href":"feed"}],"publications":[] } trailing-owned"#,
    ] {
        let error = parse_catalog(body.as_bytes(), "https://catalogue.example.test/", limits())
            .unwrap_err();
        assert_eq!(error, OpdsError::InvalidDocument);
        assert!(!error.to_string().contains("trailing-owned"));
        assert!(!format!("{error:?}").contains("catalogue.example.test"));
    }
}

#[test]
fn navigation_titles_and_group_roles_are_required_without_flattening() {
    for group in [
        json!({"metadata":{"title":"Owned group"}}),
        json!({"metadata":{"title":"Owned group"},"publications":[],"navigation":[]}),
        json!({"metadata":{"title":"Owned group"},"navigation":[{"href":"category.json"}]}),
    ] {
        let mut value = catalog(json!([]));
        value["groups"] = json!([group]);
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
    let mut value = catalog(json!([]));
    value["navigation"] = json!([{"href":"category.json"}]);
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

#[test]
fn unsupported_long_identifiers_keep_the_original_without_becoming_new_identities() {
    let value = catalog(json!([
        publication(json!("x".repeat(1024)), json!([])),
        publication(json!("x".repeat(1025)), json!([]))
    ]));
    let page = parse_value(&value);
    assert!(matches!(
        page.publications()[0].identity(),
        OpdsIdentity::Explicit(_)
    ));
    assert_eq!(
        page.publications()[1].identity(),
        &OpdsIdentity::Unsupported
    );
    assert_eq!(
        page.publications()[1].private_record()["metadata"]["identifier"],
        value["publications"][1]["metadata"]["identifier"]
    );
}
