//! Owned synthetic native fixture shared by transaction and admitted-reply tests.
use super::*;
use crate::persistence::{local_authority::ProvisionedScope, store::StoreOwner};
use std::num::NonZeroU16;
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
pub(in crate::persistence) fn opds12_run_37_fixture()
-> (tempfile::TempDir, ProvisionedScope, RecurringOpds12RunInput) {
    let f = crate::persistence::acquisitions::recurring_pending_fixture();
    let owner = StoreOwner::open(f.root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let input = block_on(async {
        let c = owner.client();
        let policy = c
            .inspect_recurring_cycle_policy(
                f.scope.principal,
                f.scope.library,
                true,
                f.policy.cycle,
            )
            .await
            .unwrap()
            .unwrap();
        let configuration = c
            .revise_opds12_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                policy.binding.source,
                0,
                Opds12SourceConfigurationInput {
                    document: crate::persistence::acquisitions::SourceUri::from_owned(
                        "https://owned.example.test/held-run".into(),
                    )
                    .unwrap(),
                    limits: crate::adapters::sources::opds::Opds12Limits::new(
                        crate::adapters::sources::opds::Opds12Bounds {
                            bytes: 65536,
                            entries: 64,
                            depth: 16,
                            text: 4096,
                            links: 4,
                            events: 4096,
                            attributes: 32,
                            namespaces: 128,
                        },
                    )
                    .unwrap(),
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let desired = policy.explanation.policy;
        let schedule = c
            .revise_interval_schedule(
                f.scope.principal,
                f.scope.library,
                true,
                &IntervalScheduleKey::parse("held-run-schedule").unwrap(),
                0,
                IntervalPolicy::new(
                    100,
                    desired.cadence.interval_seconds,
                    desired.cadence.catch_up,
                    desired.recurring_item_limit,
                )
                .unwrap(),
            )
            .await
            .unwrap()
            .schedule;
        c.bind_recurring_opds12_schedule(
            f.scope.principal,
            f.scope.library,
            true,
            f.policy.interest,
            schedule.reference.schedule,
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        RecurringOpds12RunInput {
            schedule: schedule.reference,
            previous: None,
            observed_at: 100,
            interest_revision: 1,
            configuration,
            alias: None,
            context: f.policy.context,
            adapter: Opds12RunAdapter::Opds12V1,
            max_attempts: NonZeroU32::new(2).unwrap(),
        }
    });
    (f.root, f.scope, input)
}

/// A real stopped original XML observation with an unresolved entry and existing source identity.
pub(in crate::persistence) fn opds12_review_fixture() -> (
    tempfile::TempDir,
    ProvisionedScope,
    crate::persistence::acquisitions::Opds12IdentityReviewInput,
) {
    use crate::{
        persistence::{catalogue::SourceItemIdentifier, store::feed_run_queue_tests::http_source},
        sources::http::{
            HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy,
            Opds12RunExecutionInput, PinnedOrigin,
        },
    };
    use std::time::Duration;
    let network = http_source::Fixture::new(|_| {
        http_source::Reply::Raw(http_source::response(
        200, "Content-Type: application/atom+xml\r\n",
        br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><link rel="http://opds-spec.org/acquisition/open-access" href="original.epub"/></entry></feed>"#,
    ))
    });
    let origin = format!(
        "http://owned-xml-review-unit.test:{}",
        network.address.port()
    );
    let (root, scope, mut planned) = opds12_run_37_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let limits = Opds12RunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        opds: crate::adapters::sources::opds::Opds12Limits::new(
            crate::adapters::sources::opds::Opds12Bounds {
                bytes: 65536,
                entries: 64,
                depth: 16,
                text: 4096,
                links: 4,
                events: 4096,
                attributes: 32,
                namespaces: 128,
            },
        )
        .unwrap(),
    };
    let (input, review) = block_on(async {
        let c = owner.client();
        planned.configuration = c
            .revise_opds12_source_configuration(
                scope.principal,
                scope.library,
                true,
                planned.configuration.source,
                1,
                Opds12SourceConfigurationInput {
                    document: crate::persistence::acquisitions::SourceUri::from_owned(format!(
                        "{origin}/source.xml"
                    ))
                    .unwrap(),
                    limits: limits.opds,
                },
            )
            .await
            .unwrap()
            .configuration
            .reference;
        let identity = c
            .register_source_item(
                scope.principal,
                scope.library,
                true,
                planned.configuration.source,
                &SourceItemIdentifier::parse("urn:owned:held-xml-review").unwrap(),
            )
            .await
            .unwrap()
            .identity
            .id;
        let run = c
            .plan_next_recurring_opds12_run(scope.principal, scope.library, true, planned)
            .await
            .unwrap()
            .unwrap()
            .record;
        let Opds12RunClaimDecision::Claimed(claim) = c
            .claim_recurring_opds12_run(scope.principal, scope.library, true, run.id, limits)
            .await
            .unwrap()
        else {
            panic!("missing original XML review lease")
        };
        (
            Opds12RunExecutionInput {
                principal: scope.principal,
                library: scope.library,
                lease: claim.lease,
                limits,
                on_failure: Opds12RunFailureDisposition::Fail,
            },
            crate::persistence::acquisitions::Opds12IdentityReviewInput {
                run: run.id,
                entry: NonZeroU16::MIN,
                identity,
            },
        )
    });
    let http = HttpSourceOwner::new(
        NetworkPolicy::new(
            &[network.address.port()],
            vec![PinnedOrigin::new(&origin, &[network.address.ip()]).unwrap()],
        )
        .unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            NonZeroU16::MIN,
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(10),
            4,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap();
    let observed = http.observe_opds12_run(&owner, input).unwrap();
    assert_eq!(observed.run.id, review.run);
    assert_eq!(observed.document.entries, 1);
    assert_eq!(network.requests().len(), 1);
    assert_eq!(http.health().active_requests, 0);
    http.shutdown().unwrap();
    network.close();
    block_on(owner.shutdown()).unwrap();
    (root, scope, review)
}

/// One completed original reviewed XML entry, retained for later native admission tests.
pub(in crate::persistence) fn opds12_pending_item_fixture() -> (
    tempfile::TempDir,
    ProvisionedScope,
    RecurringOpds12RunInput,
    Opds12RepresentationRef,
) {
    let (root, scope, review) = opds12_review_fixture();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let (input, reference) = block_on(async {
        let c = owner.client();
        c.review_recurring_opds12_identity(scope.principal, scope.library, true, review)
            .await
            .unwrap();
        let observed = c
            .inspect_recurring_opds12_run_observation(
                scope.principal,
                scope.library,
                true,
                review.run,
            )
            .await
            .unwrap()
            .unwrap();
        let projection = c
            .project_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                review.run,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap()
            .record;
        let input = RecurringOpds12RunInput {
            schedule: observed.run.trigger.occurrence.reference,
            previous: Some(IntervalSchedulePosition {
                reference: observed.run.trigger.occurrence.reference,
                tick: observed.run.trigger.occurrence.tick,
            }),
            observed_at: observed.run.trigger.occurrence.scheduled_for + 3600,
            interest_revision: observed.run.policy.interest.revision,
            configuration: observed.run.configuration.reference,
            alias: observed.run.policy.binding.alias,
            context: observed.run.policy.context,
            adapter: observed.run.adapter,
            max_attempts: observed.run.max_attempts,
        };
        owner.shutdown().await.unwrap();
        (input, projection.items[0].representations[0])
    });
    (root, scope, input, reference)
}
