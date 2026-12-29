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

/// Seeds a real format26 run through the retained interval/policy operations and published26 SQL.
/// The caller holds a genuine first26 manifest database; no current schema or ledger is downgraded.
pub(in crate::persistence) async fn feed_run_26_upgrade_fixture_on_connection(
    c: &mut SqliteConnection,
    principal: PrincipalId,
    library: LibraryId,
    existing_cycle: DiscoveryCycleId,
    configuration: FeedSourceConfigurationRef,
) -> Result<RecurringFeedRunId, AcquisitionError> {
    use super::super::{intervals, recurring_policy};
    let scope = Scope::new(principal, library, true).map_err(|_| AcquisitionError::Denied)?;
    let policy = recurring_policy::read(c, scope, existing_cycle)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let desired = policy.explanation.policy;
    let schedule = match intervals::apply(
        c,
        intervals::IntervalOperation::Revise {
            scope,
            key: IntervalScheduleKey::parse("genuine26-original-run")?,
            expected: 0,
            policy: IntervalPolicy::new(
                100,
                desired.cadence.interval_seconds,
                desired.cadence.catch_up,
                desired.recurring_item_limit,
            )?,
        },
    )
    .await?
    {
        intervals::IntervalOutcome::Saved(v) => v.schedule,
        _ => return Err(AcquisitionError::Integrity),
    };
    // Construct the actual published format-26 binding. Later typed-family
    // tables do not exist in this genuine historical fixture. Native format-26
    // scope/unused-schedule guards still validate the same binding completely.
    let bound_at = time::OffsetDateTime::now_utc().unix_timestamp();
    if bound_at < 0 {
        return Err(AcquisitionError::Clock);
    }
    let inserted=sqlx::query("INSERT INTO recurring_feed_schedule_bindings(interest_id,schedule_id,source_id,recorded_at) VALUES(?,?,?,?)")
        .bind(policy.interest.interest.id.get() as i64).bind(schedule.reference.schedule.get() as i64).bind(policy.interest.interest.source.get() as i64).bind(bound_at).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let trigger = intervals::next_for_feed(c, scope, schedule.reference, None, 100)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    recurring_policy::apply(
        c,
        recurring_policy::RecurringOperation::Bind {
            scope,
            input: Box::new(RecurringCyclePolicyInput {
                cycle: trigger.cycle.id,
                interest: policy.interest.interest.id,
                revision: policy.interest.revision,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: policy.context,
            }),
        },
    )
    .await?;
    let id:i64=sqlx::query_scalar("INSERT INTO recurring_feed_runs(cycle_id,schedule_id,schedule_revision,previous_tick,observed_at,source_id,configuration_revision,adapter,max_attempts,not_before,recorded_at) VALUES(?,?,?,-1,100,?,?,1,2,100,100) RETURNING id")
        .bind(trigger.cycle.id.get() as i64).bind(schedule.reference.schedule.get() as i64).bind(schedule.reference.revision.get() as i64).bind(configuration.source.get() as i64).bind(configuration.revision.get() as i64).fetch_one(&mut *c).await?;
    sqlx::query("UPDATE recurring_feed_runs SET phase=1,attempts=1,active_generation=1 WHERE id=?")
        .bind(id)
        .execute(&mut *c)
        .await?;
    sqlx::query("INSERT INTO recurring_feed_attempts(run_id,generation,owner,incarnation,claimed_at,observed_at,lease_until) SELECT ?,1,?,execution_incarnation,100,100,200 FROM acquisition_state WHERE id=1")
        .bind(id).bind([41u8;16].as_slice()).execute(c).await?;
    RecurringFeedRunId::from_u64(id as u64)
}
