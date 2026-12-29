//! Shared capacity through the installed native source families; no owner or scheduler.
use super::*;
pub(super) async fn active(c: &mut SqliteConnection) -> Result<i64, AcquisitionError> {
    let mut count:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM recurring_feed_attempts WHERE active_run_id IS NOT NULL)+(SELECT count(*) FROM recurring_opds2_attempts WHERE active_run_id IS NOT NULL)").fetch_one(&mut *c).await?;
    if super::opds12_runs::installed(c).await? {
        count += sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM recurring_opds12_attempts WHERE active_run_id IS NOT NULL",
        )
        .fetch_one(c)
        .await?;
    }
    Ok(count)
}
