use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, HttpAcquisitionRequest, RecurringHttpItem, SourcePublicationStatus,
        SourceRepresentationRef,
    },
    store::RequestError,
};

fn intent(
    cycle: DiscoveryCycleId,
    representation: SourceRepresentationRef,
) -> RecurringSourceHttpItem {
    RecurringSourceHttpItem {
        cycle,
        representation,
        request_key: AcquisitionKey::parse("original-source-job").unwrap(),
        max_bytes: 1024,
        max_attempts: 2,
    }
}
fn original(cycle: DiscoveryCycleId) -> RecurringSourcePageInput {
    input(cycle, "complete-original-page", 0, "first", 123)
}

#[test]
fn complete_private_tuple_retries_reject_every_changed_axis_and_preserve_original() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(root.path());
    block_on(async {
        let c = owner.client();
        let saved = c
            .record_recurring_source_page(scope.principal, scope.library, true, original(cycle))
            .await
            .unwrap();
        for axis in 0..13 {
            let mut changed = original(cycle);
            match axis {
                0 => changed.adapter = SourceAdapterTag::parse("other-adapter/v1").unwrap(),
                1 => {
                    changed.document =
                        SourceUri::from_owned("https://feed.example.test/other".into()).unwrap()
                }
                2 => changed.continuation = None,
                3 => changed.items[0].publication.raw = Some("another-original-spelling".into()),
                4 => {
                    changed.items[0].representations[0].source =
                        SourceUri::from_owned("https://media.example.test/other".into()).unwrap()
                }
                5 => changed.items[0].representations[0].media_type = None,
                6 => changed.items[0].representations[0].declared_length = Some(987),
                7 => changed.items[0].representations.clear(),
                8 => {
                    changed.items[0].publication.unix_seconds = Some(124);
                    changed.page.items[0].published_at = Some(124);
                }
                9 => {
                    changed.page.items[0].identifier =
                        SourceItemIdentifier::parse("other-provider-id").unwrap()
                }
                10 => changed.page.observed_at += 1,
                11 => changed.page.end = DiscoveryPageEnd::Exhausted,
                _ => changed.page.items[0].eligibility = DiscoveryEligibility::Undetermined,
            }
            assert_eq!(
                c.record_recurring_source_page(scope.principal, scope.library, true, changed)
                    .await,
                Err(RequestError::Operation(
                    AcquisitionError::DiscoveryPageConflict
                )),
                "axis {axis}"
            );
        }
        let replay = c
            .record_recurring_source_page(scope.principal, scope.library, true, original(cycle))
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, saved.record);
    });
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn raw_observation_positions_preserve_representation_order_and_distinct_publication_facts() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(root.path());
    block_on(async {
        let c = owner.client();
        let mut page = original(cycle);
        page.items.clear();
        page.page.items.clear();
        for i in 0..4 {
            let mut next = original(cycle);
            let mut observed = next.page.items.remove(0);
            observed.identifier =
                SourceItemIdentifier::parse(&format!("urn:owned:case-{i}")).unwrap();
            observed.published_at = if i == 2 { Some(0) } else { None };
            let mut material = next.items.remove(0);
            material.publication = match i {
                0 => SourcePublicationInput {
                    raw: None,
                    unix_seconds: None,
                },
                1 => SourcePublicationInput {
                    raw: Some("unknown original date".into()),
                    unix_seconds: None,
                },
                2 => SourcePublicationInput {
                    raw: Some("1970-01-01T00:00:00Z".into()),
                    unix_seconds: Some(0),
                },
                _ => SourcePublicationInput {
                    raw: Some("1969-12-31T23:59:59Z".into()),
                    unix_seconds: Some(-1),
                },
            };
            if i == 0 {
                material.representations.clear();
            }
            if i == 3 {
                material.representations.push(SourceRepresentationInput {
                    source: SourceUri::from_owned(
                        "https://media.example.test/second-rendition".into(),
                    )
                    .unwrap(),
                    media_type: None,
                    declared_length: Some(u64::MAX),
                });
            }
            page.page.items.push(observed);
            page.items.push(material);
        }
        let saved = c
            .record_recurring_source_page(scope.principal, scope.library, true, page)
            .await
            .unwrap();
        assert_eq!(
            saved
                .record
                .items
                .iter()
                .map(|v| v.publication)
                .collect::<Vec<_>>(),
            vec![
                SourcePublicationStatus::Missing,
                SourcePublicationStatus::Unrecognized,
                SourcePublicationStatus::KnownNative,
                SourcePublicationStatus::KnownOutsideNative
            ]
        );
        assert!(saved.record.items[0].representations.is_empty());
        let second = saved.record.items[3].representations[1];
        assert_eq!(second.observation.ordinal.get(), 4);
        assert_eq!(second.ordinal.get(), 2);
        let resolved = c
            .resolve_recurring_source_representation(scope.principal, scope.library, true, second)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.source.expose_secret(),
            "https://media.example.test/second-rendition"
        );
        assert_eq!(resolved.declared_length, Some(u64::MAX));
        assert_eq!(resolved.media_type, None);
        assert!(!format!("{resolved:?}").contains("second-rendition"));
    });
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn source_modes_refuse_plain_page_and_plain_admission_while_legacy_cycles_stay_explicit() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(root.path());
    block_on(async {
        let c = owner.client();
        let saved = c
            .record_recurring_source_page(scope.principal, scope.library, true, original(cycle))
            .await
            .unwrap();
        assert_eq!(
            c.record_recurring_discovery_page(
                scope.principal,
                scope.library,
                true,
                original(cycle).page
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::SourceMaterialInterface
            ))
        );
        let row = &saved.record.page.observations[0];
        let plain = RecurringHttpItem {
            cycle,
            item: row.item,
            identity: row.identity,
            request_key: AcquisitionKey::parse("plain-source-job").unwrap(),
            request: HttpAcquisitionRequest::new(
                SourceUri::from_owned("https://media.example.test/plain".into()).unwrap(),
                1024,
                2,
            )
            .unwrap(),
        };
        assert_eq!(
            c.admit_recurring_http_item(scope.principal, scope.library, true, plain, limits())
                .await,
            Err(RequestError::Operation(
                AcquisitionError::SourceMaterialInterface
            ))
        );
    });
    block_on(owner.shutdown()).unwrap();
    let other = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(other.path());
    block_on(async {
        let c = owner.client();
        c.record_recurring_discovery_page(
            scope.principal,
            scope.library,
            true,
            original(cycle).page,
        )
        .await
        .unwrap();
        assert_eq!(
            c.record_recurring_source_page(scope.principal, scope.library, true, original(cycle))
                .await,
            Err(RequestError::Operation(
                AcquisitionError::SourceMaterialInterface
            ))
        );
    });
    block_on(owner.shutdown()).unwrap();
    assert!(!other.path().join("acquisition.key").exists());
}

#[test]
fn stale_choice_is_inspectable_but_fresh_admission_requires_current_observation() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(root.path());
    block_on(async {
        let c = owner.client();
        let first = c
            .record_recurring_source_page(scope.principal, scope.library, true, original(cycle))
            .await
            .unwrap();
        let current = c
            .record_recurring_source_page(
                scope.principal,
                scope.library,
                true,
                input(cycle, "new-observation", 1, "second", 124),
            )
            .await
            .unwrap();
        let old_ref = first.record.items[0].representations[0];
        assert!(
            c.resolve_recurring_source_representation(
                scope.principal,
                scope.library,
                true,
                old_ref
            )
            .await
            .unwrap()
            .is_some()
        );
        assert_eq!(
            c.admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                intent(cycle, old_ref),
                limits()
            )
            .await,
            Err(RequestError::Operation(
                AcquisitionError::SourceRepresentationStale
            ))
        );
        let new_ref = current.record.items[0].representations[0];
        let accepted = c
            .admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                intent(cycle, new_ref),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(accepted.admission.charge.ordinal.get(), 1);
        assert_eq!(accepted.admission.charge.observation, new_ref.observation);
    });
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn original_source_charge_survives_cancellation_disable_closure_and_stricter_limits_without_refund()
{
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, interest, cycle) = fixture(root.path());
    block_on(async {
        let c = owner.client();
        let saved = c
            .record_recurring_source_page(scope.principal, scope.library, true, original(cycle))
            .await
            .unwrap();
        let reference = saved.record.items[0].representations[0];
        let accepted = c
            .admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                intent(cycle, reference),
                limits(),
            )
            .await
            .unwrap();
        c.cancel_acquisition(
            scope.principal,
            scope.library,
            true,
            accepted.admission.record.id,
        )
        .await
        .unwrap();
        let later = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("newer-source-observation-cycle").unwrap(),
                n(4),
            )
            .await
            .unwrap()
            .cycle
            .id;
        bind(&c, scope, interest, later).await;
        c.record_recurring_source_page(
            scope.principal,
            scope.library,
            true,
            input(
                later,
                "newer-material-observation",
                0,
                "newer-private-location",
                124,
            ),
        )
        .await
        .unwrap();
        let desired = c
            .inspect_recurring_interest(scope.principal, scope.library, true, interest, 1)
            .await
            .unwrap()
            .unwrap();
        c.revise_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &RecurringInterestKey::parse("source-material-interest").unwrap(),
            1,
            &RecurringInterestInput {
                source: desired.interest.source,
                profile: desired.profile,
                enabled: false,
                discovery: desired.discovery,
            },
        )
        .await
        .unwrap();
        c.close_discovery_cycle(scope.principal, scope.library, true, cycle)
            .await
            .unwrap();
        let mut hard = limits();
        hard.max_pending = n(1);
        hard.parallelism_ceiling = NonZeroU16::MIN;
        hard.discovery_bounds.max_recurring_items = 1;
        let replay = c
            .admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                intent(cycle, reference),
                hard,
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, accepted.admission.charge);
        assert_eq!(
            replay.admission.record.snapshot.state,
            taviolo_core::jobs::JobState::Cancelled
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            1
        );
        let mut changed = intent(cycle, reference);
        changed.max_bytes += 1;
        assert_eq!(
            c.admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                changed,
                limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Conflict))
        );
        let mut changed = intent(cycle, reference);
        changed.request_key = AcquisitionKey::parse("different-original-key").unwrap();
        assert_eq!(
            c.admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                changed,
                limits()
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::CycleConflict))
        );
    });
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn copied_source_metadata_remains_available_after_owned_key_loss_while_private_reads_and_replay_require_it()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(root.path());
    let saved = block_on(owner.client().record_recurring_source_page(
        scope.principal,
        scope.library,
        true,
        original(cycle),
    ))
    .unwrap();
    let reference = saved.record.items[0].representations[0];
    let accepted = block_on(owner.client().admit_recurring_source_http_item(
        scope.principal,
        scope.library,
        true,
        intent(cycle, reference),
        limits(),
    ))
    .unwrap();
    block_on(owner.shutdown()).unwrap();
    std::fs::rename(
        root.path().join("acquisition.key"),
        root.path().join("retained-owned-fixture-key"),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let read = c
            .inspect_recurring_source_page(
                scope.principal,
                scope.library,
                true,
                saved.record.page.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read.items, saved.record.items);
        assert_eq!(
            read.page.candidates[0].cycle_admission,
            Some(accepted.admission.charge)
        );
        assert_eq!(
            c.resolve_recurring_source_representation(
                scope.principal,
                scope.library,
                true,
                reference
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        assert_eq!(
            c.admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                intent(cycle, reference),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::KeyUnavailable)
        );
        c.revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.inspect_recurring_source_page(
                scope.principal,
                scope.library,
                true,
                saved.record.page.reference
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
    });
    block_on(owner.shutdown()).unwrap();
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn malformed_complete_input_and_oversize_serialized_values_fail_before_a_closed_queue_or_key_effect()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(root.path());
    let c = owner.client();
    block_on(owner.shutdown()).unwrap();
    block_on(async {
        for axis in 0..8 {
            let mut changed = original(cycle);
            match axis {
                0 => changed.items.clear(),
                1 => changed.items[0].publication.raw = Some("x".repeat(4097)),
                2 => changed.items[0].publication.raw = None,
                3 => changed.items[0].publication.unix_seconds = Some(124),
                4 => changed.items[0].representations[0].media_type = Some("x".repeat(513)),
                5 => changed.items[0].representations[0].media_type = Some("audio/\nowned".into()),
                6 => {
                    for _ in 0..17 {
                        changed.items[0]
                            .representations
                            .push(SourceRepresentationInput {
                                source: SourceUri::from_owned(
                                    "https://media.example.test/bounded".into(),
                                )
                                .unwrap(),
                                media_type: None,
                                declared_length: None,
                            });
                    }
                }
                _ => {
                    changed.items[0].representations.clear();
                    for i in 0..16 {
                        changed.items[0]
                            .representations
                            .push(SourceRepresentationInput {
                                source: SourceUri::from_owned(format!(
                                    "https://media.example.test/{i}?{}",
                                    "x".repeat(4000)
                                ))
                                .unwrap(),
                                media_type: None,
                                declared_length: None,
                            });
                    }
                }
            }
            assert_eq!(
                c.record_recurring_source_page(scope.principal, scope.library, true, changed)
                    .await
                    .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidSourceMaterial),
                "axis {axis}"
            );
        }
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn fresh_capacity_policy_and_enable_limits_do_not_spend_a_source_charge_on_refusal() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, interest, cycle) = fixture(root.path());
    block_on(async {
        let c = owner.client();
        let mut page = original(cycle);
        let mut second = original(cycle);
        second.page.items[0].identifier = SourceItemIdentifier::parse("second-owned-item").unwrap();
        page.page.items.push(second.page.items.remove(0));
        page.items.push(second.items.remove(0));
        let saved = c
            .record_recurring_source_page(scope.principal, scope.library, true, page)
            .await
            .unwrap();
        let first = saved.record.items[0].representations[0];
        let second = saved.record.items[1].representations[0];
        c.admit_recurring_source_http_item(
            scope.principal,
            scope.library,
            true,
            intent(cycle, first),
            limits(),
        )
        .await
        .unwrap();
        let make = || {
            let mut request = intent(cycle, second);
            request.request_key = AcquisitionKey::parse("second-source-job").unwrap();
            request
        };
        for axis in 0..3 {
            let mut hard = limits();
            match axis {
                0 => hard.max_pending = n(1),
                1 => hard.parallelism_ceiling = NonZeroU16::MIN,
                _ => hard.discovery_bounds.max_recurring_items = 1,
            }
            let error = c
                .admit_recurring_source_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    make(),
                    hard,
                )
                .await
                .unwrap_err();
            assert_eq!(
                error,
                RequestError::Operation(if axis == 0 {
                    AcquisitionError::Capacity
                } else {
                    AcquisitionError::InvalidRecurringPolicy
                })
            );
        }
        let desired = c
            .inspect_recurring_interest(scope.principal, scope.library, true, interest, 1)
            .await
            .unwrap()
            .unwrap();
        let key = RecurringInterestKey::parse("source-material-interest").unwrap();
        let mut revision = RecurringInterestInput {
            source: desired.interest.source,
            profile: desired.profile,
            enabled: false,
            discovery: desired.discovery,
        };
        c.revise_recurring_interest(scope.principal, scope.library, true, &key, 1, &revision)
            .await
            .unwrap();
        assert_eq!(
            c.admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                make(),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::RecurringInterestDisabled)
        );
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            1
        );
        assert!(
            c.inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                interest,
                saved.record.page.observations[1].item
            )
            .await
            .unwrap()
            .unwrap()
            .admission
            .is_none()
        );
        revision.enabled = true;
        c.revise_recurring_interest(scope.principal, scope.library, true, &key, 2, &revision)
            .await
            .unwrap();
        let admitted = c
            .admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                make(),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(admitted.admission.charge.ordinal.get(), 2);
    });
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn representation_choice_is_explicit_and_an_original_job_cannot_be_retargeted() {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(root.path());
    block_on(async {
        let c = owner.client();
        let mut page = original(cycle);
        page.items[0]
            .representations
            .push(SourceRepresentationInput {
                source: SourceUri::from_owned(
                    "https://media.example.test/alternative-choice".into(),
                )
                .unwrap(),
                media_type: Some("audio/ogg".into()),
                declared_length: Some(9),
            });
        let saved = c
            .record_recurring_source_page(scope.principal, scope.library, true, page)
            .await
            .unwrap();
        let a = saved.record.items[0].representations[0];
        let b = saved.record.items[0].representations[1];
        let accepted = c
            .admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                intent(cycle, b),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(accepted.representation, b);
        assert_eq!(
            c.admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                intent(cycle, a),
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleConflict)
        );
        let replay = c
            .admit_recurring_source_http_item(
                scope.principal,
                scope.library,
                true,
                intent(cycle, b),
                limits(),
            )
            .await
            .unwrap();
        assert_eq!(replay.admission.charge, accepted.admission.charge);
        assert!(replay.admission.replayed);
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            1
        );
    });
    block_on(owner.shutdown()).unwrap();
}

#[test]
fn source_reference_and_http_bounds_and_aggregate_serialization_fail_before_a_closed_queue() {
    use std::num::NonZeroU64;
    use taviolo_runtime::persistence::acquisitions::{DiscoveryPageRef, RecurringObservationRef};
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _, cycle) = fixture(root.path());
    let c = owner.client();
    block_on(owner.shutdown()).unwrap();
    block_on(async {
        let reference = SourceRepresentationRef {
            observation: RecurringObservationRef {
                page: DiscoveryPageRef {
                    cycle,
                    sequence: NonZeroU64::MIN,
                },
                ordinal: NonZeroU16::MIN,
            },
            ordinal: NonZeroU8::MIN,
        };
        for axis in 0..7 {
            let mut request = intent(cycle, reference);
            match axis {
                0 => request.max_bytes = 0,
                1 => request.max_bytes = i64::MAX as u64 + 1,
                2 => request.max_attempts = 0,
                3 => request.max_attempts = 65536,
                4 => request.representation.ordinal = NonZeroU8::new(17).unwrap(),
                5 => request.representation.observation.ordinal = NonZeroU16::new(257).unwrap(),
                _ => {
                    request.representation.observation.page.sequence =
                        NonZeroU64::new(i64::MAX as u64 + 1).unwrap()
                }
            }
            assert_eq!(
                c.admit_recurring_source_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    request,
                    limits()
                )
                .await
                .unwrap_err(),
                RequestError::Operation(if axis < 4 {
                    AcquisitionError::InvalidLimits
                } else {
                    AcquisitionError::InvalidSourceMaterial
                })
            );
        }
        for escaped in [false, true] {
            let mut page = original(cycle);
            page.items.clear();
            page.page.items.clear();
            for i in 0..256 {
                let mut next = original(cycle);
                next.page.items[0].identifier =
                    SourceItemIdentifier::parse(&format!("aggregate-owned-item-{i}")).unwrap();
                next.items[0].publication.raw = Some(if escaped {
                    "\n".repeat(4096)
                } else {
                    "x".repeat(4096)
                });
                page.page.items.push(next.page.items.remove(0));
                page.items.push(next.items.remove(0));
            }
            assert_eq!(
                c.record_recurring_source_page(scope.principal, scope.library, true, page)
                    .await
                    .unwrap_err(),
                RequestError::Operation(AcquisitionError::InvalidSourceMaterial)
            );
        }
    });
    assert!(!root.path().join("acquisition.key").exists());
}

#[test]
fn maximum_dense_raw_page_and_representation_count_and_empty_document_are_accepted_without_truncation()
 {
    for entries in [0, 256] {
        let root = tempfile::tempdir().unwrap();
        let (scope, owner, _, cycle) = fixture(root.path());
        block_on(async {
            let c = owner.client();
            let mut page = original(cycle);
            page.items.clear();
            page.page.items.clear();
            for i in 0..entries {
                let mut next = original(cycle);
                next.page.items[0].identifier =
                    SourceItemIdentifier::parse(&format!("maximum-owned-item-{i}")).unwrap();
                if i == 255 {
                    next.items[0].representations.clear();
                    for j in 0..16 {
                        next.items[0]
                            .representations
                            .push(SourceRepresentationInput {
                                source: SourceUri::from_owned(format!(
                                    "https://media.example.test/choice-{j}"
                                ))
                                .unwrap(),
                                media_type: None,
                                declared_length: None,
                            });
                    }
                }
                page.page.items.push(next.page.items.remove(0));
                page.items.push(next.items.remove(0));
            }
            let saved = c
                .record_recurring_source_page(scope.principal, scope.library, true, page)
                .await
                .unwrap();
            assert_eq!(saved.record.items.len(), entries);
            assert_eq!(saved.record.page.observations.len(), entries);
            if entries == 256 {
                assert_eq!(saved.record.items[255].representations.len(), 16);
                let reference = saved.record.items[255].representations[15];
                let resolved = c
                    .resolve_recurring_source_representation(
                        scope.principal,
                        scope.library,
                        true,
                        reference,
                    )
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    resolved.source.expose_secret(),
                    "https://media.example.test/choice-15"
                );
            }
            assert_eq!(saved.record.page.cycle.admitted, 0);
        });
        block_on(owner.shutdown()).unwrap();
    }
}
