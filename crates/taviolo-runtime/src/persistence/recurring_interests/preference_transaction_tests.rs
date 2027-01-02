use super::*;
use crate::persistence::{StateAuthority, native45_interest_fixture, prepare_database};
use sqlx::{ConnectOptions, Connection};
use std::num::NonZeroU32;
use taviolo_core::{
    policy::discovery::{CandidateOrder, DiscoveryCadence, InitialBackfill},
    subscriptions::intervals::IntervalCatchUp,
};

#[test]
fn preference_interest_append_and_explanation_share_callers_transaction_and_rollback_together() {
    let root = tempfile::tempdir().unwrap();
    native45_interest_fixture::restore(root.path());
    prepare_database(root.path()).unwrap();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .pragma("trusted_schema", "OFF")
                .connect()
                .await
                .unwrap();
            let before = native45_interest_fixture::rows(&mut c).await;
            let principal = PrincipalId(2);
            let library = LibraryId(2);
            let scope = Scope::new(principal, library, true).unwrap();
            let key = RecurringInterestKey::parse("fixture-interest").unwrap();
            let interest = by_key(&mut c, scope, &key).await.unwrap().unwrap();
            let input = RecurringInterestPreferenceInput {
                source: interest.source,
                enabled: true,
                profile: ProfileParent {
                    key: ProfileKey::parse("fixture-child").unwrap(),
                    revision: 2,
                },
                discovery: DiscoveryPreferencePatch::default(),
            };
            let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
            let outcome = super::super::apply_on_connection(
                &mut tx,
                operation(
                    principal,
                    library,
                    true,
                    PreferenceOperation::Revise {
                        key,
                        target: 3,
                        input: Box::new(input),
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let InterestOutcome::Preferences(PreferenceOutcome::Revised(saved)) = outcome else {
                panic!("unexpected held interest outcome")
            };
            assert_eq!(
                (saved.snapshot.schema_version, saved.snapshot.revision),
                (2, 3)
            );
            assert_eq!(head(&mut tx, interest.id).await.unwrap(), Some(3));
            let n = |value| NonZeroU32::new(value).unwrap();
            let context = RecurringInterestPreferenceContext {
                parallelism: ProfileResolutionContext {
                    default_parallelism: 1,
                    group_parallelism: None,
                    operation_parallelism: None,
                    operator_ceiling: 16,
                },
                default_discovery: DiscoveryPreferencePolicy {
                    cadence: DiscoveryCadencePreference::Interval(DiscoveryCadence {
                        interval_seconds: n(300),
                        catch_up: IntervalCatchUp::All,
                    }),
                    recurring_item_limit: n(8),
                    initial_backfill: InitialBackfill::Disabled,
                    order: CandidateOrder::OldestObserved,
                },
                group_discovery: DiscoveryPreferencePatch::default(),
                operation_discovery: DiscoveryPreferencePatch::default(),
                discovery_bounds: DiscoveryPreferenceBounds {
                    calendar_allowed: true,
                    discovery: DiscoveryBounds {
                        minimum_interval_seconds: n(30),
                        max_recurring_items: 16,
                        max_backfill_admissions: 4,
                        max_recent_selection: 64,
                    },
                },
            };
            let outcome = super::super::apply_on_connection(
                &mut tx,
                operation(
                    principal,
                    library,
                    true,
                    PreferenceOperation::Explain {
                        id: interest.id,
                        revision: 3,
                        context: Box::new(context),
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let InterestOutcome::Preferences(PreferenceOutcome::Explanation(observed)) = outcome
            else {
                panic!("unexpected held explanation outcome")
            };
            assert_eq!(observed.snapshot, saved.snapshot);
            assert_eq!(
                (
                    observed.profile.snapshot.schema_version,
                    observed.profile.snapshot.revision
                ),
                (4, 2)
            );
            assert!(matches!(
                observed.profile.policy.cadence,
                DiscoveryCadencePreference::Calendar(_)
            ));
            tx.rollback().await.unwrap();
            assert_eq!(head(&mut c, interest.id).await.unwrap(), Some(2));
            assert!(
                native45_interest_fixture::rows(&mut c).await == before,
                "all127 original table projections, history and sequences must roll back together"
            );
            c.close().await.unwrap();
        });
    drop(guard);
    let _next_owner = StateAuthority::try_acquire(root.path()).unwrap();
}
