use super::*;
use taviolo_runtime::adapters::sources::opds::{Opds12DocumentKind, Opds12EntryKind};
fn shape(body: Vec<u8>, kind: Opds12DocumentKind, kinds: Vec<Opds12EntryKind>) {
    let (f, run) = observed(body);
    block_on(async {
        let c = f.owner.client();
        let saved = c
            .project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible; kinds.len()],
            )
            .await
            .unwrap();
        assert_eq!(saved.record.document.kind, kind);
        assert_eq!(
            saved
                .record
                .items
                .iter()
                .map(|v| v.kind)
                .collect::<Vec<_>>(),
            kinds
        );
        assert_eq!(
            saved.record.items.len(),
            saved.record.page.observations.len()
        );
        assert_eq!(saved.record.page.cycle.admitted, 0);
        f.owner.shutdown().await.unwrap();
    });
}
#[test]
fn acquisition_feed_projects_all_original_entries() {
    shape(
        xml(&entry(
            "urn:owned:acquisition",
            "",
            r#"<link rel="http://opds-spec.org/acquisition/open-access" href="one.epub"/>"#,
        )),
        Opds12DocumentKind::AcquisitionFeed,
        vec![Opds12EntryKind::Acquisition],
    );
}
#[test]
fn navigation_feed_keeps_navigation_kind_and_original_positions() {
    shape(
        xml(&entry(
            "urn:owned:navigation",
            "",
            r#"<link rel="subsection" href="shelf.xml" type="application/atom+xml"/>"#,
        )),
        Opds12DocumentKind::NavigationFeed,
        vec![Opds12EntryKind::Navigation],
    );
}
#[test]
fn mixed_feed_keeps_all_entries_without_silent_filtering() {
    shape(
        xml(&(entry(
            "urn:owned:first",
            "",
            r#"<link rel="http://opds-spec.org/acquisition/open-access" href="one.epub"/>"#,
        ) + &entry(
            "urn:owned:second",
            "",
            r#"<link rel="subsection" href="shelf.xml" type="application/atom+xml"/>"#,
        ))),
        Opds12DocumentKind::MixedFeed,
        vec![Opds12EntryKind::Acquisition, Opds12EntryKind::Navigation],
    );
}
#[test]
fn standalone_entry_retains_its_single_original_position() {
    shape(br#"<entry xmlns="http://www.w3.org/2005/Atom"><id>urn:owned:single</id><link rel="http://opds-spec.org/acquisition/open-access" href="one.epub"/></entry>"#.to_vec(),Opds12DocumentKind::StandaloneEntry,vec![Opds12EntryKind::Acquisition]);
}
#[test]
fn empty_owned_document_projects_zero_items_without_inventing_provider_history() {
    shape(xml(""), Opds12DocumentKind::UnclassifiedFeed, vec![]);
}
