//! Immutable selected-source provenance, not a discovery-page or work authority.
use super::{
    AcquisitionError, DiscoverySourceAliasRef, DiscoverySourceId, Scope, SourceOperation,
    SourceOutcome, alias_reference, alias_revision, read_alias, read_source, source_id,
};
use crate::persistence::{
    acquisitions::DiscoveryCycleId,
    store::{RequestError, StoreClient},
};
use sqlx::SqliteConnection;
use taviolo_core::security::{LibraryId, PrincipalId};

/// Explicit source selection for an existing empty open cycle.
/// An exact historical alias observation is optional provenance, not a live lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryCycleSourceInput {
    pub cycle: DiscoveryCycleId,
    pub source: DiscoverySourceId,
    pub alias: Option<DiscoverySourceAliasRef>,
}
/// Immutable installation-local selection. It is no grant or execution snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryCycleSourceRecord {
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub cycle: DiscoveryCycleId,
    pub source: DiscoverySourceId,
    pub alias: Option<DiscoverySourceAliasRef>,
    pub bound_at: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryCycleSourceSaved {
    pub binding: DiscoveryCycleSourceRecord,
    pub replayed: bool,
}
impl StoreClient {
    /// Pins a stable identity and optional exact alias provenance before admission.
    /// Identical retry preserves the original binding after admission or closure.
    ///
    /// # Errors
    /// Requires current grant/operator decision and exact scoped source/provenance.
    /// New binding cannot retroactively attribute already admitted or closed work.
    pub async fn bind_discovery_cycle_source(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: DiscoveryCycleSourceInput,
    ) -> Result<DiscoveryCycleSourceSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if let Some(reference) = input.alias {
            alias_revision(reference).map_err(RequestError::Operation)?;
        }
        match self
            .source_identity(SourceOperation::BindCycle { scope, input })
            .await?
        {
            SourceOutcome::CycleBound(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Observes the immutable binding in the current scope without resolving a name.
    /// Unknown or unbound cycles return None; no source key is opened.
    ///
    /// # Errors
    /// Requires current permission and consistent source/provenance metadata.
    pub async fn inspect_discovery_cycle_source(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        cycle: DiscoveryCycleId,
    ) -> Result<Option<DiscoveryCycleSourceRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .source_identity(SourceOperation::CycleBinding { scope, cycle })
            .await?
        {
            SourceOutcome::CycleBinding(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
type StoredBinding = (i64, Option<i64>, Option<i64>, i64);
pub(super) async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<DiscoveryCycleSourceRecord>, AcquisitionError> {
    let raw: Option<StoredBinding> = sqlx::query_as("SELECT b.source_id,b.alias_id,b.alias_revision,b.bound_at FROM discovery_cycle_sources b JOIN discovery_cycles c ON c.id=b.cycle_id WHERE c.id=? AND c.principal_id=? AND c.library_id=?")
        .bind(cycle.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let Some((source, alias, revision, bound_at)) = raw else {
        return Ok(None);
    };
    if bound_at < 0 {
        return Err(AcquisitionError::Integrity);
    }
    let source = source_id(source)?;
    let alias = match (alias, revision) {
        (None, None) => None,
        (Some(id), Some(revision)) => Some(alias_reference(id, revision)?),
        _ => return Err(AcquisitionError::Integrity),
    };
    validate(c, scope, source, alias, AcquisitionError::Integrity).await?;
    Ok(Some(DiscoveryCycleSourceRecord {
        principal: scope.principal,
        library: scope.library,
        cycle,
        source,
        alias,
        bound_at,
    }))
}
async fn validate(
    c: &mut SqliteConnection,
    scope: Scope,
    source: DiscoverySourceId,
    alias: Option<DiscoverySourceAliasRef>,
    mismatch: AcquisitionError,
) -> Result<(), AcquisitionError> {
    let source = read_source(c, scope, source).await?.ok_or(mismatch)?;
    if let Some(reference) = alias {
        let observation = read_alias(c, scope, reference).await?.ok_or(mismatch)?;
        if observation.target != Some(source.id) || observation.namespace != source.namespace {
            return Err(mismatch);
        }
    }
    Ok(())
}
pub(super) async fn bind(
    c: &mut SqliteConnection,
    scope: Scope,
    input: DiscoveryCycleSourceInput,
) -> Result<DiscoveryCycleSourceSaved, AcquisitionError> {
    if let Some(binding) = read(c, scope, input.cycle).await? {
        if binding.source != input.source || binding.alias != input.alias {
            return Err(AcquisitionError::SourceConflict);
        }
        return Ok(DiscoveryCycleSourceSaved {
            binding,
            replayed: true,
        });
    }
    let cycle = super::super::read(c, scope, input.cycle)
        .await?
        .ok_or(AcquisitionError::CycleNotFound)?;
    if cycle.closed {
        return Err(AcquisitionError::CycleClosed);
    }
    if cycle.admitted != 0 {
        return Err(AcquisitionError::CycleConflict);
    }
    validate(
        c,
        scope,
        input.source,
        input.alias,
        AcquisitionError::SourceConflict,
    )
    .await?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let inserted = sqlx::query("INSERT INTO discovery_cycle_sources(cycle_id,source_id,alias_id,alias_revision,bound_at) VALUES(?,?,?,?,?)")
        .bind(input.cycle.0).bind(input.source.0).bind(input.alias.map(|v|v.alias.0))
        .bind(input.alias.map(|v|v.revision.get() as i64)).bind(now).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let binding = read(c, scope, input.cycle)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if binding.source != input.source || binding.alias != input.alias || binding.bound_at != now {
        return Err(AcquisitionError::Integrity);
    }
    Ok(DiscoveryCycleSourceSaved {
        binding,
        replayed: false,
    })
}
