//! Shared discovery-source restrictions; no runtime or scheduling authority.
use super::*;
pub(super) async fn gate(
    c: &mut SqliteConnection,
    scope: Scope,
    source: DiscoverySourceId,
    now: i64,
) -> Result<Option<super::super::SourceCooldownDelay>, AcquisitionError> {
    let feed = super::feed_runs::source_specific_cooldown(c, scope, source, now).await?;
    let opds = super::opds_runs::source_specific_cooldown(c, scope, source, now).await?;
    let xml = super::opds12_runs::source_specific_cooldown(c, scope, source, now).await?;
    Ok(super::super::cooldowns::combine(
        super::super::cooldowns::combine(feed, opds),
        xml,
    ))
}
