use taviolo_runtime::adapters::sources::feeds::{
    FeedError, FeedFormat, FeedIdentity, FeedLimits, PublicationState, parse_feed,
};

fn limits() -> FeedLimits {
    FeedLimits::new(64 * 1024, 256, 16, 4096, 8).unwrap()
}
fn parse(text: &str) -> taviolo_runtime::adapters::sources::feeds::FeedPage {
    parse_feed(
        text.as_bytes(),
        "https://feed.example.test/root/feed.xml",
        limits(),
    )
    .unwrap()
}
fn identity(entry: &taviolo_runtime::adapters::sources::feeds::FeedEntry) -> &str {
    match entry.identity() {
        FeedIdentity::Explicit(id) => id.expose_identifier(),
        other => panic!("expected explicit identity, got {other:?}"),
    }
}

#[test]
fn atom_preserves_explicit_identity_order_dates_and_all_enclosures_with_inherited_base() {
    let page = parse(
        r#"<?xml version="1.0" encoding="UTF-8"?>
      <feed xmlns="http://www.w3.org/2005/Atom" xml:base="../media/">
        <link rel="next" href="../next?cursor=owned-fixture&amp;page=2"/>
        <entry xml:base="series/">
          <id>urn:owned:Épisode-A&amp;B</id><updated>2030-01-01T00:00:00Z</updated>
          <published>2026-12-28T03:00:00+03:00</published>
          <link rel="enclosure" href="one.ogg?fixture=private" type="audio/ogg" length="42"/>
          <link rel="enclosure" href="https://cdn.example.test/one.mp3" type="audio/mpeg"/>
        </entry>
        <entry><id>urn:owned:épisode-a</id><updated>2030-01-01T00:00:00Z</updated></entry>
      </feed>"#,
    );
    assert_eq!(page.format(), FeedFormat::Atom1);
    assert_eq!(page.entries().len(), 2);
    let first = &page.entries()[0];
    assert_eq!(identity(first), "urn:owned:Épisode-A&B");
    assert_eq!(identity(&page.entries()[1]), "urn:owned:épisode-a");
    assert_eq!(
        first.publication().state(),
        PublicationState::Known(1_798_416_000)
    );
    assert_eq!(first.publication().raw(), Some("2026-12-28T03:00:00+03:00"));
    assert_eq!(
        page.entries()[1].publication().state(),
        PublicationState::Missing
    );
    assert_eq!(first.representations().len(), 2);
    let a = &first.representations()[0];
    assert_eq!(
        a.address().expose_address(),
        "https://feed.example.test/media/series/one.ogg?fixture=private"
    );
    assert_eq!(a.media_type(), Some("audio/ogg"));
    assert_eq!(a.byte_length(), Some(42));
    assert_eq!(
        page.continuation().unwrap().expose_address(),
        "https://feed.example.test/next?cursor=owned-fixture&page=2"
    );
}

#[test]
fn rss_guid_is_not_a_fetch_address_and_missing_or_unsupported_ids_are_explicit() {
    let page = parse(
        r#"<rss version="2.0"><channel>
      <item><guid isPermaLink="true">owned-case-A</guid><pubDate>Mon, 28 Dec 2026 00:00:00 GMT</pubDate>
        <enclosure url="clip.ogg" type="audio/ogg" length="12"/></item>
      <item><title>Owned title is not an ID</title><link>https://feed.example.test/not-an-id</link></item>
      <item><guid> padded </guid><pubDate>date unavailable</pubDate></item>
      <item><guid><![CDATA[owned-<&>-é]]></guid></item>
    </channel></rss>"#,
    );
    assert_eq!(page.format(), FeedFormat::Rss2);
    assert_eq!(page.entries().len(), 4);
    assert_eq!(identity(&page.entries()[0]), "owned-case-A");
    assert_eq!(
        page.entries()[0].publication().state(),
        PublicationState::Known(1_798_416_000)
    );
    assert!(matches!(
        page.entries()[1].identity(),
        FeedIdentity::Missing
    ));
    assert!(matches!(
        page.entries()[2].identity(),
        FeedIdentity::Unsupported
    ));
    assert_eq!(
        page.entries()[2].publication().state(),
        PublicationState::Unrecognized
    );
    assert_eq!(
        page.entries()[2].publication().raw(),
        Some("date unavailable")
    );
    assert_eq!(identity(&page.entries()[3]), "owned-<&>-é");
}

#[test]
fn duplicate_explicit_ids_refuse_a_page_instead_of_silently_dropping_an_observation() {
    let body = br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><id>same</id></entry><entry><id>same</id></entry></feed>"#;
    assert_eq!(
        parse_feed(body, "https://feed.example.test/", limits()).unwrap_err(),
        FeedError::DuplicateIdentity
    );
}

#[test]
fn namespaces_and_parent_roles_keep_extension_and_nested_source_fields_out_of_items() {
    let page = parse(
        r#"<a:feed xmlns:a="http://www.w3.org/2005/Atom" xmlns:e="urn:owned:extension">
      <e:entry><a:id>not-a-feed-entry</a:id></e:entry>
      <a:entry><e:id>not-the-id</e:id><a:source><a:id>not-the-id-either</a:id></a:source>
        <a:id>Exact-ID</a:id><e:published>2030-01-01T00:00:00Z</e:published>
        <e:link rel="enclosure" href="ignored.ogg"/><a:link rel="alternate" href="not-media.html"/>
        <a:link rel="enclosure" href="actual.ogg"/></a:entry>
      <a:entry><a:id>exact-id</a:id></a:entry>
    </a:feed>"#,
    );
    assert_eq!(page.entries().len(), 2);
    assert_eq!(identity(&page.entries()[0]), "Exact-ID");
    assert_eq!(identity(&page.entries()[1]), "exact-id");
    assert_eq!(
        page.entries()[0].publication().state(),
        PublicationState::Missing
    );
    assert_eq!(page.entries()[0].representations().len(), 1);
    assert_eq!(
        page.entries()[0].representations()[0]
            .address()
            .expose_address(),
        "https://feed.example.test/root/actual.ogg"
    );
    let rss = parse(
        r#"<rss version="2.0" xmlns:a="http://www.w3.org/2005/Atom"><channel xml:base="/archive/">
      <a:link rel="next" href="?cursor=owned-page"/><item><a:id>not-a-guid</a:id><guid>actual-guid</guid></item>
    </channel></rss>"#,
    );
    assert_eq!(identity(&rss.entries()[0]), "actual-guid");
    assert_eq!(
        rss.continuation().unwrap().expose_address(),
        "https://feed.example.test/archive/?cursor=owned-page"
    );
}

#[test]
fn character_data_and_cdata_are_combined_exactly_without_identity_normalization() {
    let page = parse(
        "<rss version='2.0'><channel><item><guid>Épisode&amp;<![CDATA[<A>]]>&#xE9;&#49;</guid></item><item><guid>line1\r\nline2</guid></item></channel></rss>",
    );
    assert_eq!(identity(&page.entries()[0]), "Épisode&<A>é1");
    assert!(matches!(
        page.entries()[1].identity(),
        FeedIdentity::Unsupported
    ));
    let composed = parse(
        "<rss version='2.0'><channel><item><guid>é</guid></item><item><guid>e\u{301}</guid></item></channel></rss>",
    );
    assert_ne!(
        identity(&composed.entries()[0]),
        identity(&composed.entries()[1])
    );
}

#[test]
fn unknown_missing_empty_and_pre_epoch_publication_are_distinct_without_clock_substitution() {
    let page = parse(
        r#"<feed xmlns="http://www.w3.org/2005/Atom">
      <entry><id>one</id><published>not available</published><updated>2030-01-01T00:00:00Z</updated></entry>
      <entry><id>two</id><published/></entry><entry><id>three</id></entry>
      <entry><id>four</id><published>1969-12-31T23:59:59Z</published></entry>
    </feed>"#,
    );
    assert_eq!(
        page.entries()[0].publication().state(),
        PublicationState::Unrecognized
    );
    assert_eq!(page.entries()[0].publication().raw(), Some("not available"));
    assert_eq!(
        page.entries()[1].publication().state(),
        PublicationState::Unrecognized
    );
    assert_eq!(page.entries()[1].publication().raw(), Some(""));
    assert_eq!(
        page.entries()[2].publication().state(),
        PublicationState::Missing
    );
    assert_eq!(page.entries()[2].publication().raw(), None);
    assert_eq!(
        page.entries()[3].publication().state(),
        PublicationState::Known(-1)
    );
}

#[test]
fn private_addresses_are_redacted_and_only_explicit_owned_conversion_reaches_http_input() {
    let page = parse(
        r#"<feed xmlns="http://www.w3.org/2005/Atom"><link rel="next" href="next?owned-private-cursor"/>
      <entry><id>owned-private-identity</id><published>owned-private-date</published>
      <link rel="enclosure" href="clip?owned-private-address" type="owned-private-type" length="0"/></entry></feed>"#,
    );
    let item = &page.entries()[0];
    for diagnostic in [
        format!("{page:?}"),
        format!("{item:?}"),
        format!("{:?}", item.identity()),
        format!("{:?}", item.publication()),
        format!("{:?}", item.representations()[0]),
        format!("{:?}", item.representations()[0].address()),
        format!("{:?}", page.continuation()),
    ] {
        assert!(!diagnostic.contains("owned-private"));
    }
    let (mut items, next) = page.into_parts();
    let uri = items
        .remove(0)
        .into_representations()
        .remove(0)
        .into_address()
        .into_source_uri()
        .unwrap();
    assert_eq!(
        uri.expose_secret(),
        "https://feed.example.test/root/clip?owned-private-address"
    );
    assert!(!format!("{uri:?}").contains("owned-private"));
    assert_eq!(
        next.unwrap().expose_address(),
        "https://feed.example.test/root/next?owned-private-cursor"
    );
}

#[test]
fn body_entry_depth_text_attribute_and_representation_bounds_are_finite_and_inclusive() {
    let small = "<rss version='2.0'><channel><item><guid>éé</guid><enclosure url='a'/></item></channel></rss>";
    let bytes = small.len() as u32;
    let tight = FeedLimits::new(bytes, 1, 4, 4, 1).unwrap();
    assert_eq!(
        parse_feed(small.as_bytes(), "https://feed.example.test/", tight)
            .unwrap()
            .entries()
            .len(),
        1
    );
    for (text, ceiling) in [
        (
            small.to_owned(),
            FeedLimits::new(bytes - 1, 1, 4, 4, 1).unwrap(),
        ),
        (
            small.to_owned(),
            FeedLimits::new(bytes, 1, 3, 4, 1).unwrap(),
        ),
        (
            small.replace("éé", "ééa"),
            FeedLimits::new(4096, 1, 4, 4, 1).unwrap(),
        ),
        (
            small.replace("url='a'", "url='abcde'"),
            FeedLimits::new(4096, 1, 4, 4, 1).unwrap(),
        ),
        (
            small.replace("</item>", "<enclosure url='b'/></item>"),
            FeedLimits::new(4096, 1, 4, 4, 1).unwrap(),
        ),
        (
            small.replace("</channel>", "<item><guid>b</guid></item></channel>"),
            FeedLimits::new(4096, 1, 4, 4, 1).unwrap(),
        ),
    ] {
        assert_eq!(
            parse_feed(text.as_bytes(), "https://feed.example.test/", ceiling).unwrap_err(),
            FeedError::LimitExceeded
        );
    }
    let split = "<rss version='2.0'><channel><item><guid>ab&amp;cd</guid></item></channel></rss>";
    assert_eq!(
        parse_feed(split.as_bytes(), "https://feed.example.test/", tight).unwrap_err(),
        FeedError::LimitExceeded
    );
    let attr64 = (0..64).map(|n| format!(" a{n}='x'")).collect::<String>();
    let attr65 = format!("{attr64} a64='x'");
    for (attrs, accepted) in [(attr64, true), (attr65, false)] {
        let body = format!("<rss version='2.0'><channel><extension{attrs}/></channel></rss>");
        let result = parse_feed(body.as_bytes(), "https://feed.example.test/", limits());
        if accepted {
            assert!(result.is_ok());
        } else {
            assert_eq!(result.unwrap_err(), FeedError::LimitExceeded);
        }
    }
}

#[test]
fn entry_ceiling_256_keeps_every_observation_and_refuses_the_257th() {
    let items = (0..256)
        .map(|n| format!("<item><guid>native-{n}</guid></item>"))
        .collect::<String>();
    let text = format!("<rss version='2.0'><channel>{items}</channel></rss>");
    let page = parse(&text);
    assert_eq!(page.entries().len(), 256);
    assert_eq!(identity(&page.entries()[255]), "native-255");
    let extra = text.replace(
        "</channel>",
        "<item><guid>native-256</guid></item></channel>",
    );
    assert_eq!(
        parse_feed(extra.as_bytes(), "https://feed.example.test/", limits()).unwrap_err(),
        FeedError::LimitExceeded
    );
}

#[test]
fn invalid_limit_inputs_never_create_an_unbounded_adapter() {
    for values in [
        (0, 1, 1, 1, 1),
        (4 * 1024 * 1024 + 1, 1, 1, 1, 1),
        (1, 0, 1, 1, 1),
        (1, 257, 1, 1, 1),
        (1, 1, 0, 1, 1),
        (1, 1, 65, 1, 1),
        (1, 1, 1, 0, 1),
        (1, 1, 1, 65537, 1),
        (1, 1, 1, 1, 0),
        (1, 1, 1, 1, 17),
    ] {
        assert_eq!(
            FeedLimits::new(values.0, values.1, values.2, values.3, values.4).unwrap_err(),
            FeedError::InvalidLimits
        );
    }
}

#[test]
fn invalid_or_incomplete_documents_never_return_a_partial_page() {
    for text in [
        "<rss version='2.0'><channel><item><guid>good</guid></item>",
        "<rss version='2.0'><channel></rss>",
        "<rss version='2.0'/>",
        "<rss version='2.0'><channel/><channel/></rss>",
        "<rss version='2.0'><channel/></rss><rss version='2.0'><channel/></rss>",
        "<rss version='2.0'><channel><item><guid>a</guid><guid>b</guid></item></channel></rss>",
        "<rss version='2.0'><channel><item><pubDate>a</pubDate><pubDate>b</pubDate></item></channel></rss>",
        "<rss version='2.0'><channel><item><guid>a<b/>c</guid></item></channel></rss>",
        "<rss version='2.0'><channel/></rss>trailing text",
    ] {
        assert_eq!(
            parse_feed(text.as_bytes(), "https://feed.example.test/", limits()).unwrap_err(),
            FeedError::InvalidDocument
        );
    }
}

#[test]
fn supported_format_and_encoding_are_explicit_and_empty_feeds_are_observations_only() {
    for text in [
        "<rss version='0.91'><channel/></rss>",
        "<feed/>",
        "<feed xmlns='urn:wrong'/>",
        "<RDF/>",
        "<?xml version='1.1'?><rss version='2.0'><channel/></rss>",
    ] {
        assert_eq!(
            parse_feed(text.as_bytes(), "https://feed.example.test/", limits()).unwrap_err(),
            FeedError::UnsupportedFormat
        );
    }
    let text = "<?xml version='1.0' encoding='ISO-8859-1'?><rss version='2.0'><channel/></rss>";
    assert_eq!(
        parse_feed(text.as_bytes(), "https://feed.example.test/", limits()).unwrap_err(),
        FeedError::UnsupportedEncoding
    );
    assert_eq!(
        parse_feed(
            &[0xff, 0xfe, 0x3c, 0],
            "https://feed.example.test/",
            limits()
        )
        .unwrap_err(),
        FeedError::UnsupportedEncoding
    );
    assert_eq!(
        parse_feed(
            b"<!DOCTYPE rss><rss version='2.0'><channel/></rss>",
            "https://feed.example.test/",
            limits()
        )
        .unwrap_err(),
        FeedError::UnsupportedMarkup
    );
    for text in [
        "<rss version='2.0'><channel/></rss>",
        "\u{feff}<feed xmlns='http://www.w3.org/2005/Atom'/>",
    ] {
        let page = parse(text);
        assert!(page.entries().is_empty());
        assert!(page.continuation().is_none());
    }
}

#[test]
fn resolution_refuses_unsupported_or_ambiguous_addresses_and_lengths_with_fixed_diagnostics() {
    for text in [
        "<rss version='2.0'><channel><item><enclosure url='file:///owned-fixture'/></item></channel></rss>",
        "<rss version='2.0'><channel><item><enclosure url=' padded '/></item></channel></rss>",
    ] {
        let error =
            parse_feed(text.as_bytes(), "https://feed.example.test/", limits()).unwrap_err();
        assert_eq!(error, FeedError::InvalidAddress);
        assert_eq!(
            format!("{error}: {error:?}"),
            "unsupported feed address: InvalidAddress"
        );
    }
    for length in ["-1", " 12", "12.5", "18446744073709551616", ""] {
        let text = format!(
            "<rss version='2.0'><channel><item><enclosure url='a' length='{length}'/></item></channel></rss>"
        );
        assert_eq!(
            parse_feed(text.as_bytes(), "https://feed.example.test/", limits()).unwrap_err(),
            FeedError::InvalidRepresentation
        );
    }
    let missing = "<rss version='2.0'><channel><item><enclosure/></item></channel></rss>";
    assert_eq!(
        parse_feed(missing.as_bytes(), "https://feed.example.test/", limits()).unwrap_err(),
        FeedError::InvalidRepresentation
    );
    let nexts = "<feed xmlns='http://www.w3.org/2005/Atom'><link rel='next' href='a'/><link rel='next' href='b'/></feed>";
    assert_eq!(
        parse_feed(nexts.as_bytes(), "https://feed.example.test/", limits()).unwrap_err(),
        FeedError::InvalidDocument
    );
}

#[test]
fn declaration_fields_must_be_unambiguous_before_a_complete_document_is_returned() {
    for declaration in [
        "<?xml version='1.0' encoding='UTF-8' encoding='UTF-8'?>",
        "<?xml version='1.0' version='1.0'?>",
        "<?xml version='1.0' standalone='maybe'?>",
        "<?xml version='1.0' standalone='yes' encoding='UTF-8'?>",
    ] {
        let text = format!("{declaration}<rss version='2.0'><channel/></rss>");
        assert_eq!(
            parse_feed(text.as_bytes(), "https://feed.example.test/", limits()).unwrap_err(),
            FeedError::InvalidDocument
        );
    }
    let page = parse(
        "<?xml version='1.0' encoding='utf-8' standalone='yes'?><rss version='2.0'><channel/></rss>",
    );
    assert!(page.entries().is_empty());
}

#[test]
fn exact_identity_byte_bounds_and_address_bounds_do_not_trim_or_infer_a_fallback() {
    for (text, explicit) in [
        ("é".repeat(512), true),
        ("é".repeat(512) + "x", false),
        (String::new(), false),
    ] {
        let xml =
            format!("<rss version='2.0'><channel><item><guid>{text}</guid></item></channel></rss>");
        let page = parse(&xml);
        if explicit {
            assert_eq!(identity(&page.entries()[0]), text);
        } else {
            assert!(matches!(
                page.entries()[0].identity(),
                FeedIdentity::Unsupported
            ));
        }
    }
    let prefix = "https://feed.example.test/";
    for (size, accepted) in [(8192, true), (8193, false)] {
        let address = prefix.to_owned() + &"x".repeat(size - prefix.len());
        let xml = format!(
            "<rss version='2.0'><channel><item><enclosure url='{address}'/></item></channel></rss>"
        );
        let result = parse_feed(
            xml.as_bytes(),
            prefix,
            FeedLimits::new(65536, 1, 8, 16384, 1).unwrap(),
        );
        if accepted {
            assert_eq!(
                result.unwrap().entries()[0].representations()[0]
                    .address()
                    .expose_address(),
                address
            );
        } else {
            assert_eq!(result.unwrap_err(), FeedError::InvalidAddress);
        }
    }
}

#[test]
fn namespace_scope_ceiling_is_explicit_independent_of_per_element_attributes() {
    let declarations = |start: usize, count: usize| {
        (start..start + count)
            .map(|n| format!(" xmlns:n{n}='urn:owned:ns:{n}'"))
            .collect::<String>()
    };
    for (extra, accepted) in [(2, true), (3, false)] {
        let body = format!(
            "<rss version='2.0'{}><channel{}><item{}><guid>owned</guid></item></channel></rss>",
            declarations(0, 63),
            declarations(63, 63),
            declarations(126, extra)
        );
        let result = parse_feed(body.as_bytes(), "https://feed.example.test/", limits());
        if accepted {
            assert_eq!(identity(&result.unwrap().entries()[0]), "owned");
        } else {
            assert_eq!(result.unwrap_err(), FeedError::LimitExceeded);
        }
    }
}
