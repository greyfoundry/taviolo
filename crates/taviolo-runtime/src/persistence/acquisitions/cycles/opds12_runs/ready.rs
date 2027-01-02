//! Bounded live due-run metadata through the existing acquisition owner.
use super::*;
use std::num::NonZeroU8;

/// Installation-local live position bound to one source, mode and due cutoff.
/// This is not a snapshot or a claim. Rows inserted or moved before this position
/// require a restarted traversal; retrying rows can reappear at their new due time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12RunReadyCursor {
    source: DiscoverySourceId,
    mode: Opds12RunMode,
    due_at: i64,
    not_before: i64,
    run: RecurringOpds12RunId,
}
impl Opds12RunReadyCursor {
    #[must_use]
    pub fn run(self) -> RecurringOpds12RunId {
        self.run
    }
    #[must_use]
    pub fn not_before(self) -> i64 {
        self.not_before
    }
}
/// Bounded inspection at a supplied nonnegative cutoff, without dispatch or key access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12RunReadyQuery {
    pub source: DiscoverySourceId,
    pub mode: Opds12RunMode,
    pub due_at: i64,
    pub after: Option<Opds12RunReadyCursor>,
    pub limit: NonZeroU8,
}
impl Opds12RunReadyQuery {
    fn validate(self) -> Result<(), AcquisitionError> {
        if self.due_at < 0 {
            return Err(AcquisitionError::Clock);
        }
        if self.after.is_some_and(|a| {
            a.source != self.source
                || a.mode != self.mode
                || a.due_at != self.due_at
                || a.not_before < 0
                || a.not_before > self.due_at
        }) {
            return Err(AcquisitionError::InvalidOpds12Run);
        }
        Ok(())
    }
}
/// Original native records currently ready at the cutoff, separate from claim eligibility.
/// A next position exists only when another matching row was present in this live page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12RunReadyPage {
    pub entries: Vec<RecurringOpds12RunRecord>,
    pub next: Option<Opds12RunReadyCursor>,
}
impl StoreClient {
    /// Reads a bounded per-source live page in `(not_before, run)` order.
    /// No key, private URI, claim, lease, network request, timer or worker is opened.
    /// Disabled intent, fresh policy, capacity and cooldowns remain exact-claim concerns;
    /// listing a due row grants no permission or promise that it can be executed.
    /// Unknown or foreign sources have an empty page. Exhaustion describes this call,
    /// not a stable snapshot: later insertions or moves may require restarting.
    /// # Errors
    /// Requires current scoped grants. Rejects negative cutoffs and a cursor from
    /// another source, mode or cutoff before enqueueing any operation.
    pub async fn list_ready_recurring_opds12_runs(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        query: Opds12RunReadyQuery,
    ) -> Result<Opds12RunReadyPage, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        query.validate().map_err(RequestError::Operation)?;
        match self
            .opds12_run(Opds12RunOperation::Ready { scope, query })
            .await?
        {
            Opds12RunOutcome::Ready(page) => Ok(page),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
// Keep equality at the cursor timestamp separate from later timestamps: a row-value
// predicate can walk every earlier ID sharing that timestamp despite a small LIMIT.
const DUE_SAME_SQL: &str = "SELECT id,not_before FROM recurring_opds12_runs WHERE source_id=? AND mode=? AND phase=0 AND not_before=? AND id>? ORDER BY id LIMIT ?";
const DUE_LATER_SQL: &str = "SELECT id,not_before FROM recurring_opds12_runs WHERE source_id=? AND mode=? AND phase=0 AND not_before>? AND not_before<=? ORDER BY not_before,id LIMIT ?";
pub(super) async fn read(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    query: Opds12RunReadyQuery,
) -> Result<Opds12RunReadyPage, AcquisitionError> {
    query.validate()?;
    let owned: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_sources WHERE id=? AND principal_id=? AND library_id=?)")
        .bind(query.source.get() as i64).bind(scope.principal.0 as i64)
        .bind(scope.library.0 as i64).fetch_one(&mut *c).await?;
    if !owned {
        return Ok(Opds12RunReadyPage {
            entries: Vec::new(),
            next: None,
        });
    }
    let (time, id) = query
        .after
        .map_or((0, 0), |a| (a.not_before, a.run.get() as i64));
    let target = usize::from(query.limit.get()) + 1;
    let mut rows: Vec<(i64, i64)> = sqlx::query_as(DUE_SAME_SQL)
        .bind(query.source.get() as i64)
        .bind(query.mode.stored())
        .bind(time)
        .bind(id)
        .bind(target as i64)
        .fetch_all(&mut *c)
        .await?;
    if rows.len() < target && time < query.due_at {
        let later: Vec<(i64, i64)> = sqlx::query_as(DUE_LATER_SQL)
            .bind(query.source.get() as i64)
            .bind(query.mode.stored())
            .bind(time)
            .bind(query.due_at)
            .bind((target - rows.len()) as i64)
            .fetch_all(&mut *c)
            .await?;
        rows.extend(later);
    }
    let more = rows.len() > usize::from(query.limit.get());
    rows.truncate(usize::from(query.limit.get()));
    let mut entries = Vec::with_capacity(rows.len());
    for &(id, not_before) in &rows {
        let record = planning::read(
            c,
            runtime,
            scope,
            RecurringOpds12RunId::from_u64(id as u64)?,
        )
        .await?
        .ok_or(AcquisitionError::Integrity)?;
        if record.mode != query.mode
            || record.configuration.reference.source != query.source
            || record.state != (JobState::Ready { not_before })
        {
            return Err(AcquisitionError::Integrity);
        }
        entries.push(record);
    }
    let next = if more {
        let &(id, not_before) = rows.last().ok_or(AcquisitionError::Integrity)?;
        Some(Opds12RunReadyCursor {
            source: query.source,
            mode: query.mode,
            due_at: query.due_at,
            not_before,
            run: RecurringOpds12RunId::from_u64(id as u64)?,
        })
    } else {
        None
    };
    Ok(Opds12RunReadyPage { entries, next })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{StateAuthority, native42_fixture, prepare_database};
    use sqlx::{ConnectOptions, Connection};
    #[test]
    fn opds12_source_ready_query_uses_the_covering_source_mode_range_without_scan_or_sort() {
        let root = tempfile::tempdir().unwrap();
        native42_fixture::restore(root.path());
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 44);
        let authority = StateAuthority::try_acquire(root.path()).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(authority.root().join("state.sqlite3"))
                .read_only(true)
                .connect()
                .await
                .unwrap();
            for (sql, fourth, expected_range) in [
                (
                    DUE_SAME_SQL,
                    0_i64,
                    "source_id=? AND mode=? AND not_before=? AND id>?",
                ),
                (
                    DUE_LATER_SQL,
                    i64::MAX,
                    "source_id=? AND mode=? AND not_before>? AND not_before<?",
                ),
            ] {
                let mut explain = sqlx::QueryBuilder::<sqlx::Sqlite>::new("EXPLAIN QUERY PLAN ");
                explain.push(sql);
                let plans: Vec<(i64, i64, i64, String)> = explain
                    .build_query_as()
                    .bind(1_i64)
                    .bind(0_i64)
                    .bind(0_i64)
                    .bind(fourth)
                    .bind(2_i64)
                    .fetch_all(&mut c)
                    .await
                    .unwrap();
                assert_eq!(plans.len(), 1, "unexpected native query work: {plans:?}");
                let detail = &plans[0].3;
                assert!(
                    detail.contains("COVERING INDEX opds12_run_source_ready"),
                    "{detail}"
                );
                assert!(
                    detail.contains(expected_range),
                    "cursor needs its complete indexed range: {detail}"
                );
                assert!(
                    !detail.contains("SCAN") && !detail.contains("TEMP B-TREE"),
                    "{detail}"
                );
            }
            c.close().await.unwrap();
        });
    }
}
