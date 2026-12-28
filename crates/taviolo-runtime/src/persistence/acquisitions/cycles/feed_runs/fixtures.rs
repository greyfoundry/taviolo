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
pub(in crate::persistence) fn feed_run_26_fixture()
-> (tempfile::TempDir, ProvisionedScope, RecurringFeedRunInput) {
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
            .revise_feed_source_configuration(
                f.scope.principal,
                f.scope.library,
                true,
                policy.binding.source,
                0,
                FeedSourceConfigurationInput {
                    document: crate::persistence::acquisitions::SourceUri::from_owned(
                        "https://owned.example.test/held-run".into(),
                    )
                    .unwrap(),
                    limits: crate::adapters::sources::feeds::FeedLimits::new(
                        65536, 64, 16, 4096, 4,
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
        c.bind_recurring_feed_schedule(
            f.scope.principal,
            f.scope.library,
            true,
            f.policy.interest,
            schedule.reference.schedule,
        )
        .await
        .unwrap();
        owner.shutdown().await.unwrap();
        RecurringFeedRunInput {
            schedule: schedule.reference,
            previous: None,
            observed_at: 100,
            interest_revision: 1,
            configuration,
            alias: None,
            context: f.policy.context,
            adapter: FeedRunAdapter::RssAtomV1,
            max_attempts: NonZeroU32::new(2).unwrap(),
        }
    });
    (f.root, f.scope, input)
}
