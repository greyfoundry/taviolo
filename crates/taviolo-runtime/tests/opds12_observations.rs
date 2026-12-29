use taviolo_runtime::adapters::sources::opds::{
    Opds12Bounds, Opds12DocumentKind, Opds12EntryKind, Opds12Error, Opds12LengthState,
    Opds12Limits, OpdsIdentity, OpdsLinkKind, OpdsNavigationState, OpdsPublicationState,
    parse_opds12,
};

fn limits() -> Opds12Limits {
    Opds12Limits::new(bounds()).unwrap()
}

fn bounds() -> Opds12Bounds {
    Opds12Bounds {
        bytes: 65536,
        entries: 16,
        depth: 16,
        text: 4096,
        links: 16,
        events: 4096,
        attributes: 32,
        namespaces: 32,
    }
}

const DOCUMENT: &str = "https://actual-document.test/catalog/current.xml?private=owned";
fn feed(contents: &str) -> String {
    format!(
        r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:o="http://opds-spec.org/2010/catalog" xmlns:x="urn:owned:extension">{contents}</feed>"#
    )
}
fn observe(text: &str) -> taviolo_runtime::adapters::sources::opds::Opds12Observation {
    parse_opds12(text.as_bytes(), DOCUMENT, limits()).unwrap()
}

#[test]
fn prefixed_navigation_feed_and_standalone_entry_are_distinct_owned_observations() {
    let nav = parse_opds12(
        include_bytes!("opds12_fixtures/navigation.xml"),
        DOCUMENT,
        limits(),
    )
    .unwrap();
    assert_eq!(nav.kind(), Opds12DocumentKind::NavigationFeed);
    assert_eq!(nav.entries().len(), 2);
    assert_eq!(nav.entries()[0].kind(), Opds12EntryKind::Navigation);
    assert_eq!(
        nav.entries()[0].links()[0]
            .address()
            .unwrap()
            .expose_address(),
        "https://owned-opds12.test/catalog/first.xml"
    );
    assert_eq!(nav.continuation_state(), OpdsNavigationState::Absent);
    let entry = parse_opds12(
        include_bytes!("opds12_fixtures/entry.xml"),
        DOCUMENT,
        limits(),
    )
    .unwrap();
    assert_eq!(entry.kind(), Opds12DocumentKind::StandaloneEntry);
    assert_eq!(entry.entries().len(), 1);
    assert!(entry.links().is_empty());
    assert_eq!(
        entry.entries()[0].links()[0]
            .address()
            .unwrap()
            .expose_address(),
        "https://owned-opds12.test/media/standalone.epub"
    );
    assert_eq!(entry.entries()[0].links()[1].relation(), "alternate");
}

#[test]
fn actual_document_not_self_link_and_nested_xml_bases_resolve_ordered_alternatives() {
    let body = feed(
        r#"<link rel="self" href="https://declared-self.test/fake.xml"/>
        <entry xml:base="editions/"><id>urn:owned:one</id>
        <link href="media.epub?owned=yes&amp;edition=one" rel="http://opds-spec.org/acquisition/open-access"/>
        <link xml:base="../other/" href="two.pdf" rel="alternate"/></entry>"#,
    );
    let page = observe(&body);
    let links = page.entries()[0].links();
    assert_eq!(page.document().expose_address(), DOCUMENT);
    assert_eq!(
        links[0].private_href(),
        Some("media.epub?owned=yes&edition=one")
    );
    assert_eq!(
        links[0].address().unwrap().expose_address(),
        "https://actual-document.test/catalog/editions/media.epub?owned=yes&edition=one"
    );
    assert_eq!(
        links[1].address().unwrap().expose_address(),
        "https://actual-document.test/catalog/other/two.pdf"
    );
    assert_eq!(
        links[1].private_record().expose_xml(),
        br#"<link xml:base="../other/" href="two.pdf" rel="alternate"/>"#
    );
}

#[test]
fn exact_identifiers_preserve_case_unicode_entities_and_cdata_without_metadata_fallback() {
    let body = feed(
        r#"<entry><id>URN:Owned:α&amp;β&#x3B3;<![CDATA[<edition>]]></id></entry>
        <entry><id>urn:Owned:α&amp;βγ&lt;edition&gt;</id></entry>
        <entry><x:id>urn:owned:not-an-atom-id</x:id><title>Title fallback forbidden</title></entry>
        <entry><id> </id><title>Still not an identifier</title></entry>"#,
    );
    let page = observe(&body);
    let OpdsIdentity::Explicit(a) = page.entries()[0].identity() else {
        panic!("explicit id")
    };
    let OpdsIdentity::Explicit(b) = page.entries()[1].identity() else {
        panic!("explicit id")
    };
    assert_eq!(a.expose_identifier(), "URN:Owned:α&βγ<edition>");
    assert_eq!(b.expose_identifier(), "urn:Owned:α&βγ<edition>");
    assert_eq!(page.entries()[2].identity(), &OpdsIdentity::Missing);
    assert_eq!(page.entries()[3].identity(), &OpdsIdentity::Unsupported);
}

#[test]
fn original_publication_states_never_substitute_updated_or_invent_midnight() {
    let page = observe(&feed(
        r#"<entry><published>2026-02-03</published><updated>2026-12-01T00:00:00Z</updated></entry>
        <entry><published>owned-unrecognized-date</published></entry>
        <entry><updated>2026-12-01T00:00:00Z</updated></entry>
        <entry><published>2026-02-03T04:05:06+01:00</published></entry>"#,
    ));
    assert!(matches!(
        page.entries()[0].publication().state(),
        OpdsPublicationState::DateOnly(_)
    ));
    assert_eq!(page.entries()[0].publication().raw(), Some("2026-02-03"));
    assert_eq!(
        page.entries()[1].publication().state(),
        OpdsPublicationState::Unrecognized
    );
    assert_eq!(
        page.entries()[2].publication().state(),
        OpdsPublicationState::Missing
    );
    assert!(matches!(
        page.entries()[3].publication().state(),
        OpdsPublicationState::Known(_)
    ));
}

#[test]
fn interaction_preview_indirect_protected_templates_and_unsupported_choices_remain_observations() {
    let page = observe(&feed(
        r#"<entry>
        <link href="one" rel="http://opds-spec.org/acquisition/open-access" length="0"/>
        <link href="two" rel="http://opds-spec.org/acquisition/sample" length="12"/>
        <link href="three" rel="http://opds-spec.org/acquisition/borrow" length="unknown"/>
        <link href="four" rel="http://opds-spec.org/acquisition/open-access"><o:indirectAcquisition type="application/zip"><o:indirectAcquisition type="application/epub+zip"/></o:indirectAcquisition></link>
        <link href="five" rel="http://opds-spec.org/acquisition/open-access" type="application/vnd.adobe.adept+xml"/>
        <link href="{edition}" rel="next"/>
        <link href="urn:owned:unresolved" rel="alternate"/>
        <link rel="alternate"/>
        <link href="price" rel="http://opds-spec.org/acquisition/open-access"><o:price currencycode="USD">1.00</o:price></link>
        <link href="other" rel="http://opds-spec.org/acquisition/unknown-method"/>
        </entry>"#,
    ));
    let links = page.entries()[0].links();
    assert_eq!(
        links.iter().map(|l| l.kind()).collect::<Vec<_>>(),
        vec![
            OpdsLinkKind::DirectDownload,
            OpdsLinkKind::Preview,
            OpdsLinkKind::InteractionRequired,
            OpdsLinkKind::Indirect,
            OpdsLinkKind::Protected,
            OpdsLinkKind::Template,
            OpdsLinkKind::UnsupportedAddress,
            OpdsLinkKind::UnsupportedAddress,
            OpdsLinkKind::InteractionRequired,
            OpdsLinkKind::Other
        ]
    );
    assert_eq!(links[0].length_state(), Opds12LengthState::Declared(0));
    assert_eq!(links[1].length_state(), Opds12LengthState::Declared(12));
    assert_eq!(links[2].length_state(), Opds12LengthState::Unrecognized);
    assert_eq!(links[3].length_state(), Opds12LengthState::Missing);
    assert!(
        std::str::from_utf8(links[3].private_record().expose_xml())
            .unwrap()
            .contains("application/epub+zip")
    );
}

#[test]
fn absent_resolved_and_unresolved_next_are_distinct_without_exhaustion_claims() {
    assert_eq!(
        observe(&feed("")).continuation_state(),
        OpdsNavigationState::Absent
    );
    for link in [
        r#"<link rel="next" href="{page}"/>"#,
        r#"<link rel="next" href="urn:owned:next"/>"#,
        r#"<link rel="next"/>"#,
    ] {
        let page = observe(&feed(link));
        assert_eq!(
            page.continuation_state(),
            OpdsNavigationState::RequiresResolution
        );
        assert!(page.continuation().is_none());
        assert_eq!(page.links().len(), 1);
    }
    let page = observe(&feed(r#"<link rel="next" href="../next.xml"/>"#));
    assert_eq!(page.continuation_state(), OpdsNavigationState::Resolved);
    assert_eq!(
        page.continuation().unwrap().expose_address(),
        "https://actual-document.test/next.xml"
    );
}

#[test]
fn duplicate_original_identity_scalar_fields_and_continuations_refuse_whole_observation() {
    for (inner, expected) in [
        (
            "<entry><id>urn:owned:one</id></entry><entry><id>urn:owned:one</id></entry>",
            Opds12Error::DuplicateIdentity,
        ),
        (
            "<entry><id>one</id><id>two</id></entry>",
            Opds12Error::DuplicateField,
        ),
        (
            "<entry><published>2026-01-01</published><published>2026-01-02</published></entry>",
            Opds12Error::DuplicateField,
        ),
        (
            r#"<link rel="next" href="one"/><link rel="next" href="two"/>"#,
            Opds12Error::AmbiguousNavigation,
        ),
    ] {
        assert_eq!(
            parse_opds12(feed(inner).as_bytes(), DOCUMENT, limits()).unwrap_err(),
            expected
        );
    }
}

#[test]
fn mixed_empty_and_unclassified_documents_remain_explicit_and_unknown_extensions_stay_exact() {
    let body = feed(
        r#"<entry><link href="one" rel="http://opds-spec.org/acquisition/open-access"/></entry>
        <entry><link href="two" rel="subsection" type="application/atom+xml;profile=opds-catalog"/></entry>
        <entry><x:extension x:detail="owned"><x:original>untouched</x:original></x:extension></entry>"#,
    );
    let page = observe(&body);
    assert_eq!(page.kind(), Opds12DocumentKind::MixedFeed);
    assert_eq!(page.entries()[2].kind(), Opds12EntryKind::Unclassified);
    assert_eq!(page.private_source(), body.as_bytes());
    assert!(
        std::str::from_utf8(page.entries()[2].private_record().expose_xml())
            .unwrap()
            .contains("x:detail=\"owned\"")
    );
    assert_eq!(
        observe(&feed("")).kind(),
        Opds12DocumentKind::UnclassifiedFeed
    );
}

#[test]
fn complete_xml_encoding_namespace_and_document_contracts_use_fixed_diagnostics() {
    for (body, expected) in [
        (b"<feed/>".as_slice(), Opds12Error::UnsupportedFormat),
        (
            b"<feed xmlns='urn:owned:not-atom'/>".as_slice(),
            Opds12Error::UnsupportedFormat,
        ),
        (
            b"<feed xmlns='http://www.w3.org/2005/Atom'>".as_slice(),
            Opds12Error::InvalidDocument,
        ),
        (
            b"<?xml version='1.0' encoding='ISO-8859-1'?><feed/>".as_slice(),
            Opds12Error::UnsupportedEncoding,
        ),
        (b"\xff".as_slice(), Opds12Error::UnsupportedEncoding),
        (
            b"<feed xmlns='http://www.w3.org/2005/Atom'/><entry/>".as_slice(),
            Opds12Error::InvalidDocument,
        ),
    ] {
        let e = parse_opds12(body, DOCUMENT, limits()).unwrap_err();
        assert_eq!(e, expected);
        assert!(!format!("{e:?} {e}").contains("owned"));
    }
    let body = b"\xef\xbb\xbf<?xml version='1.0'?><entry xmlns='http://www.w3.org/2005/Atom'><id>urn:owned:bom</id></entry>";
    let page = parse_opds12(body, DOCUMENT, limits()).unwrap();
    assert_eq!(page.private_source(), body);
    assert_eq!(page.entries()[0].private_record().expose_xml(), &body[24..]);
}

#[test]
fn each_of_eight_independent_ceilings_refuses_an_owned_document_without_partial_results() {
    let body = feed(
        r#"<entry><id>urn:owned:one</id><link href="one"/><link href="two"/></entry><entry><id>urn:owned:two</id></entry>"#,
    );
    let b = bounds();
    for changed in [
        Opds12Bounds {
            bytes: body.len() as u32 - 1,
            ..b
        },
        Opds12Bounds { entries: 1, ..b },
        Opds12Bounds { depth: 2, ..b },
        Opds12Bounds { text: 8, ..b },
        Opds12Bounds { links: 1, ..b },
        Opds12Bounds { events: 4, ..b },
        Opds12Bounds { attributes: 2, ..b },
        Opds12Bounds { namespaces: 2, ..b },
    ] {
        assert_eq!(
            parse_opds12(
                body.as_bytes(),
                DOCUMENT,
                Opds12Limits::new(changed).unwrap()
            )
            .unwrap_err(),
            Opds12Error::LimitExceeded
        );
    }
    let exact = Opds12Bounds {
        bytes: body.len() as u32,
        entries: 2,
        depth: 3,
        links: 2,
        attributes: 3,
        namespaces: 3,
        ..b
    };
    assert_eq!(
        parse_opds12(body.as_bytes(), DOCUMENT, Opds12Limits::new(exact).unwrap())
            .unwrap()
            .entries()
            .len(),
        2
    );
}

fn maximum_bounds() -> Opds12Bounds {
    Opds12Bounds {
        bytes: 4 * 1024 * 1024,
        entries: 256,
        depth: 64,
        text: 65536,
        links: 64,
        events: 65536,
        attributes: 128,
        namespaces: 1024,
    }
}

#[test]
fn all_ceilings_are_required_and_maxima_cannot_be_raised_by_callers() {
    let b = bounds();
    for invalid in [
        Opds12Bounds { bytes: 0, ..b },
        Opds12Bounds { entries: 0, ..b },
        Opds12Bounds { depth: 0, ..b },
        Opds12Bounds { text: 0, ..b },
        Opds12Bounds { links: 0, ..b },
        Opds12Bounds { events: 0, ..b },
        Opds12Bounds { attributes: 0, ..b },
        Opds12Bounds { namespaces: 0, ..b },
        Opds12Bounds {
            bytes: 4 * 1024 * 1024 + 1,
            ..b
        },
        Opds12Bounds { entries: 257, ..b },
        Opds12Bounds { depth: 65, ..b },
        Opds12Bounds { text: 65537, ..b },
        Opds12Bounds { links: 65, ..b },
        Opds12Bounds { events: 65537, ..b },
        Opds12Bounds {
            attributes: 129,
            ..b
        },
        Opds12Bounds {
            namespaces: 1025,
            ..b
        },
    ] {
        assert_eq!(Opds12Limits::new(invalid), Err(Opds12Error::InvalidLimits));
    }
    assert!(Opds12Limits::new(maximum_bounds()).is_ok());
}

#[test]
fn exact_four_mib_original_document_is_preserved_without_truncating_extensions() {
    let max = 4 * 1024 * 1024;
    let mut body =
        String::from(r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:x="urn:owned:extension">"#);
    let end = "</feed>";
    while body.len() + end.len() < max {
        let remaining = max - body.len() - end.len();
        if remaining < 24 {
            body.push_str(&" ".repeat(remaining));
            break;
        }
        let size = (remaining - "<x:note></x:note>".len()).min(32768);
        body.push_str("<x:note>");
        body.push_str(&"n".repeat(size));
        body.push_str("</x:note>");
    }
    body.push_str(end);
    assert_eq!(body.len(), max);
    let limits = Opds12Limits::new(maximum_bounds()).unwrap();
    let page = parse_opds12(body.as_bytes(), DOCUMENT, limits).unwrap();
    assert_eq!(page.private_source(), body.as_bytes());
    assert_eq!(page.kind(), Opds12DocumentKind::UnclassifiedFeed);
    body.push(' ');
    assert_eq!(
        parse_opds12(body.as_bytes(), DOCUMENT, limits).unwrap_err(),
        Opds12Error::LimitExceeded
    );
}

#[test]
fn exact_event_ceiling_counts_unknown_empty_elements_processing_instructions_and_eof() {
    let body = feed(&format!("<?owned ready?>{}", "<x:note/>".repeat(32766)));
    let b = maximum_bounds();
    assert_eq!(
        parse_opds12(body.as_bytes(), DOCUMENT, Opds12Limits::new(b).unwrap())
            .unwrap()
            .private_source(),
        body.as_bytes()
    );
    assert_eq!(
        parse_opds12(
            body.as_bytes(),
            DOCUMENT,
            Opds12Limits::new(Opds12Bounds { events: 65535, ..b }).unwrap()
        )
        .unwrap_err(),
        Opds12Error::LimitExceeded
    );
}

#[test]
fn decoded_utf8_text_ceiling_includes_original_extensions_and_split_character_references() {
    let b = maximum_bounds();
    let text = "é".repeat(32768);
    let body = feed(&format!("<x:note>{text}</x:note>"));
    assert_eq!(
        parse_opds12(body.as_bytes(), DOCUMENT, Opds12Limits::new(b).unwrap())
            .unwrap()
            .private_source(),
        body.as_bytes()
    );
    let body = feed(&format!("<x:note>{text}&#xE9;</x:note>"));
    assert_eq!(
        parse_opds12(body.as_bytes(), DOCUMENT, Opds12Limits::new(b).unwrap()).unwrap_err(),
        Opds12Error::LimitExceeded
    );
    for inner in [
        format!("<x:note>{}</x:note>", "a".repeat(65)),
        format!("<x:note x:detail=\"{}\"/>", "a".repeat(65)),
    ] {
        let small = Opds12Limits::new(Opds12Bounds {
            text: 64,
            ..bounds()
        })
        .unwrap();
        assert_eq!(
            parse_opds12(feed(&inner).as_bytes(), DOCUMENT, small).unwrap_err(),
            Opds12Error::LimitExceeded
        );
    }
}

#[test]
fn namespace_declarations_count_across_closed_scopes_and_prefix_aliases_keep_atom_semantics() {
    let body = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry xmlns:m="urn:owned:one"/>
        <entry xmlns:m="urn:owned:two"/><entry xmlns:m="urn:owned:three"/></feed>"#;
    let b = bounds();
    assert_eq!(
        parse_opds12(
            body.as_bytes(),
            DOCUMENT,
            Opds12Limits::new(Opds12Bounds { namespaces: 4, ..b }).unwrap()
        )
        .unwrap()
        .entries()
        .len(),
        3
    );
    assert_eq!(
        parse_opds12(
            body.as_bytes(),
            DOCUMENT,
            Opds12Limits::new(Opds12Bounds { namespaces: 3, ..b }).unwrap()
        )
        .unwrap_err(),
        Opds12Error::LimitExceeded
    );
    let body = feed(
        r#"<entry><a:id xmlns:a="http://www.w3.org/2005/Atom">urn:owned:alias</a:id>
        <id xmlns="urn:owned:other">not-the-Atom-identifier</id><link x:href="not-the-Atom-href"/></entry>"#,
    );
    let page = observe(&body);
    let OpdsIdentity::Explicit(id) = page.entries()[0].identity() else {
        panic!("Atom alias")
    };
    assert_eq!(id.expose_identifier(), "urn:owned:alias");
    assert_eq!(page.entries()[0].links()[0].private_href(), None);
    assert_eq!(
        page.entries()[0].links()[0].kind(),
        OpdsLinkKind::UnsupportedAddress
    );
}

#[test]
fn original_records_share_source_ranges_and_displayed_diagnostics_reveal_no_metadata() {
    let body = include_bytes!("opds12_fixtures/acquisition.xml");
    let page = parse_opds12(body, DOCUMENT, limits()).unwrap();
    let start = page.private_source().as_ptr() as usize;
    let end = start + page.private_source().len();
    for entry in page.entries() {
        let record = entry.private_record().expose_xml();
        assert!((start..end).contains(&(record.as_ptr() as usize)));
        assert!(record.as_ptr() as usize + record.len() <= end);
        for link in entry.links() {
            let bytes = link.private_record().expose_xml();
            assert!((start..end).contains(&(bytes.as_ptr() as usize)));
            assert!(bytes.as_ptr() as usize + bytes.len() <= end);
            assert!(!format!("{entry:?} {link:?} {:?}", link.private_record()).contains("owned"));
        }
    }
    assert!(!format!("{page:?}").contains("owned"));
    let bad = "https://owned-private-diagnostic.test/".repeat(900);
    let e = parse_opds12(body, &bad, limits()).unwrap_err();
    assert_eq!(e, Opds12Error::InvalidAddress);
    assert!(!format!("{e:?} {e}").contains("owned"));
}

#[test]
fn protected_media_type_essence_is_case_insensitive_while_original_spelling_is_retained() {
    for media in [
        "APPLICATION/VND.ADOBE.ADEPT+XML; charset=utf-8",
        "Application/Vnd.Readium.Lcp.License.V1.0+Json",
    ] {
        let body = feed(&format!(
            r#"<entry><link rel="http://opds-spec.org/acquisition/open-access" href="owned-license" type="{media}"/></entry>"#
        ));
        let page = observe(&body);
        let link = &page.entries()[0].links()[0];
        assert_eq!(link.kind(), OpdsLinkKind::Protected);
        assert_eq!(link.media_type(), Some(media));
        assert!(
            std::str::from_utf8(link.private_record().expose_xml())
                .unwrap()
                .contains(media)
        );
    }
}

#[test]
fn owned_acquisition_feed_keeps_exact_atom_identity_original_dates_links_and_xml() {
    let body = include_bytes!("opds12_fixtures/acquisition.xml");
    let page = parse_opds12(
        body,
        "https://actual-document.test/redirected/catalog.xml",
        limits(),
    )
    .unwrap();
    assert_eq!(page.kind(), Opds12DocumentKind::AcquisitionFeed);
    assert_eq!(page.private_source(), body);
    assert_eq!(page.entries().len(), 2);
    let first = &page.entries()[0];
    let OpdsIdentity::Explicit(id) = first.identity() else {
        panic!("original Atom identity")
    };
    assert_eq!(id.expose_identifier(), "URN:Owned:Edition:α");
    assert_eq!(first.publication().raw(), Some("2026-01-02T03:04:05Z"));
    assert!(matches!(
        first.publication().state(),
        OpdsPublicationState::Known(_)
    ));
    assert_eq!(first.links().len(), 4);
    assert_eq!(first.links()[0].kind(), OpdsLinkKind::DirectDownload);
    assert_eq!(
        first.links()[0].address().unwrap().expose_address(),
        "https://owned-opds12.test/catalog/media/first.epub"
    );
    assert_eq!(first.links()[1].kind(), OpdsLinkKind::Preview);
    assert_eq!(first.links()[2].relation(), "collection");
    assert_eq!(first.links()[3].relation(), "collection");
    assert_eq!(page.entries()[1].links()[0].kind(), OpdsLinkKind::Indirect);
    assert_eq!(
        page.entries()[1].publication().state(),
        OpdsPublicationState::Missing
    );
    assert_eq!(page.continuation_state(), OpdsNavigationState::Resolved);
    assert_eq!(
        page.continuation().unwrap().expose_address(),
        "https://owned-opds12.test/catalog/next.xml?owned=second"
    );
    assert!(
        std::str::from_utf8(first.private_record().expose_xml())
            .unwrap()
            .contains("urn:owned:metadata-only:not-atom-id")
    );
    assert!(!format!("{page:?}").contains("owned-opds12"));
}
