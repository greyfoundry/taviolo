//! Shared native source-run capacity across typed source families; no owner or scheduler.
use super::*;
pub(super) async fn active(c: &mut SqliteConnection) -> Result<i64, AcquisitionError> {
    sqlx::query_scalar("SELECT (SELECT count(*) FROM recurring_feed_attempts WHERE active_run_id IS NOT NULL)+(SELECT count(*) FROM recurring_opds2_attempts WHERE active_run_id IS NOT NULL)").fetch_one(c).await.map_err(Into::into)
}
