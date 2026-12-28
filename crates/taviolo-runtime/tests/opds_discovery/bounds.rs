use super::*;
use serde_json::json;
#[test]
fn every_parser_ceiling_is_explicit_positive_and_bounded() {
    for args in [
        (0, 1, 1, 1, 1, 1),
        (1, 0, 1, 1, 1, 1),
        (1, 1, 0, 1, 1, 1),
        (1, 1, 1, 0, 1, 1),
        (1, 1, 1, 1, 0, 1),
        (1, 1, 1, 1, 1, 0),
        (4194305, 1, 1, 1, 1, 1),
        (1, 257, 1, 1, 1, 1),
        (1, 1, 65, 1, 1, 1),
        (1, 1, 1, 65537, 1, 1),
        (1, 1, 1, 1, 65, 1),
        (1, 1, 1, 1, 1, 65537),
    ] {
        assert_eq!(
            OpdsLimits::new(args.0, args.1, args.2, args.3, args.4, args.5).unwrap_err(),
            OpdsError::InvalidLimits
        );
    }
}
#[test]
fn inclusive_document_publication_and_link_bounds_refuse_without_partial_output() {
    let value = catalog(json!([publication(
        json!("urn:owned:one"),
        json!([{"rel":"download","href":"one.epub"}])
    )]));
    let bytes = serde_json::to_vec(&value).unwrap();
    let exact = OpdsLimits::new(bytes.len() as u32, 1, 16, 4096, 1, 8192).unwrap();
    assert!(parse_catalog(&bytes, "https://catalogue.example.test/", exact).is_ok());
    assert_eq!(
        parse_catalog(
            &bytes,
            "https://catalogue.example.test/",
            OpdsLimits::new(bytes.len() as u32 - 1, 1, 16, 4096, 1, 8192).unwrap()
        )
        .unwrap_err(),
        OpdsError::LimitExceeded
    );
    let more = catalog(json!([
        publication(json!("urn:owned:one"), json!([])),
        publication(json!("urn:owned:two"), json!([]))
    ]));
    assert_eq!(
        parse_catalog(
            &serde_json::to_vec(&more).unwrap(),
            "https://catalogue.example.test/",
            OpdsLimits::new(65536, 1, 16, 4096, 32, 8192).unwrap()
        )
        .unwrap_err(),
        OpdsError::LimitExceeded
    );
    let mut many = value;
    many["publications"][0]["links"]
        .as_array_mut()
        .unwrap()
        .push(json!({"rel":"download","href":"two.epub"}));
    assert_eq!(
        parse_catalog(
            &serde_json::to_vec(&many).unwrap(),
            "https://catalogue.example.test/",
            OpdsLimits::new(65536, 64, 16, 4096, 1, 8192).unwrap()
        )
        .unwrap_err(),
        OpdsError::LimitExceeded
    );
}
#[test]
fn unknown_extensions_still_consume_depth_string_and_total_node_limits() {
    let base = catalog(json!([]));
    for (field, extension, ceiling) in [
        (
            "string",
            json!("x".repeat(40)),
            OpdsLimits::new(65536, 64, 16, 32, 32, 8192).unwrap(),
        ),
        (
            "nodes",
            json!([1, 2, 3, 4, 5, 6, 7, 8]),
            OpdsLimits::new(65536, 64, 16, 4096, 32, 20).unwrap(),
        ),
        (
            "depth",
            json!([[[[[[[[true]]]]]]]]),
            OpdsLimits::new(65536, 64, 6, 4096, 32, 8192).unwrap(),
        ),
    ] {
        let mut value = base.clone();
        value["x-owned"] = extension;
        let _ = field;
        assert_eq!(
            parse_catalog(
                &serde_json::to_vec(&value).unwrap(),
                "https://catalogue.example.test/",
                ceiling
            )
            .unwrap_err(),
            OpdsError::LimitExceeded
        );
    }
}
#[test]
fn duplicate_fields_in_metadata_and_unknown_extensions_never_overwrite_an_observation() {
    for body in [
        r#"{"metadata":{"title":"Owned","title":"Other"},"links":[{"rel":"self","href":"feed"}],"publications":[]}"#,
        r#"{"metadata":{"title":"Owned"},"links":[{"rel":"self","href":"feed"}],"publications":[],"x-owned":{"same":1,"same":2}}"#,
    ] {
        assert_eq!(
            parse_catalog(body.as_bytes(), "https://catalogue.example.test/", limits())
                .unwrap_err(),
            OpdsError::DuplicateField
        );
    }
    assert_eq!(
        parse_catalog(&[0xff, 0xfe], "https://catalogue.example.test/", limits()).unwrap_err(),
        OpdsError::UnsupportedEncoding
    );
}

#[test]
fn decoded_utf8_strings_depth_and_nodes_have_inclusive_independent_bounds() {
    let mut value = catalog(json!([]));
    value["x-owned"] = json!("é".repeat(8));
    let bytes = serde_json::to_vec(&value).unwrap();
    // Fourteen values/keys in the literal base and two for the extension.
    let exact = OpdsLimits::new(65536, 1, 4, 16, 1, 16).unwrap();
    assert!(parse_catalog(&bytes, "https://catalogue.example.test/", exact).is_ok());
    for ceiling in [
        OpdsLimits::new(65536, 1, 4, 15, 1, 16).unwrap(),
        OpdsLimits::new(65536, 1, 4, 16, 1, 15).unwrap(),
        OpdsLimits::new(65536, 1, 3, 16, 1, 16).unwrap(),
    ] {
        assert_eq!(
            parse_catalog(&bytes, "https://catalogue.example.test/", ceiling).unwrap_err(),
            OpdsError::LimitExceeded
        );
    }
    value["x-owned"] = json!([[[true]]]);
    assert_eq!(
        parse_catalog(
            &serde_json::to_vec(&value).unwrap(),
            "https://catalogue.example.test/",
            OpdsLimits::new(65536, 1, 4, 4096, 1, 64).unwrap()
        )
        .unwrap_err(),
        OpdsError::LimitExceeded
    );
}

#[test]
fn unknown_object_fields_and_groups_are_bounded_and_publication_budget_is_global() {
    let mut value = catalog(json!([]));
    let fields: serde_json::Map<String, serde_json::Value> =
        (0..128).map(|i| (format!("owned-{i}"), json!(i))).collect();
    value["x-owned"] = json!(fields);
    assert!(
        parse_catalog(
            &serde_json::to_vec(&value).unwrap(),
            "https://catalogue.example.test/",
            limits()
        )
        .is_ok()
    );
    value["x-owned"]["one-more"] = json!(true);
    assert_eq!(
        parse_catalog(
            &serde_json::to_vec(&value).unwrap(),
            "https://catalogue.example.test/",
            limits()
        )
        .unwrap_err(),
        OpdsError::LimitExceeded
    );
    let group = json!({"metadata":{"title":"Owned group"},"publications":[]});
    let mut value = catalog(json!([]));
    value["groups"] = json!(vec![group.clone(); 64]);
    assert!(
        parse_catalog(
            &serde_json::to_vec(&value).unwrap(),
            "https://catalogue.example.test/",
            limits()
        )
        .is_ok()
    );
    value["groups"].as_array_mut().unwrap().push(group);
    assert_eq!(
        parse_catalog(
            &serde_json::to_vec(&value).unwrap(),
            "https://catalogue.example.test/",
            limits()
        )
        .unwrap_err(),
        OpdsError::LimitExceeded
    );
    let item = publication(json!("urn:owned:repeated-across-collections"), json!([]));
    let mut value = catalog(json!([item.clone()]));
    value["groups"] = json!([{"metadata":{"title":"Owned group"},"publications":[item]}]);
    assert_eq!(
        parse_catalog(
            &serde_json::to_vec(&value).unwrap(),
            "https://catalogue.example.test/",
            OpdsLimits::new(65536, 1, 16, 4096, 32, 8192).unwrap()
        )
        .unwrap_err(),
        OpdsError::LimitExceeded
    );
}
