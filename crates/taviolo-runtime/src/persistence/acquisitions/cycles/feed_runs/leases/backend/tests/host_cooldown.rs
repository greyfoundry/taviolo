//! Synthetic native response projections; real transport is covered by integration fixtures.
use super::*;
use crate::persistence::acquisitions::cycles::feed_runs::host_cooldown;
use crate::persistence::acquisitions::{SourceCooldownDelay, SourceHost};
use crate::sources::http::FeedRunFailureDisposition;

async fn dispatched(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    s: Scope,
    mut input: RecurringFeedRunInput,
    now: i64,
    count: usize,
) -> Vec<RecurringFeedRunRecord> {
    let mut records = Vec::new();
    let limits = FeedRunClaimLimits {
        max_active: NonZeroU16::new(4).unwrap(),
        lease_seconds: NonZeroU16::new(600).unwrap(),
        ..limits()
    };
    input.observed_at = now;
    for _ in 0..count {
        let run = planning::plan(c, runtime, s, input)
            .await
            .unwrap()
            .unwrap()
            .record;
        let claim = claimed(
            apply_at(
                c,
                runtime,
                FeedRunOperation::Claim {
                    scope: s,
                    id: run.id,
                    limits,
                },
                now,
            )
            .await
            .unwrap(),
        );
        assert!(matches!(
            apply_at(
                c,
                runtime,
                FeedRunOperation::Begin {
                    scope: s,
                    lease: claim.lease,
                    limits,
                    on_failure: FeedRunFailureDisposition::Fail,
                },
                now
            )
            .await
            .unwrap(),
            FeedRunOutcome::Dispatch(_)
        ));
        input.previous = Some(IntervalSchedulePosition {
            reference: run.trigger.occurrence.reference,
            tick: run.trigger.occurrence.tick,
        });
        records.push(run);
    }
    records
}

async fn event(
    c: &mut SqliteConnection,
    run: &RecurringFeedRunRecord,
    tag: &[u8; 32],
    status: u16,
    now: i64,
    not_before: Option<i64>,
) -> Result<(), sqlx::Error> {
    let result = sqlx::query("INSERT INTO recurring_feed_cooldown_events(source_id,run_id,generation,hop,status,host_tag,received_at,not_before,recorded_at) VALUES(?,?,1,0,?,?,?,?,?)")
        .bind(run.configuration.reference.source.get() as i64).bind(run.id.0)
        .bind(status).bind(tag.as_slice()).bind(now).bind(not_before).bind(now)
        .execute(c).await?;
    assert_eq!(result.rows_affected(), 1);
    Ok(())
}

#[test]
fn shared_host_projection_preserves_longer_delays_pause_provenance_and_checked_clear() {
    let (root, s, input) = crate::persistence::acquisitions::feed_run_26_fixture();
    let guard = StateAuthority::try_acquire(root.path()).unwrap();
    block_on(async {
        let mut c = open(guard.root()).await;
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut runtime = SourceRuntime::new(guard.root());
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let runs = dispatched(&mut tx, &mut runtime, scope(&s), input, now, 4).await;
        let host =
            SourceHost::from_url(&url::Url::parse("https://owned.example.test/feed").unwrap())
                .unwrap();
        let tag = crate::persistence::acquisitions::cooldowns::feedback_host_tag(
            &mut tx,
            &mut runtime,
            &host,
        )
        .await
        .unwrap();
        event(&mut tx, &runs[0], &tag, 429, now, Some(now + 600))
            .await
            .unwrap();
        let page = host_cooldown::apply(
            &mut tx,
            FeedRunOperation::HostList {
                scope: scope(&s),
                after: None,
                limit: std::num::NonZeroU8::MIN,
            },
        )
        .await
        .unwrap();
        let FeedRunOutcome::HostPage(page) = page else {
            panic!("missing bounded metadata page")
        };
        assert_eq!(page.entries.len(), 1);
        let original = page.entries[0];
        assert_eq!(page.last_examined, Some(original.id));
        assert_eq!(original.revision.get(), 1);
        assert_eq!(original.last_run, runs[0].id);
        assert_eq!(
            host_cooldown::restriction(&mut tx, s.principal, s.library, Some(&tag), now - 1).await,
            Err(AcquisitionError::Clock)
        );
        assert_eq!(
            host_cooldown::restriction(&mut tx, s.principal, s.library, Some(&tag), now + 599)
                .await
                .unwrap(),
            Some(SourceCooldownDelay::Until(now + 600))
        );
        assert_eq!(
            host_cooldown::restriction(&mut tx, s.principal, s.library, Some(&tag), now + 600)
                .await
                .unwrap(),
            None
        );
        event(&mut tx, &runs[1], &tag, 503, now + 1, Some(now + 60))
            .await
            .unwrap();
        let FeedRunOutcome::Host(Some(second)) = host_cooldown::apply(
            &mut tx,
            FeedRunOperation::HostInspect {
                scope: scope(&s),
                id: original.id,
            },
        )
        .await
        .unwrap() else {
            panic!("missing shared head")
        };
        assert_eq!(second.revision.get(), 2);
        assert_eq!(second.not_before, Some(now + 600));
        assert_eq!(second.last_run, runs[1].id);
        assert_eq!(second.last_status, 503);
        assert!(matches!(
            host_cooldown::apply(
                &mut tx,
                FeedRunOperation::HostClear {
                    scope: scope(&s),
                    id: original.id,
                    expected: original.revision
                }
            )
            .await,
            Err(AcquisitionError::FeedRunConflict)
        ));
        event(&mut tx, &runs[2], &tag, 429, now + 2, None)
            .await
            .unwrap();
        assert_eq!(
            host_cooldown::restriction(&mut tx, s.principal, s.library, Some(&tag), i64::MAX)
                .await
                .unwrap(),
            Some(SourceCooldownDelay::Paused)
        );
        let FeedRunOutcome::Host(Some(paused)) = host_cooldown::apply(
            &mut tx,
            FeedRunOperation::HostInspect {
                scope: scope(&s),
                id: original.id,
            },
        )
        .await
        .unwrap() else {
            panic!("missing paused head")
        };
        assert_eq!(paused.revision.get(), 3);
        assert_eq!(paused.last_run, runs[2].id);
        assert_eq!(paused.not_before, None);
        event(&mut tx, &runs[3], &tag, 503, now + 3, Some(now + 60))
            .await
            .unwrap();
        let FeedRunOutcome::Host(Some(still_paused)) = host_cooldown::apply(
            &mut tx,
            FeedRunOperation::HostInspect {
                scope: scope(&s),
                id: original.id,
            },
        )
        .await
        .unwrap() else {
            panic!("missing retained pause")
        };
        assert_eq!(still_paused.not_before, None);
        assert_eq!(still_paused.last_run, runs[3].id);
        assert_eq!(still_paused.revision.get(), 4);
        let clear = || FeedRunOperation::HostClear {
            scope: scope(&s),
            id: original.id,
            expected: still_paused.revision,
        };
        let FeedRunOutcome::HostCleared(cleared) =
            host_cooldown::apply(&mut tx, clear()).await.unwrap()
        else {
            panic!("missing clear")
        };
        assert!(!cleared.replayed);
        assert_eq!(cleared.cooldown.revision.get(), 5);
        assert_eq!(
            cleared.cooldown.observed_at,
            (now + 3).max(cleared.cooldown.cleared_at.unwrap())
        );
        assert_eq!(cleared.cooldown.not_before, Some(0));
        let FeedRunOutcome::HostCleared(replayed) =
            host_cooldown::apply(&mut tx, clear()).await.unwrap()
        else {
            panic!("missing clear replay")
        };
        assert!(replayed.replayed);
        assert_eq!(replayed.cooldown, cleared.cooldown);
        let events: i64 = sqlx::query_scalar("SELECT count(*) FROM recurring_feed_cooldown_events")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(events, 4);
        let FeedRunOutcome::HostPage(next) = host_cooldown::apply(
            &mut tx,
            FeedRunOperation::HostList {
                scope: scope(&s),
                after: page.last_examined,
                limit: std::num::NonZeroU8::MIN,
            },
        )
        .await
        .unwrap() else {
            panic!("missing next page")
        };
        assert!(next.entries.is_empty());
        assert!(next.last_examined.is_none());
        tx.rollback().await.unwrap();
        c.close().await.unwrap();
    });
}

#[test]
fn ignored_shared_host_insert_or_update_rolls_back_both_response_projections() {
    for update in [false, true] {
        let (root, s, input) = crate::persistence::acquisitions::feed_run_26_fixture();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = open(guard.root()).await;
            let mut runtime = SourceRuntime::new(guard.root());
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
            let runs = dispatched(&mut tx, &mut runtime, scope(&s), input, now, 2).await;
            let host =
                SourceHost::from_url(&url::Url::parse("https://owned.example.test/feed").unwrap())
                    .unwrap();
            let tag = crate::persistence::acquisitions::cooldowns::feedback_host_tag(
                &mut tx,
                &mut runtime,
                &host,
            )
            .await
            .unwrap();
            if update {
                event(&mut tx, &runs[0], &tag, 429, now, Some(now + 60))
                    .await
                    .unwrap();
            }
            tx.commit().await.unwrap();
            let statement = if update {
                "CREATE TRIGGER owned_feed_host_fault BEFORE UPDATE ON recurring_feed_host_cooldowns BEGIN SELECT RAISE(IGNORE); END;"
            } else {
                "CREATE TRIGGER owned_feed_host_fault BEFORE INSERT ON recurring_feed_host_cooldowns BEGIN SELECT RAISE(IGNORE); END;"
            };
            sqlx::raw_sql(statement).execute(&mut c).await.unwrap();
            let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
            assert!(
                event(&mut tx, &runs[1], &tag, 503, now + 1, Some(now + 120))
                    .await
                    .is_err()
            );
            tx.rollback().await.unwrap();
            let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_feed_cooldown_events),(SELECT count(*) FROM recurring_feed_cooldowns),(SELECT count(*) FROM recurring_feed_host_cooldowns)").fetch_one(&mut c).await.unwrap();
            assert_eq!(counts, if update { (1, 1, 1) } else { (0, 0, 0) });
            if update {
                let row: (i64, i64, i64) = sqlx::query_as(
                    "SELECT revision,last_run,not_before FROM recurring_feed_host_cooldowns",
                )
                .fetch_one(&mut c)
                .await
                .unwrap();
                assert_eq!(row, (1, runs[0].id.0, now + 60));
            }
            assert!(
                sqlx::query("PRAGMA foreign_key_check")
                    .fetch_all(&mut c)
                    .await
                    .unwrap()
                    .is_empty()
            );
            c.close().await.unwrap();
        });
    }
}
