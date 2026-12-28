#[path = "opds_discovery/bounds.rs"]
mod bounds;
#[path = "opds_discovery/contracts.rs"]
mod contracts;
#[path = "opds_discovery/links.rs"]
mod links;
#[path = "opds_discovery/resolution.rs"]
mod resolution;
#[path = "opds_discovery/shape.rs"]
mod shape;
use taviolo_runtime::adapters::sources::opds::{
    OpdsError, OpdsIdentity, OpdsLimits, OpdsLinkKind, OpdsPublicationState, parse_catalog,
};

fn limits() -> OpdsLimits {
    OpdsLimits::new(65536, 64, 16, 4096, 32, 8192).unwrap()
}

#[test]
fn supplied_opds2_preserves_explicit_identity_publication_choices_and_private_navigation() {
    let body = br#"{
      "metadata":{"title":"Owned catalogue"},
      "links":[
        {"rel":"self","href":"feed.json","type":"application/opds+json"},
        {"rel":"next","href":"?cursor=owned-private-next"}
      ],
      "publications":[{
        "metadata":{"title":"Owned publication","identifier":"urn:owned:catalogue:A","published":"2026-12-28T03:00:00+03:00","modified":"2030-01-01T00:00:00Z"},
        "links":[
          {"rel":"download","href":"media/one.epub?source=owned-private","type":"application/epub+zip","size":42},
          {"rel":["http://opds-spec.org/acquisition/open-access"],"href":"https://cdn.example.test/one.pdf","type":"application/pdf","size":43}
        ]
      }]
    }"#;
    let page = parse_catalog(
        body,
        "https://catalogue.example.test/root/feed.json",
        limits(),
    )
    .unwrap();
    assert_eq!(page.publications().len(), 1);
    let entry = &page.publications()[0];
    let OpdsIdentity::Explicit(id) = entry.identity() else {
        panic!("missing explicit catalogue identity")
    };
    assert_eq!(id.expose_identifier(), "urn:owned:catalogue:A");
    assert_eq!(
        entry.publication().state(),
        OpdsPublicationState::Known(1_798_416_000)
    );
    assert_eq!(entry.publication().raw(), Some("2026-12-28T03:00:00+03:00"));
    assert_eq!(entry.links().len(), 2);
    assert_eq!(entry.links()[0].kind(), OpdsLinkKind::DirectDownload);
    assert_eq!(entry.links()[1].kind(), OpdsLinkKind::DirectDownload);
    assert_eq!(
        entry.links()[0].address().unwrap().expose_address(),
        "https://catalogue.example.test/root/media/one.epub?source=owned-private"
    );
    assert_eq!(entry.links()[0].media_type(), Some("application/epub+zip"));
    // OPDS size is source-declared original size, not transfer length or verified bytes.
    assert_eq!(entry.links()[0].original_size(), Some(42));
    assert_eq!(
        page.continuation().unwrap().expose_address(),
        "https://catalogue.example.test/root/feed.json?cursor=owned-private-next"
    );
    let diagnostic = format!("{page:?} {entry:?} {:?}", entry.links()[0]);
    for private in [
        "urn:owned:catalogue:A",
        "owned-private",
        "application/epub+zip",
        "catalogue.example.test",
    ] {
        assert!(!diagnostic.contains(private));
    }
}

fn catalog(publications: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"metadata":{"title":"Owned catalogue"},"links":[{"rel":"self","href":"feed.json"}],"publications":publications})
}
fn publication(id: serde_json::Value, links: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"metadata":{"title":"Owned publication","identifier":id},"links":links})
}
fn parse_value(value: &serde_json::Value) -> taviolo_runtime::adapters::sources::opds::OpdsCatalog {
    parse_catalog(
        &serde_json::to_vec(value).unwrap(),
        "https://catalogue.example.test/root/feed.json",
        limits(),
    )
    .unwrap()
}
