use super::super::projection::{entry, observed, xml};
use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionKey, DiscoveryCycleId, DiscoveryEligibility, Opds12IdentityReviewInput,
        Opds12ProjectedIdentityResolution, Opds12ProjectionRecord, Opds12RepresentationRef,
        PendingOpds12Claim, RecurringOpds12HttpItem,
    },
    catalogue::SourceItemIdentifier,
};

fn admission_limits() -> taviolo_runtime::persistence::acquisitions::RecurringAdmissionLimits {
    taviolo_runtime::persistence::acquisitions::RecurringAdmissionLimits {
        max_pending: n(16),
        discovery_bounds: context().discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}

pub(super) fn capture(
    cycle: DiscoveryCycleId,
    reference: Opds12RepresentationRef,
    key: &str,
) -> RecurringOpds12HttpItem {
    RecurringOpds12HttpItem {
        cycle,
        representation: reference,
        request_key: AcquisitionKey::parse(key).unwrap(),
        max_bytes: 4096,
        max_attempts: 2,
    }
}
fn six_candidates() -> (
    Fixture,
    taviolo_runtime::persistence::acquisitions::RecurringOpds12RunRecord,
    Opds12ProjectionRecord,
) {
    let link = r#"<link rel="http://opds-spec.org/acquisition/open-access" href="owned.epub" length="9999999"/>"#;
    let mut entries =
        format!("<entry>{link}</entry><entry><id> urn:owned:unsupported </id>{link}</entry>");
    for i in 2..6 {
        entries += &entry(&format!("urn:owned:pending:{i}"), "", link);
    }
    let (f, run) = observed(xml(&entries));
    let record = block_on(async {
        let c = f.owner.client();
        for i in 0..2 {
            let identity = c
                .register_source_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.config.source,
                    &SourceItemIdentifier::parse(&format!("urn:owned:reviewed-pending:{i}"))
                        .unwrap(),
                )
                .await
                .unwrap()
                .identity
                .id;
            c.review_recurring_opds12_identity(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12IdentityReviewInput {
                    run: run.id,
                    entry: NonZeroU16::new(i + 1).unwrap(),
                    identity,
                },
            )
            .await
            .unwrap();
        }
        c.project_recurring_opds12_run(
            f.scope.principal,
            f.scope.library,
            true,
            run.id,
            vec![DiscoveryEligibility::Eligible; 6],
        )
        .await
        .unwrap()
        .record
    });
    assert!(record.items[..2].iter().all(|i| matches!(
        i.identity_resolution,
        Opds12ProjectedIdentityResolution::Reviewed(_)
    )));
    assert!(
        record.items[2..]
            .iter()
            .all(|i| i.identity_resolution == Opds12ProjectedIdentityResolution::Original)
    );
    (f, run, record)
}
pub(super) fn plan_claim(
    f: &Fixture,
    original: &taviolo_runtime::persistence::acquisitions::RecurringOpds12RunRecord,
    previous_tick: u64,
) -> PendingOpds12Claim {
    block_on(async {
        let c = f.owner.client();
        let planned = c
            .plan_next_recurring_opds12_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringOpds12RunInput {
                    previous: Some(IntervalSchedulePosition {
                        reference: f.schedule.reference,
                        tick: previous_tick,
                    }),
                    observed_at: 160 + previous_tick as i64 * 60,
                    configuration: original.configuration.reference,
                    ..f.input(160)
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(planned.record.mode, Opds12RunMode::PendingDrain);
        let PendingOpds12ClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_pending_drain(
                f.scope.principal,
                f.scope.library,
                true,
                planned.record.id,
                PendingOpds12ClaimLimits {
                    max_active: NonZeroU16::MIN,
                    lease_seconds: NonZeroU16::new(600).unwrap(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("pending claim missing");
        };
        *claim
    })
}

#[test]
fn retained_original_xml_six_candidates_drain_four_then_two_without_rediscovery_or_rewriting_review_provenance()
 {
    let (f, original, projection) = six_candidates();
    let first = plan_claim(&f, &original, 0);
    let mut run = PendingOpds12Run::begin(
        &f.owner,
        PendingOpds12ExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: first.lease,
            on_failure: Opds12RunFailureDisposition::Fail,
        },
    )
    .unwrap();
    assert!(run.try_finish().unwrap().is_none());
    let mut charges = Vec::new();
    for (i, item) in projection.items[..4].iter().enumerate() {
        let saved = run
            .admit(
                capture(
                    first.record.trigger.cycle.id,
                    item.representations[0],
                    &format!("owned-pending-{i}"),
                ),
                admission_limits(),
            )
            .unwrap();
        assert!(!saved.admission.replayed);
        assert_eq!(saved.admission.charge.cycle, first.record.trigger.cycle.id);
        assert_eq!(saved.admission.charge.observation, item.observation);
        assert_eq!(saved.admission.charge.ordinal.get(), i as u32 + 1);
        charges.push(saved.admission.charge);
        if i < 3 {
            assert!(run.try_finish().unwrap().is_none());
        }
    }
    assert_eq!(
        run.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    assert!(run.try_finish().is_err());
    drop(run);
    block_on(async {
        let c = f.owner.client();
        let pending = c
            .inspect_recurring_pending(
                f.scope.principal,
                f.scope.library,
                true,
                f.interest.interest.id,
                None,
                NonZeroU16::new(8).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 2);
        assert!(
            c.inspect_recurring_discovery_page_head(
                f.scope.principal,
                f.scope.library,
                true,
                first.record.trigger.cycle.id
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            c.inspect_recurring_opds12_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                first.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        let retained = c
            .inspect_opds12_projection(
                f.scope.principal,
                f.scope.library,
                true,
                original.trigger.cycle.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retained.items, projection.items);
        assert_eq!(retained.page.cycle.admitted, 0);
    });
    let second = plan_claim(&f, &original, 1);
    let mut run = PendingOpds12Run::begin(
        &f.owner,
        PendingOpds12ExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: second.lease,
            on_failure: Opds12RunFailureDisposition::Fail,
        },
    )
    .unwrap();
    for (i, item) in projection.items[4..].iter().enumerate() {
        let saved = run
            .admit(
                capture(
                    second.record.trigger.cycle.id,
                    item.representations[0],
                    &format!("owned-pending-{}", i + 4),
                ),
                admission_limits(),
            )
            .unwrap();
        assert!(!saved.admission.replayed);
        assert_eq!(saved.admission.charge.ordinal.get(), i as u32 + 1);
        assert_eq!(saved.admission.charge.observation, item.observation);
    }
    assert_eq!(
        run.try_finish().unwrap().unwrap().state,
        JobState::Completed
    );
    drop(run);
    let scope = f.scope;
    block_on(f.owner.shutdown()).unwrap();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let mut tight = admission_limits();
        tight.discovery_bounds.max_recurring_items = 1;
        for (i, charge) in charges.into_iter().enumerate() {
            let replay = c
                .admit_recurring_opds12_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    capture(
                        first.record.trigger.cycle.id,
                        projection.items[i].representations[0],
                        &format!("owned-pending-{i}"),
                    ),
                    tight,
                )
                .await
                .unwrap();
            assert!(replay.admission.replayed);
            assert_eq!(replay.admission.charge, charge);
        }
        assert!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                f.interest.interest.id,
                None,
                NonZeroU16::new(8).unwrap()
            )
            .await
            .unwrap()
            .items
            .is_empty()
        );
        assert_eq!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                NonZeroU8::new(8).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            6
        );
        for id in [first.record.id, second.record.id] {
            assert_eq!(
                c.inspect_recurring_opds12_pending_result(scope.principal, scope.library, true, id)
                    .await
                    .unwrap()
                    .unwrap()
                    .run
                    .state,
                JobState::Completed
            );
        }
        owner.shutdown().await.unwrap();
    });
}

#[test]
fn native_xml_pending_order_fresh_bounds_and_queue_pressure_keep_the_same_window_and_unused_budget()
{
    use taviolo_runtime::persistence::{acquisitions::AcquisitionError, store::RequestError};
    let (f, original, projection) = six_candidates();
    let claim = plan_claim(&f, &original, 0);
    let cycle = claim.record.trigger.cycle.id;
    let mut run = PendingOpds12Run::begin(
        &f.owner,
        PendingOpds12ExecutionInput {
            principal: f.scope.principal,
            library: f.scope.library,
            lease: claim.lease,
            on_failure: Opds12RunFailureDisposition::Fail,
        },
    )
    .unwrap();
    assert!(
        block_on(f.owner.client().admit_recurring_opds12_http_item(
            f.scope.principal,
            f.scope.library,
            true,
            capture(
                cycle,
                projection.items[0].representations[0],
                "pending-first"
            ),
            admission_limits()
        ))
        .is_err()
    );
    assert!(matches!(
        run.admit(
            capture(
                cycle,
                projection.items[1].representations[0],
                "pending-out-of-order"
            ),
            admission_limits()
        ),
        Err(RequestError::Operation(
            AcquisitionError::RecurringPolicyConflict
        ))
    ));
    let mut item_bound = admission_limits();
    item_bound.discovery_bounds.max_recurring_items = 3;
    let mut parallel_bound = admission_limits();
    parallel_bound.parallelism_ceiling = NonZeroU16::MIN;
    for limits in [item_bound, parallel_bound] {
        assert!(matches!(
            run.admit(
                capture(
                    cycle,
                    projection.items[0].representations[0],
                    "pending-first"
                ),
                limits
            ),
            Err(RequestError::Operation(
                AcquisitionError::InvalidRecurringPolicy
            ))
        ));
    }
    let mut one_pending = admission_limits();
    one_pending.max_pending = n(1);
    let first = run
        .admit(
            capture(
                cycle,
                projection.items[0].representations[0],
                "pending-first",
            ),
            one_pending,
        )
        .unwrap();
    assert_eq!(first.admission.charge.ordinal.get(), 1);
    for _ in 0..2 {
        assert!(matches!(
            run.admit(
                capture(
                    cycle,
                    projection.items[1].representations[0],
                    "pending-second"
                ),
                one_pending
            ),
            Err(RequestError::Operation(AcquisitionError::Capacity))
        ));
        assert!(run.try_finish().unwrap().is_none());
    }
    let snapshot = block_on(f.owner.client().inspect_recurring_opds12_run(
        f.scope.principal,
        f.scope.library,
        true,
        claim.record.id,
    ))
    .unwrap()
    .unwrap();
    assert_eq!(snapshot.state, JobState::Running);
    assert_eq!(snapshot.attempts, 1);
    assert_eq!(snapshot.trigger.cycle.admitted, 1);
    assert_eq!(snapshot.trigger.cycle.item_limit.get(), 4);
    assert!(!snapshot.trigger.cycle.closed);
    block_on(f.owner.client().cancel_acquisition(
        f.scope.principal,
        f.scope.library,
        true,
        first.admission.charge.job,
    ))
    .unwrap();
    let second = run
        .admit(
            capture(
                cycle,
                projection.items[1].representations[0],
                "pending-second",
            ),
            one_pending,
        )
        .unwrap();
    assert_eq!(second.admission.charge.ordinal.get(), 2);
    assert_eq!(second.admission.charge.cycle, cycle);
    assert_eq!(run.stop().unwrap().state, JobState::Failed);
    drop(run);
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.inspect_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .unwrap()
            .trigger
            .cycle
            .admitted,
            2
        );
        assert!(
            c.inspect_recurring_opds12_pending_result(
                f.scope.principal,
                f.scope.library,
                true,
                claim.record.id
            )
            .await
            .unwrap()
            .is_none()
        );
        f.owner.shutdown().await.unwrap();
    });
}
