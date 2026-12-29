use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{AcquisitionError, Opds12DocumentInput, Opds12ProjectionInput},
    store::RequestError,
};
#[test]
fn original_xml_projection_replays_after_later_heads_and_disabled_interest_with_keyless_cold_metadata()
 {
    let (f, run) = observed(BODY.to_vec());
    let saved = block_on(async {
        let c = f.owner.client();
        let saved = c
            .project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        let future = c
            .revise_opds12_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                run.configuration.reference.revision.get(),
                configuration("later-config.xml"),
            )
            .await
            .unwrap()
            .configuration
            .reference;
        c.record_supplied_opds12_document(
            f.scope.principal,
            f.scope.library,
            true,
            saved.record.document.reference.revision.get(),
            Opds12DocumentInput::new(
                future,
                SourceUri::from_owned("https://owned.example.test/later-document.xml".into())
                    .unwrap(),
                xml(""),
            )
            .unwrap(),
        )
        .await
        .unwrap();
        c.revise_recurring_interest(
            f.scope.principal,
            f.scope.library,
            true,
            &RecurringInterestKey::parse("interest").unwrap(),
            1,
            &RecurringInterestInput {
                source: f.config.source,
                profile: f.interest.profile.clone(),
                enabled: false,
                discovery: f.interest.discovery,
            },
        )
        .await
        .unwrap();
        let replay = c
            .project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(
            replay.record.document.reference,
            saved.record.document.reference
        );
        assert!(!replay.record.document.current);
        assert_eq!(
            replay.record.page.observations,
            saved.record.page.observations
        );
        saved
    });
    let Fixture {
        root, scope, owner, ..
    } = f;
    block_on(owner.shutdown()).unwrap();
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("retained-owned-projection-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let record = c
            .inspect_opds12_projection(scope.principal, scope.library, true, run.trigger.cycle.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.document.reference, saved.record.document.reference);
        assert!(!record.document.current);
        assert_eq!(record.page.observations, saved.record.page.observations);
        assert!(
            c.project_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap()
            .replayed
        );
        assert_eq!(
            c.resolve_opds12_representation(
                scope.principal,
                scope.library,
                true,
                record.items[0].representations[0]
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        owner.shutdown().await.unwrap();
    });
    assert!(!root.path().join("acquisition.key").exists());
    std::fs::rename(
        root.path().join("retained-owned-projection-key"),
        root.path().join("acquisition.key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let original = owner
            .client()
            .resolve_opds12_representation(
                scope.principal,
                scope.library,
                true,
                saved.record.items[0].representations[0],
            )
            .await
            .unwrap()
            .unwrap();
        assert!(
            original
                .source
                .unwrap()
                .expose_secret()
                .ends_with("/editions/owned.epub")
        );
        owner.shutdown().await.unwrap();
    });
}
#[test]
fn xml_projection_input_domains_are_checked_before_a_closed_owner_queue() {
    let f = projection_fixture();
    let c = f.owner.client();
    let source = f.config.source;
    let scope = f.scope;
    let cycle = block_on(async {
        let c = f.owner.client();
        c.open_discovery_cycle(
            scope.principal,
            scope.library,
            true,
            &taviolo_runtime::persistence::acquisitions::DiscoveryCycleKey::parse(
                "projection-domain",
            )
            .unwrap(),
            n(4),
        )
        .await
        .unwrap()
        .cycle
        .id
    });
    block_on(f.owner.shutdown()).unwrap();
    block_on(async {
        for (revision, count) in [(u64::MAX, 0), (1, 257)] {
            let input = Opds12ProjectionInput {
                cycle,
                document: taviolo_runtime::persistence::acquisitions::Opds12DocumentRef {
                    source,
                    revision: std::num::NonZeroU64::new(revision).unwrap(),
                },
                eligibility: vec![DiscoveryEligibility::Eligible; count],
            };
            assert_eq!(
                c.project_supplied_opds12_document(scope.principal, scope.library, true, input)
                    .await
                    .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidOpds12Projection)
            );
        }
    });
}
