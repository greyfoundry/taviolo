//! Conservative stable-feed-source feedback through the existing native owner.
use super::*;
use crate::{
    persistence::acquisitions::{SourceCooldownDelay, SourceHost},
    sources::http::feed::{FeedRunCooldownObservation, FeedRunExecutionInput},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedRunCooldown {
    pub source: DiscoverySourceId,
    pub revision: NonZeroU64,
    pub observed_at: i64,
    pub not_before: Option<i64>,
    pub last_run: RecurringFeedRunId,
    pub last_generation: NonZeroU32,
    pub last_hop: u8,
    pub last_status: u16,
    pub cleared: bool,
    pub responding_host: Option<FeedHostCooldownId>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedRunCooldownCleared {
    pub cooldown: FeedRunCooldown,
    pub replayed: bool,
}
impl StoreClient {
    pub(crate) async fn record_feed_run_cooldown(
        &self,
        proof: FeedRunCooldownObservation,
    ) -> Result<(), RequestError<AcquisitionError>> {
        match self
            .feed_run(FeedRunOperation::Feedback(Box::new(proof)))
            .await?
        {
            FeedRunOutcome::Cooldown(Some(_)) => Ok(()),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) async fn feed_run_source_gate(
        &self,
        input: FeedRunExecutionInput,
        host: SourceHost,
    ) -> Result<Option<SourceCooldownDelay>, RequestError<AcquisitionError>> {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self
            .feed_run(FeedRunOperation::SourceGate {
                scope,
                lease: input.lease,
                limits: input.limits,
                host,
            })
            .await?
        {
            FeedRunOutcome::SourceGate(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies source-wide discovery restriction metadata without reading private input or a key.
    /// # Errors
    /// Requires current scoped grants and consistent native event/head history.
    pub async fn inspect_recurring_feed_cooldown(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
    ) -> Result<Option<FeedRunCooldown>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::Cooldown { scope, source })
            .await?
        {
            FeedRunOutcome::Cooldown(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Explicitly clears one exact restriction revision, retaining its original response events.
    /// # Errors
    /// Requires current scoped grants and a matching positive native revision; no blind overwrite.
    pub async fn clear_recurring_feed_cooldown(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
        expected: NonZeroU64,
    ) -> Result<FeedRunCooldownCleared, RequestError<AcquisitionError>> {
        if expected.get() >= i64::MAX as u64 {
            return Err(RequestError::Operation(AcquisitionError::InvalidFeedRun));
        }
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .feed_run(FeedRunOperation::ClearCooldown {
                scope,
                source,
                expected,
            })
            .await?
        {
            FeedRunOutcome::CooldownCleared(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    source: DiscoverySourceId,
) -> Result<Option<FeedRunCooldown>, AcquisitionError> {
    let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_sources WHERE id=? AND principal_id=? AND library_id=?)").bind(source.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_one(&mut *c).await?;
    if !exists {
        return Err(AcquisitionError::FeedRunNotFound);
    }
    type Row = (i64, i64, Option<i64>, i64, i64, i64, i64, bool, Option<i64>);
    let row:Option<Row>=sqlx::query_as("SELECT h.revision,h.observed_at,h.not_before,h.last_run,h.last_generation,h.last_hop,e.status,h.cleared,hc.id FROM recurring_feed_cooldowns h JOIN recurring_feed_cooldown_events e ON e.source_id=h.source_id AND e.run_id=h.last_run AND e.generation=h.last_generation AND e.hop=h.last_hop JOIN discovery_sources s ON s.id=h.source_id LEFT JOIN recurring_feed_host_cooldowns hc ON hc.principal_id=s.principal_id AND hc.library_id=s.library_id AND hc.host_tag=e.host_tag WHERE h.source_id=?").bind(source.get() as i64).fetch_optional(c).await?;
    row.map(
        |(
            revision,
            observed_at,
            not_before,
            run,
            generation,
            hop,
            status,
            cleared,
            responding_host,
        )| {
            if revision <= 0
                || observed_at < 0
                || not_before.is_some_and(|t| t < 0)
                || !(0..=10).contains(&hop)
                || !(300..=399).contains(&status) && status != 429 && status != 503
            {
                return Err(AcquisitionError::Integrity);
            }
            Ok(FeedRunCooldown {
                source,
                revision: NonZeroU64::new(revision as u64).ok_or(AcquisitionError::Integrity)?,
                observed_at,
                not_before,
                last_run: RecurringFeedRunId::from_u64(run as u64)?,
                last_generation: NonZeroU32::new(
                    u32::try_from(generation).map_err(|_| AcquisitionError::Integrity)?,
                )
                .ok_or(AcquisitionError::Integrity)?,
                last_hop: hop as u8,
                last_status: status as u16,
                cleared,
                responding_host: responding_host
                    .map(|v| FeedHostCooldownId::from_u64(v as u64))
                    .transpose()?,
            })
        },
    )
    .transpose()
}
pub(in crate::persistence::acquisitions::cycles) async fn gate(
    c: &mut SqliteConnection,
    scope: Scope,
    source: DiscoverySourceId,
    now: i64,
) -> Result<Option<SourceCooldownDelay>, AcquisitionError> {
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let Some(value) = read(c, scope, source).await? else {
        return Ok(None);
    };
    if now < value.observed_at {
        return Err(AcquisitionError::Clock);
    }
    Ok(match value.not_before {
        None => Some(SourceCooldownDelay::Paused),
        Some(t) if t > now => Some(SourceCooldownDelay::Until(t)),
        _ => None,
    })
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: FeedRunOperation,
) -> Result<FeedRunOutcome, AcquisitionError> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    match op {
        FeedRunOperation::Cooldown { scope, source } => {
            read(c, scope, source).await.map(FeedRunOutcome::Cooldown)
        }
        FeedRunOperation::ClearCooldown {
            scope,
            source,
            expected,
        } => {
            if expected.get() >= i64::MAX as u64 {
                return Err(AcquisitionError::InvalidFeedRun);
            }
            let old = read(c, scope, source)
                .await?
                .ok_or(AcquisitionError::FeedRunNotFound)?;
            if old.cleared && old.revision.get() == expected.get() + 1 {
                return Ok(FeedRunOutcome::CooldownCleared(FeedRunCooldownCleared {
                    cooldown: old,
                    replayed: true,
                }));
            }
            if old.revision != expected {
                return Err(AcquisitionError::FeedRunConflict);
            }
            let changed=sqlx::query("UPDATE recurring_feed_cooldowns SET revision=revision+1,observed_at=?,not_before=0,cleared=1,cleared_at=? WHERE source_id=? AND revision=?")
                .bind(now).bind(now).bind(source.get() as i64).bind(expected.get() as i64).execute(&mut *c).await?;
            let value = read(c, scope, source)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            if changed.rows_affected() != 1
                || !value.cleared
                || value.revision.get() != expected.get() + 1
                || value.not_before != Some(0)
                || value.observed_at != now
            {
                return Err(AcquisitionError::Integrity);
            }
            Ok(FeedRunOutcome::CooldownCleared(FeedRunCooldownCleared {
                cooldown: value,
                replayed: false,
            }))
        }
        FeedRunOperation::SourceGate {
            scope,
            lease,
            limits,
            host,
        } => {
            let claim = match leases::apply(
                c,
                runtime,
                FeedRunOperation::Current {
                    scope,
                    lease,
                    limits,
                },
            )
            .await?
            {
                FeedRunOutcome::Claimed(FeedRunClaimDecision::Claimed(v)) => v,
                _ => return Err(AcquisitionError::Integrity),
            };
            if let Some(delay) = super::super::source_restrictions::gate(
                c,
                scope,
                claim.record.configuration.reference.source,
                now,
            )
            .await?
            {
                return Ok(FeedRunOutcome::SourceGate(Some(delay)));
            }
            super::super::super::cooldowns::host_eligibility(
                c,
                runtime,
                scope.principal,
                scope.library,
                &host,
                now,
            )
            .await
            .map(FeedRunOutcome::SourceGate)
        }
        FeedRunOperation::Feedback(proof) => {
            let (input, host, hop, status, received_at, delay) = proof.into_parts();
            let scope = Scope {
                principal: input.principal,
                library: input.library,
                permits: true,
            };
            if runtime.run()? != input.lease.owner {
                return Err(AcquisitionError::StaleAttempt);
            }
            type Fence = (i64, Option<Vec<u8>>, Option<Vec<u8>>);
            let row:Option<Fence>=sqlx::query_as("SELECT r.source_id,CASE WHEN length(a.owner)=16 THEN a.owner END,CASE WHEN length(a.incarnation)=16 THEN a.incarnation END FROM recurring_feed_runs r JOIN discovery_cycles d ON d.id=r.cycle_id JOIN recurring_feed_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts WHERE r.id=? AND d.principal_id=? AND d.library_id=? AND a.generation=? AND a.dispatched_at IS NOT NULL")
                .bind(input.lease.attempt.run.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(input.lease.attempt.generation.get()).fetch_optional(&mut *c).await?;
            let (source, owner, incarnation) = row.ok_or(AcquisitionError::StaleAttempt)?;
            if owner.as_deref() != Some(input.lease.owner.get().to_be_bytes().as_slice())
                || incarnation.as_deref()
                    != Some(
                        input
                            .lease
                            .attempt
                            .incarnation
                            .get()
                            .to_be_bytes()
                            .as_slice(),
                    )
            {
                return Err(AcquisitionError::StaleAttempt);
            }
            let source = DiscoverySourceId::from_u64(source as u64)?;
            let tag =
                crate::persistence::acquisitions::cooldowns::feedback_host_tag(c, runtime, &host)
                    .await?;
            let inserted=sqlx::query("INSERT INTO recurring_feed_cooldown_events(source_id,run_id,generation,hop,status,host_tag,received_at,not_before,recorded_at) VALUES(?,?,?,?,?,?,?,?,?)")
                .bind(source.get() as i64).bind(input.lease.attempt.run.0).bind(input.lease.attempt.generation.get()).bind(hop).bind(status).bind(tag.as_slice()).bind(received_at).bind(delay.not_before()).bind(now).execute(&mut *c).await?;
            let value = read(c, scope, source)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            if inserted.rows_affected() != 1
                || value.last_run != input.lease.attempt.run
                || value.last_generation != input.lease.attempt.generation
                || value.last_hop != hop
                || value.last_status != status
            {
                return Err(AcquisitionError::Integrity);
            }
            Ok(FeedRunOutcome::Cooldown(Some(value)))
        }
        _ => Err(AcquisitionError::Integrity),
    }
}
