//! Persistent OPDS 1.2 response restrictions through the existing native owner.
use super::*;
use crate::{
    persistence::acquisitions::SourceCooldownDelay,
    sources::http::opds12::Opds12RunCooldownObservation,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12RunCooldown {
    pub source: DiscoverySourceId,
    pub revision: NonZeroU64,
    pub observed_at: i64,
    pub not_before: Option<i64>,
    pub last_run: RecurringOpds12RunId,
    pub last_generation: NonZeroU32,
    pub last_hop: u8,
    pub last_status: u16,
    pub cleared: bool,
    pub responding_host: Option<Opds12HostCooldownId>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12RunCooldownCleared {
    pub cooldown: Opds12RunCooldown,
    pub replayed: bool,
}
impl StoreClient {
    pub(crate) async fn record_opds12_run_cooldown(
        &self,
        proof: Opds12RunCooldownObservation,
    ) -> Result<(), RequestError<AcquisitionError>> {
        match self
            .opds12_run(Opds12RunOperation::Feedback(Box::new(proof)))
            .await?
        {
            Opds12RunOutcome::Cooldown(Some(_)) => Ok(()),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies source-wide discovery restriction metadata without reading private input or a key.
    /// # Errors
    /// Requires current scoped grants and consistent native event/head history.
    pub async fn inspect_recurring_opds12_cooldown(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
    ) -> Result<Option<Opds12RunCooldown>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Cooldown { scope, source })
            .await?
        {
            Opds12RunOutcome::Cooldown(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Explicitly clears one exact restriction revision, retaining its original response events.
    /// # Errors
    /// Requires current scoped grants and a matching positive native revision; no blind overwrite.
    pub async fn clear_recurring_opds12_cooldown(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
        expected: NonZeroU64,
    ) -> Result<Opds12RunCooldownCleared, RequestError<AcquisitionError>> {
        if expected.get() >= i64::MAX as u64 {
            return Err(RequestError::Operation(AcquisitionError::InvalidOpds12Run));
        }
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::ClearCooldown {
                scope,
                source,
                expected,
            })
            .await?
        {
            Opds12RunOutcome::CooldownCleared(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    source: DiscoverySourceId,
) -> Result<Option<Opds12RunCooldown>, AcquisitionError> {
    let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_sources WHERE id=? AND principal_id=? AND library_id=?)").bind(source.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_one(&mut *c).await?;
    if !exists {
        return Err(AcquisitionError::Opds12RunNotFound);
    }
    type Row = (i64, i64, Option<i64>, i64, i64, i64, i64, bool, Option<i64>);
    let row:Option<Row>=sqlx::query_as("SELECT h.revision,h.observed_at,h.not_before,h.last_run,h.last_generation,h.last_hop,e.status,h.cleared,hc.id FROM recurring_opds12_cooldowns h JOIN recurring_opds12_cooldown_events e ON e.source_id=h.source_id AND e.run_id=h.last_run AND e.generation=h.last_generation AND e.hop=h.last_hop JOIN discovery_sources s ON s.id=h.source_id LEFT JOIN recurring_opds12_host_cooldowns hc ON hc.principal_id=s.principal_id AND hc.library_id=s.library_id AND hc.host_tag=e.host_tag WHERE h.source_id=?").bind(source.get() as i64).fetch_optional(c).await?;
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
            Ok(Opds12RunCooldown {
                source,
                revision: NonZeroU64::new(revision as u64).ok_or(AcquisitionError::Integrity)?,
                observed_at,
                not_before,
                last_run: RecurringOpds12RunId::from_u64(run as u64)?,
                last_generation: NonZeroU32::new(
                    u32::try_from(generation).map_err(|_| AcquisitionError::Integrity)?,
                )
                .ok_or(AcquisitionError::Integrity)?,
                last_hop: hop as u8,
                last_status: status as u16,
                cleared,
                responding_host: responding_host
                    .map(|v| Opds12HostCooldownId::from_u64(v as u64))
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
    if !super::installed_transport(c).await? {
        return Ok(None);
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
    op: Opds12RunOperation,
) -> Result<Opds12RunOutcome, AcquisitionError> {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    match op {
        Opds12RunOperation::Cooldown { scope, source } => {
            read(c, scope, source).await.map(Opds12RunOutcome::Cooldown)
        }
        Opds12RunOperation::ClearCooldown {
            scope,
            source,
            expected,
        } => {
            if expected.get() >= i64::MAX as u64 {
                return Err(AcquisitionError::InvalidOpds12Run);
            }
            let old = read(c, scope, source)
                .await?
                .ok_or(AcquisitionError::Opds12RunNotFound)?;
            if old.cleared && old.revision.get() == expected.get() + 1 {
                return Ok(Opds12RunOutcome::CooldownCleared(
                    Opds12RunCooldownCleared {
                        cooldown: old,
                        replayed: true,
                    },
                ));
            }
            if old.revision != expected {
                return Err(AcquisitionError::Opds12RunConflict);
            }
            let changed=sqlx::query("UPDATE recurring_opds12_cooldowns SET revision=revision+1,observed_at=?,not_before=0,cleared=1,cleared_at=? WHERE source_id=? AND revision=?")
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
            Ok(Opds12RunOutcome::CooldownCleared(
                Opds12RunCooldownCleared {
                    cooldown: value,
                    replayed: false,
                },
            ))
        }
        Opds12RunOperation::Feedback(proof) => {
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
            let row:Option<Fence>=sqlx::query_as("SELECT r.source_id,CASE WHEN length(a.owner)=16 THEN a.owner END,CASE WHEN length(a.incarnation)=16 THEN a.incarnation END FROM recurring_opds12_runs r JOIN discovery_cycles d ON d.id=r.cycle_id JOIN recurring_opds12_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts WHERE r.id=? AND d.principal_id=? AND d.library_id=? AND a.generation=? AND a.dispatched_at IS NOT NULL")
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
            let inserted=sqlx::query("INSERT INTO recurring_opds12_cooldown_events(source_id,run_id,generation,hop,status,host_tag,received_at,not_before,recorded_at) VALUES(?,?,?,?,?,?,?,?,?)")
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
            Ok(Opds12RunOutcome::Cooldown(Some(value)))
        }
        _ => Err(AcquisitionError::Integrity),
    }
}
