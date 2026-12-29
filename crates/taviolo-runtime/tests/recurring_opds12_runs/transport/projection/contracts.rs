use super::*;
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, DiscoveryPageEnd, DiscoveryPageKey, Opds12ProjectionInput,
        RecurringPageInput,
    },
    store::RequestError,
};
#[test]
fn unresolved_original_xml_identity_leaves_no_partial_canonical_checkpoint_or_pending_candidates() {
    for id in ["", " padded "] {
        let second = if id.is_empty() {
            "<entry><title>Original missing ID</title></entry>".to_owned()
        } else {
            entry(id, "", "")
        };
        let (f, run) = observed(xml(&(entry("urn:owned:valid-first", "", "") + &second)));
        block_on(async {
            let c = f.owner.client();
            assert_eq!(
                c.project_recurring_opds12_run(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id,
                    vec![DiscoveryEligibility::Eligible; 2]
                )
                .await
                .unwrap_err(),
                RequestError::Operation(AcquisitionError::Opds12ResolutionRequired)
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
            assert!(
                c.inspect_recurring_discovery_page_head(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.trigger.cycle.id
                )
                .await
                .unwrap()
                .is_none()
            );
            assert!(
                c.inspect_recurring_pending(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    f.interest.interest.id,
                    None,
                    NonZeroU16::new(16).unwrap()
                )
                .await
                .unwrap()
                .items
                .is_empty()
            );
            assert!(
                c.inspect_recurring_opds12_run_observation(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    run.id
                )
                .await
                .unwrap()
                .is_some()
            );
            f.owner.shutdown().await.unwrap();
        });
    }
}
#[test]
fn owned_xml_projection_refuses_supplied_and_legacy_interfaces_and_changed_eligibility() {
    let (f, run) = observed(BODY.to_vec());
    block_on(async {
        let c = f.owner.client();
        let observed = c
            .inspect_recurring_opds12_run_observation(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            c.project_supplied_opds12_document(
                f.scope.principal,
                f.scope.library,
                true,
                Opds12ProjectionInput {
                    cycle: run.trigger.cycle.id,
                    document: observed.document.reference,
                    eligibility: vec![DiscoveryEligibility::Eligible]
                }
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12RunInterface)
        );
        assert_eq!(
            c.project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![]
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::InvalidOpds12Projection)
        );
        let first = c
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
            c.project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Undetermined]
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12ProjectionConflict)
        );
        assert_eq!(
            c.record_recurring_discovery_page(
                f.scope.principal,
                f.scope.library,
                true,
                RecurringPageInput {
                    cycle: run.trigger.cycle.id,
                    key: DiscoveryPageKey::parse("different-legacy-page").unwrap(),
                    expected_previous: 1,
                    observed_at: 123,
                    end: DiscoveryPageEnd::Exhausted,
                    items: vec![]
                }
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12RunInterface)
        );
        assert_eq!(first.record.page.cycle.admitted, 0);
        f.owner.shutdown().await.unwrap();
    });
}
#[test]
fn owned_xml_projection_needs_completed_original_transport_and_current_grants() {
    let network = HttpFixture::new(|_| Reply::Raw(response(200, "", BODY)));
    let origin = format!("http://owned-project.test:{}", network.address.port());
    let (f, run, input) = prepare_projection(
        &format!("{origin}/actual"),
        Opds12RunFailureDisposition::Fail,
    );
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Opds12RunInterface)
        );
    });
    assert!(network.requests().is_empty());
    let http = source(&origin, network.address);
    http.observe_opds12_run(&f.owner, input).unwrap();
    http.shutdown().unwrap();
    network.close();
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                false,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.revoke_local_grant(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
        assert_eq!(
            c.project_recurring_opds12_run(
                f.scope.principal,
                f.scope.library,
                true,
                run.id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        assert_eq!(
            c.inspect_opds12_projection(
                f.scope.principal,
                f.scope.library,
                true,
                run.trigger.cycle.id
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::Denied)
        );
        c.grant_local_action(f.scope.principal, f.scope.library, Action::CreateJob)
            .await
            .unwrap();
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
        assert!(!saved.replayed);
        f.owner.shutdown().await.unwrap();
    });
}
