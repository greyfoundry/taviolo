use super::*;
use taviolo_runtime::adapters::sources::opds::{Opds12EntryKind, Opds12LengthState};
use taviolo_runtime::persistence::acquisitions::{
    DiscoveryCycleKey, Opds12DocumentInput, Opds12ProjectionInput, Opds12PublicationStatus,
    RecurringCyclePolicyInput, RecurringCyclePurpose,
};
pub(super) fn prepare_supplied(bytes: Vec<u8>) -> (Fixture, Opds12ProjectionInput) {
    let f = projection_fixture();
    let input = block_on(async {
        let c = f.owner.client();
        let cycle = c
            .open_discovery_cycle(
                f.scope.principal,
                f.scope.library,
                true,
                &DiscoveryCycleKey::parse("owned-supplied-xml").unwrap(),
                n(4),
            )
            .await
            .unwrap()
            .cycle;
        c.bind_recurring_cycle_policy(
            f.scope.principal,
            f.scope.library,
            true,
            RecurringCyclePolicyInput {
                cycle: cycle.id,
                interest: f.interest.interest.id,
                revision: 1,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: f.context,
            },
        )
        .await
        .unwrap();
        let saved = c
            .record_supplied_opds12_document(
                f.scope.principal,
                f.scope.library,
                true,
                0,
                Opds12DocumentInput::new(
                    f.config,
                    SourceUri::from_owned("https://owned.example.test/actual.xml".into()).unwrap(),
                    bytes,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        Opds12ProjectionInput {
            cycle: cycle.id,
            document: saved.document.reference,
            eligibility: vec![DiscoveryEligibility::Eligible; usize::from(saved.document.entries)],
        }
    });
    (f, input)
}
#[test]
fn supplied_xml_projection_preserves_all_original_kinds_order_dates_and_link_observations() {
    let entries=[
        entry("urn:owned:date-only","<published>2026-12-01</published>",r#"<link rel="http://opds-spec.org/acquisition/open-access" href="one.epub" type="application/epub+zip" length="42"/><link rel="http://opds-spec.org/acquisition/sample" href="sample.epub" length="unknown"/>"#),
        entry("urn:owned:negative","<published>1969-12-31T23:59:59Z</published>",r#"<link rel="subsection" href="shelf.xml" type="application/atom+xml"/>"#),
        entry("urn:owned:unknown","<published>date unknown</published>",r#"<link href="notes.html"/>"#),
        entry("urn:owned:missing","",r#"<link rel="http://opds-spec.org/acquisition/buy" href="buy"/>"#),
        entry("urn:owned:known","<published>2026-12-28T03:00:00+03:00</published>",r#"<link rel="http://opds-spec.org/acquisition/open-access" href="two.pdf"/>"#),
    ].join("");
    let (f, mut input) = prepare_supplied(xml(&entries));
    input.eligibility = vec![
        DiscoveryEligibility::Eligible,
        DiscoveryEligibility::Undetermined,
        DiscoveryEligibility::Ineligible,
        DiscoveryEligibility::Eligible,
        DiscoveryEligibility::Eligible,
    ];
    block_on(async {
        let c = f.owner.client();
        let saved = c
            .project_supplied_opds12_document(
                f.scope.principal,
                f.scope.library,
                true,
                input.clone(),
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.record.items.len(), 5);
        assert_eq!(
            saved
                .record
                .page
                .observations
                .iter()
                .map(|v| v.eligibility)
                .collect::<Vec<_>>(),
            input.eligibility
        );
        assert_eq!(
            saved
                .record
                .items
                .iter()
                .map(|v| v.publication)
                .collect::<Vec<_>>(),
            vec![
                Opds12PublicationStatus::DateOnly,
                Opds12PublicationStatus::KnownOutsideNative,
                Opds12PublicationStatus::Unrecognized,
                Opds12PublicationStatus::Missing,
                Opds12PublicationStatus::KnownNative
            ]
        );
        assert_eq!(saved.record.items[0].kind, Opds12EntryKind::Acquisition);
        assert_eq!(saved.record.items[1].kind, Opds12EntryKind::Navigation);
        assert_eq!(saved.record.items[2].kind, Opds12EntryKind::Unclassified);
        assert_eq!(
            saved
                .record
                .page
                .observations
                .iter()
                .map(|v| v.published_at)
                .collect::<Vec<_>>(),
            vec![None, None, None, None, Some(1_798_416_000)]
        );
        assert_eq!(
            saved.record.page.observations[0]
                .identifier
                .expose_identifier(),
            "urn:owned:date-only"
        );
        assert_eq!(saved.record.items[0].representations.len(), 2);
        let direct = c
            .resolve_opds12_representation(
                f.scope.principal,
                f.scope.library,
                true,
                saved.record.items[0].representations[0],
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            direct.source.unwrap().expose_secret(),
            "https://owned.example.test/editions/one.epub"
        );
        assert_eq!(direct.length, Opds12LengthState::Declared(42));
        let preview = c
            .resolve_opds12_representation(
                f.scope.principal,
                f.scope.library,
                true,
                saved.record.items[0].representations[1],
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            preview.kind,
            taviolo_runtime::adapters::sources::opds::OpdsLinkKind::Preview
        );
        assert_eq!(preview.length, Opds12LengthState::Unrecognized);
        assert_eq!(saved.record.page.cycle.admitted, 0);
        assert!(
            c.project_supplied_opds12_document(
                f.scope.principal,
                f.scope.library,
                true,
                input.clone()
            )
            .await
            .unwrap()
            .replayed
        );
        let mut changed = input;
        changed.eligibility[1] = DiscoveryEligibility::Eligible;
        assert_eq!(c.project_supplied_opds12_document(f.scope.principal,f.scope.library,true,changed).await.unwrap_err(),taviolo_runtime::persistence::store::RequestError::Operation(taviolo_runtime::persistence::acquisitions::AcquisitionError::Opds12ProjectionConflict));
        f.owner.shutdown().await.unwrap();
    });
}
#[test]
fn supplied_empty_xml_projects_one_complete_zero_entry_native_page_without_capture() {
    let (f, input) = prepare_supplied(xml(""));
    block_on(async {
        let c = f.owner.client();
        let saved = c
            .project_supplied_opds12_document(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap();
        assert!(saved.record.items.is_empty());
        assert!(saved.record.page.observations.is_empty());
        assert_eq!(saved.record.page.cycle.admitted, 0);
        f.owner.shutdown().await.unwrap();
    });
}
