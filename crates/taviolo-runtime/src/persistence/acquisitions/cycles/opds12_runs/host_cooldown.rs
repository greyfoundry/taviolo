//! Exact-host OPDS 1.2 feedback shares the existing acquisition eligibility path.
use super::*;
use crate::persistence::acquisitions::SourceCooldownDelay;
use std::num::NonZeroU8;

/// Scoped installation-local metadata handle, never a host address or credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12HostCooldownId(i64);
impl Opds12HostCooldownId {
    /// # Errors
    /// Rejects zero and values outside the native signed handle domain.
    pub fn from_u64(value: u64) -> Result<Self, AcquisitionError> {
        i64::try_from(value)
            .ok()
            .filter(|v| *v > 0)
            .map(Self)
            .ok_or(AcquisitionError::InvalidId)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
/// Shared restriction with real OPDS 1.2 provenance; it contains no acquisition job or private host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12HostCooldownMetadata {
    pub id: Opds12HostCooldownId,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub revision: NonZeroU64,
    pub observed_at: i64,
    pub not_before: Option<i64>,
    pub last_source: DiscoverySourceId,
    pub last_run: RecurringOpds12RunId,
    pub last_generation: NonZeroU32,
    pub last_hop: u8,
    pub last_status: u16,
    pub cleared_at: Option<i64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12HostCooldownCleared {
    pub cooldown: Opds12HostCooldownMetadata,
    pub replayed: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12HostCooldownPage {
    pub entries: Vec<Opds12HostCooldownMetadata>,
    pub last_examined: Option<Opds12HostCooldownId>,
}
impl StoreClient {
    /// Reads one scoped shared host restriction without opening private input or a key.
    /// # Errors
    /// Requires current scope/grants and complete native event provenance.
    pub async fn inspect_opds12_host_cooldown(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: Opds12HostCooldownId,
    ) -> Result<Option<Opds12HostCooldownMetadata>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::HostInspect { scope, id })
            .await?
        {
            Opds12RunOutcome::Host(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads a bounded live metadata page in native ID order, without host disclosure or key access.
    /// # Errors
    /// Requires current scoped grants; this cursor grants no access to another library.
    pub async fn list_opds12_host_cooldowns(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        after: Option<Opds12HostCooldownId>,
        limit: NonZeroU8,
    ) -> Result<Opds12HostCooldownPage, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::HostList {
                scope,
                after,
                limit,
            })
            .await?
        {
            Opds12RunOutcome::HostPage(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Explicitly clears the exact shared host revision, retaining every original response event.
    /// It leaves source-specific and acquisition-origin restrictions unchanged.
    /// # Errors
    /// Requires current scoped grants and a matching positive revision; later feedback conflicts.
    pub async fn clear_opds12_host_cooldown(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: Opds12HostCooldownId,
        expected: NonZeroU64,
    ) -> Result<Opds12HostCooldownCleared, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if expected.get() >= i64::MAX as u64 {
            return Err(RequestError::Operation(AcquisitionError::InvalidOpds12Run));
        }
        match self
            .opds12_run(Opds12RunOperation::HostClear {
                scope,
                id,
                expected,
            })
            .await?
        {
            Opds12RunOutcome::HostCleared(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    id: Opds12HostCooldownId,
) -> Result<Option<Opds12HostCooldownMetadata>, AcquisitionError> {
    type Row = (i64, i64, Option<i64>, i64, i64, i64, i64, i64, Option<i64>);
    let row:Option<Row>=sqlx::query_as("SELECT h.revision,h.observed_at,h.not_before,h.last_source,h.last_run,h.last_generation,h.last_hop,e.status,h.cleared_at FROM recurring_opds12_host_cooldowns h JOIN recurring_opds12_cooldown_events e ON e.source_id=h.last_source AND e.run_id=h.last_run AND e.generation=h.last_generation AND e.hop=h.last_hop JOIN discovery_sources s ON s.id=e.source_id WHERE h.id=? AND h.principal_id=? AND h.library_id=? AND s.principal_id=h.principal_id AND s.library_id=h.library_id AND e.host_tag=h.host_tag AND e.key_id=h.key_id")
        .bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    row.map(
        |(revision, observed_at, not_before, source, run, generation, hop, status, cleared_at)| {
            if revision <= 0
                || observed_at < 0
                || not_before.is_some_and(|t| t < 0)
                || !(0..=10).contains(&hop)
                || !matches!(status, 429 | 503)
                || cleared_at.is_some_and(|t| t < 0 || not_before != Some(0))
            {
                return Err(AcquisitionError::Integrity);
            }
            Ok(Opds12HostCooldownMetadata {
                id,
                principal: scope.principal,
                library: scope.library,
                revision: NonZeroU64::new(revision as u64).ok_or(AcquisitionError::Integrity)?,
                observed_at,
                not_before,
                last_source: DiscoverySourceId::from_u64(source as u64)?,
                last_run: RecurringOpds12RunId::from_u64(run as u64)?,
                last_generation: NonZeroU32::new(
                    u32::try_from(generation).map_err(|_| AcquisitionError::Integrity)?,
                )
                .ok_or(AcquisitionError::Integrity)?,
                last_hop: hop as u8,
                last_status: status as u16,
                cleared_at,
            })
        },
    )
    .transpose()
}
pub(in crate::persistence) async fn restriction(
    c: &mut SqliteConnection,
    principal: PrincipalId,
    library: LibraryId,
    tag: Option<&[u8; 32]>,
    now: i64,
) -> Result<Option<SourceCooldownDelay>, AcquisitionError> {
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    if !super::installed_transport(c).await? {
        return Ok(None);
    }
    let Some(tag) = tag else { return Ok(None) };
    let row:Option<(Option<i64>,i64)>=sqlx::query_as("SELECT not_before,observed_at FROM recurring_opds12_host_cooldowns WHERE principal_id=? AND library_id=? AND host_tag=?")
        .bind(principal.0 as i64).bind(library.0 as i64).bind(tag.as_slice()).fetch_optional(c).await?;
    crate::persistence::acquisitions::cooldowns::restriction(row.into_iter().collect(), now)
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    op: Opds12RunOperation,
) -> Result<Opds12RunOutcome, AcquisitionError> {
    match op {
        Opds12RunOperation::HostInspect { scope, id } => {
            read(c, scope, id).await.map(Opds12RunOutcome::Host)
        }
        Opds12RunOperation::HostList {
            scope,
            after,
            limit,
        } => {
            let ids:Vec<i64>=sqlx::query_scalar("SELECT id FROM recurring_opds12_host_cooldowns WHERE principal_id=? AND library_id=? AND id>? ORDER BY id LIMIT ?")
                .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(after.map_or(0,|v|v.0)).bind(limit.get()).fetch_all(&mut *c).await?;
            let mut entries = Vec::with_capacity(ids.len());
            for id in &ids {
                entries.push(
                    read(c, scope, Opds12HostCooldownId(*id))
                        .await?
                        .ok_or(AcquisitionError::Integrity)?,
                );
            }
            Ok(Opds12RunOutcome::HostPage(Opds12HostCooldownPage {
                entries,
                last_examined: ids.last().copied().map(Opds12HostCooldownId),
            }))
        }
        Opds12RunOperation::HostClear {
            scope,
            id,
            expected,
        } => {
            if expected.get() >= i64::MAX as u64 {
                return Err(AcquisitionError::InvalidOpds12Run);
            }
            let old = read(c, scope, id)
                .await?
                .ok_or(AcquisitionError::Opds12RunNotFound)?;
            if old.revision.get() == expected.get() + 1 && old.cleared_at.is_some() {
                return Ok(Opds12RunOutcome::HostCleared(Opds12HostCooldownCleared {
                    cooldown: old,
                    replayed: true,
                }));
            }
            if old.revision != expected {
                return Err(AcquisitionError::Opds12RunConflict);
            }
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            if now < 0 {
                return Err(AcquisitionError::Clock);
            }
            let changed=sqlx::query("UPDATE recurring_opds12_host_cooldowns SET revision=revision+1,observed_at=max(observed_at,?),not_before=0,cleared_at=? WHERE id=? AND principal_id=? AND library_id=? AND revision=?")
                .bind(now).bind(now).bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(expected.get() as i64).execute(&mut *c).await?;
            let value = read(c, scope, id)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            if changed.rows_affected() != 1
                || value.revision.get() != expected.get() + 1
                || value.not_before != Some(0)
                || value.cleared_at != Some(now)
                || value.observed_at != old.observed_at.max(now)
            {
                return Err(AcquisitionError::Integrity);
            }
            Ok(Opds12RunOutcome::HostCleared(Opds12HostCooldownCleared {
                cooldown: value,
                replayed: false,
            }))
        }
        _ => Err(AcquisitionError::Integrity),
    }
}
