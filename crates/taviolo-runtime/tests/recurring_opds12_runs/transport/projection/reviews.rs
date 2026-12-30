//! Explicit host decisions retain original XML and use registered source provenance.
use super::*;
use taviolo_runtime::{
    adapters::sources::opds::OpdsIdentity,
    persistence::{
        acquisitions::{
            Opds12IdentityReviewInput, Opds12OriginalIdentityKind,
            Opds12ProjectedIdentityResolution,
        },
        catalogue::SourceItemIdentifier,
    },
};

#[test]
fn explicit_xml_identity_reviews_keep_original_missing_fields_and_whole_entry_positions_without_partial_pages_or_jobs()
 {
    let original = xml(
        r#"<entry><link rel="http://opds-spec.org/acquisition/open-access" href="original-one.epub"/></entry><entry><id> urn:owned:unsupported </id><link rel="http://opds-spec.org/acquisition/open-access" href="original-two.epub"/></entry>"#,
    );
    let bytes = original.clone();
    let network = HttpFixture::new(move |_| {
        Reply::Raw(response(
            200,
            "Content-Type: application/atom+xml\r\n",
            &bytes,
        ))
    });
    let origin = format!("http://owned-xml-review.test:{}", network.address.port());
    let (f, run, observation) = prepare_projection(
        &format!("{origin}/original.xml"),
        Opds12RunFailureDisposition::Fail,
    );
    let identities = block_on(async {
        let c = f.owner.client();
        let mut result = Vec::new();
        for identifier in ["URN:Owned:Known:α", "urn:owned:known:two"] {
            result.push(
                c.register_source_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.config.source,
                    &SourceItemIdentifier::parse(identifier).unwrap(),
                )
                .await
                .unwrap(),
            );
        }
        result
    });
    let http = source(&origin, network.address);
    let observed = http.observe_opds12_run(&f.owner, observation).unwrap();
    http.shutdown().unwrap();
    assert_eq!(network.requests().len(), 1);
    network.close();
    let input = |index: usize| Opds12IdentityReviewInput {
        run: run.id,
        entry: NonZeroU16::new(index as u16 + 1).unwrap(),
        identity: identities[index].identity.id,
    };
    let principal = f.scope.principal;
    let library = f.scope.library;
    let projected = block_on(async {
        let c = f.owner.client();
        assert!(
            c.project_recurring_opds12_run(
                principal,
                library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible; 2]
            )
            .await
            .is_err()
        );
        let first = c
            .review_recurring_opds12_identity(principal, library, true, input(0))
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(
            first.record.original_kind,
            Opds12OriginalIdentityKind::Missing
        );
        assert_eq!(first.record.identity, identities[0].identity);
        assert_eq!(first.record.document.reference, observed.document.reference);
        assert!(
            c.inspect_opds12_projection(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.project_recurring_opds12_run(
                principal,
                library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible; 2]
            )
            .await
            .is_err()
        );
        assert!(
            c.inspect_opds12_projection(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.list_http_acquisitions(principal, library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
        let second = c
            .review_recurring_opds12_identity(principal, library, true, input(1))
            .await
            .unwrap();
        assert!(!second.replayed);
        assert_eq!(
            second.record.original_kind,
            Opds12OriginalIdentityKind::Unsupported
        );
        let raw = c
            .resolve_opds12_document(principal, library, true, observed.document.reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(raw.private_bytes(), original);
        assert_eq!(
            raw.observation().entries()[0].identity(),
            &OpdsIdentity::Missing
        );
        assert_eq!(
            raw.observation().entries()[1].identity(),
            &OpdsIdentity::Unsupported
        );
        let saved = c
            .project_recurring_opds12_run(
                principal,
                library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible; 2],
            )
            .await
            .unwrap();
        assert!(!saved.replayed);
        assert_eq!(saved.record.items.len(), 2);
        assert_eq!(saved.record.page.observations.len(), 2);
        for (index, item) in saved.record.items.iter().enumerate() {
            let observed = &saved.record.page.observations[index];
            assert_eq!(observed.item, identities[index].item.id);
            assert_eq!(observed.identity, identities[index].identity.id);
            assert_eq!(observed.identifier, identities[index].identity.identifier);
            assert_eq!(observed.published_at, None);
            let Opds12ProjectedIdentityResolution::Reviewed(review) = &item.identity_resolution
            else {
                panic!("explicit XML review provenance missing")
            };
            assert_eq!(review.identity, identities[index].identity);
            let link = c
                .resolve_opds12_representation(principal, library, true, item.representations[0])
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                link.source.unwrap().expose_secret(),
                format!(
                    "{origin}/editions/original-{}.epub",
                    if index == 0 { "one" } else { "two" }
                )
            );
        }
        assert!(
            c.list_http_acquisitions(principal, library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
        saved.record
    });
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert_eq!(
            c.inspect_opds12_projection(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .unwrap(),
            projected
        );
        for index in 0..2 {
            assert!(
                c.review_recurring_opds12_identity(principal, library, true, input(index))
                    .await
                    .unwrap()
                    .replayed
            );
        }
        owner.shutdown().await.unwrap();
    });
}

fn missing_xml() -> Vec<u8> {
    xml(
        r#"<entry><link rel="http://opds-spec.org/acquisition/open-access" href="owned.epub"/></entry>"#,
    )
}

#[test]
fn reviewed_xml_identity_requires_actual_original_source_provenance_and_an_original_unresolved_location_and_changed_decisions_conflict()
 {
    let (f, run) = observed(missing_xml());
    block_on(async {
        let c = f.owner.client();
        let other = c
            .register_discovery_source(
                f.scope.principal,
                f.scope.library,
                true,
                &DiscoverySourceNamespace::parse("opds12-runs-account").unwrap(),
                &DiscoverySourceIdentifier::parse("other-owned-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let identifier =
            SourceItemIdentifier::parse("urn:owned:known-but-only-other-source").unwrap();
        let known = c
            .register_source_item(f.scope.principal, f.scope.library, true, other, &identifier)
            .await
            .unwrap();
        let input = Opds12IdentityReviewInput {
            run: run.id,

            entry: NonZeroU16::MIN,
            identity: known.identity.id,
        };
        // A shared namespace is not provenance for the actual observed source.
        assert!(
            c.review_recurring_opds12_identity(f.scope.principal, f.scope.library, true, input)
                .await
                .is_err()
        );
        let actual = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &identifier,
            )
            .await
            .unwrap();
        assert_eq!(actual.identity, known.identity);
        for location in [
            Opds12IdentityReviewInput {
                entry: NonZeroU16::new(257).unwrap(),
                ..input
            },
            Opds12IdentityReviewInput {
                entry: NonZeroU16::new(2).unwrap(),
                ..input
            },
        ] {
            assert!(
                c.review_recurring_opds12_identity(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    location
                )
                .await
                .is_err()
            );
        }
        assert!(
            c.review_recurring_opds12_identity(f.scope.principal, f.scope.library, false, input)
                .await
                .is_err()
        );
        let saved = c
            .review_recurring_opds12_identity(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap();
        assert!(!saved.replayed);
        let replacement = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:other-known-identity").unwrap(),
            )
            .await
            .unwrap();
        assert!(
            c.review_recurring_opds12_identity(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12IdentityReviewInput {
                    identity: replacement.identity.id,
                    ..input
                }
            )
            .await
            .is_err()
        );
        assert_eq!(
            c.review_recurring_opds12_identity(f.scope.principal, f.scope.library, true, input)
                .await
                .unwrap()
                .record,
            saved.record
        );
        assert!(
            c.inspect_opds12_projection(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        f.owner.shutdown().await.unwrap();
    });
    let (f, run) = observed(BODY.to_vec());
    block_on(async {
        let c = f.owner.client();
        let known = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:book1").unwrap(),
            )
            .await
            .unwrap();
        assert!(
            c.review_recurring_opds12_identity(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12IdentityReviewInput {
                    run: run.id,

                    entry: NonZeroU16::MIN,
                    identity: known.identity.id
                }
            )
            .await
            .is_err()
        );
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
        assert_eq!(
            saved.record.items[0].identity_resolution,
            Opds12ProjectedIdentityResolution::Original
        );
        f.owner.shutdown().await.unwrap();
    });
}
#[test]
fn exact_xml_review_metadata_replays_without_the_private_key_but_original_link_resolution_still_requires_it()
 {
    let (f, run) = observed(missing_xml());
    let input = block_on(async {
        let c = f.owner.client();
        let identity = c
            .register_source_item(
                f.scope.principal,
                f.scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:keyless-review").unwrap(),
            )
            .await
            .unwrap()
            .identity
            .id;
        let input = Opds12IdentityReviewInput {
            run: run.id,

            entry: NonZeroU16::MIN,
            identity,
        };
        c.review_recurring_opds12_identity(f.scope.principal, f.scope.library, true, input)
            .await
            .unwrap();
        input
    });
    let projected = block_on(f.owner.client().project_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        run.id,
        vec![DiscoveryEligibility::Eligible],
    ))
    .unwrap()
    .record;
    let principal = f.scope.principal;
    let library = f.scope.library;
    block_on(f.owner.shutdown()).unwrap();
    let key = f.root.path().join("acquisition.key");
    let original_key = std::fs::read(&key).unwrap();
    let held_key = key.with_file_name("owned-review-key-backup");
    std::fs::rename(&key, &held_key).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        assert!(
            c.review_recurring_opds12_identity(principal, library, true, input)
                .await
                .unwrap()
                .replayed
        );
        assert_eq!(
            c.inspect_opds12_projection(principal, library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .unwrap(),
            projected
        );
        assert!(
            c.resolve_opds12_representation(
                principal,
                library,
                true,
                projected.items[0].representations[0]
            )
            .await
            .is_err()
        );
        assert!(!key.exists());
        owner.shutdown().await.unwrap();
    });
    std::fs::rename(&held_key, &key).unwrap();
    assert_eq!(std::fs::read(&key).unwrap(), original_key);
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        assert!(
            owner
                .client()
                .resolve_opds12_representation(
                    principal,
                    library,
                    true,
                    projected.items[0].representations[0]
                )
                .await
                .unwrap()
                .unwrap()
                .source
                .is_some()
        );
        owner.shutdown().await.unwrap();
    });
}

#[path = "reviews/native.rs"]
mod native;

#[test]
fn current_grants_gate_xml_review_replay_and_disabled_interest_blocks_only_new_decisions() {
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let (f, run) = observed(xml(
        r#"<entry><link rel="http://opds-spec.org/acquisition/open-access" href="one.epub"/></entry><entry><link rel="http://opds-spec.org/acquisition/open-access" href="two.epub"/></entry>"#,
    ));
    block_on(async {
        let c = f.owner.client();
        let scope = f.scope;
        let identity = c
            .register_source_item(
                scope.principal,
                scope.library,
                true,
                f.config.source,
                &SourceItemIdentifier::parse("urn:owned:current-xml-review").unwrap(),
            )
            .await
            .unwrap()
            .identity
            .id;
        let input = Opds12IdentityReviewInput {
            run: run.id,
            entry: NonZeroU16::MIN,
            identity,
        };
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.review_recurring_opds12_identity(scope.principal, scope.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let saved = c
            .review_recurring_opds12_identity(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(!saved.replayed);
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.review_recurring_opds12_identity(scope.principal, scope.library, true, input)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        c.revise_recurring_interest(
            scope.principal,
            scope.library,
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
            .review_recurring_opds12_identity(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, saved.record);
        let second = Opds12IdentityReviewInput {
            entry: NonZeroU16::new(2).unwrap(),
            ..input
        };
        assert_eq!(
            c.review_recurring_opds12_identity(scope.principal, scope.library, true, second)
                .await
                .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        c.revise_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &RecurringInterestKey::parse("interest").unwrap(),
            2,
            &RecurringInterestInput {
                source: f.config.source,
                profile: f.interest.profile.clone(),
                enabled: true,
                discovery: f.interest.discovery,
            },
        )
        .await
        .unwrap();
        assert!(
            !c.review_recurring_opds12_identity(scope.principal, scope.library, true, second)
                .await
                .unwrap()
                .replayed
        );
        assert!(
            c.inspect_opds12_projection(scope.principal, scope.library, true, run.trigger.cycle.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            c.list_http_acquisitions(scope.principal, scope.library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
        f.owner.shutdown().await.unwrap();
    });
}

#[path = "reviews/transfer.rs"]
mod transfer;
