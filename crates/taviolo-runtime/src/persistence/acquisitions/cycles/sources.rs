//! Stable provider identity is distinct from a mutable alias or source address.
mod bindings;
pub(super) mod configuration;
pub(super) mod opds12_configuration;
pub(super) mod opds12_document;
pub(super) mod opds_catalog;
pub(super) mod opds_configuration;
use super::{
    AcquisitionError, AcquisitionKey, AcquisitionOperation, AcquisitionOutcome, CycleOperation,
    CycleOutcome, Scope,
};
use crate::persistence::store::{RequestError, StoreClient};
pub use bindings::{
    DiscoveryCycleSourceInput, DiscoveryCycleSourceRecord, DiscoveryCycleSourceSaved,
};
pub use configuration::{
    FeedSourceConfigurationInput, FeedSourceConfigurationRecord, FeedSourceConfigurationRef,
    FeedSourceConfigurationSaved, ResolvedFeedSourceConfiguration,
};
pub use opds_catalog::{
    Opds2CatalogInput, Opds2CatalogOrigin, Opds2CatalogRecord, Opds2CatalogRef, Opds2CatalogSaved,
    ResolvedOpds2Catalog,
};
pub use opds_configuration::{
    Opds2SourceConfigurationInput, Opds2SourceConfigurationRecord, Opds2SourceConfigurationRef,
    Opds2SourceConfigurationSaved, ResolvedOpds2SourceConfiguration,
};
pub use opds12_configuration::{
    Opds12SourceConfigurationInput, Opds12SourceConfigurationRecord, Opds12SourceConfigurationRef,
    Opds12SourceConfigurationSaved, ResolvedOpds12SourceConfiguration,
};
pub use opds12_document::{
    Opds12DocumentInput, Opds12DocumentOrigin, Opds12DocumentRecord, Opds12DocumentRef,
    Opds12DocumentSaved, ResolvedOpds12Document,
};
use sqlx::SqliteConnection;
use std::{fmt, num::NonZeroU64};
use taviolo_core::security::{LibraryId, PrincipalId};

fn identifier(value: &str) -> Result<String, AcquisitionError> {
    if value.is_empty()
        || value.len() > 1024
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(AcquisitionError::InvalidDiscoveryIdentifier);
    }
    Ok(value.to_owned())
}
/// One trusted adapter/account identity domain, not an authentication context.
#[derive(Clone, PartialEq, Eq)]
pub struct DiscoverySourceNamespace(String);
impl DiscoverySourceNamespace {
    /// # Errors
    /// Requires the existing bounded case-sensitive ASCII key grammar.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        AcquisitionKey::parse(value).map(|v| Self(v.0))
    }
    /// Explicit exposure to trusted local composition; never a credential.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for DiscoverySourceNamespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiscoverySourceNamespace([REDACTED])")
    }
}
/// Adapter-supplied stable noncredential identifier, never a mutable handle/URL.
#[derive(Clone, PartialEq, Eq)]
pub struct DiscoverySourceIdentifier(String);
impl DiscoverySourceIdentifier {
    /// # Errors
    /// Requires1..1024 UTF8 bytes with no controls or surrounding whitespace.
    /// Exact bytes are retained; provider-specific canonicalization is external.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        identifier(value).map(Self)
    }
    /// Explicit private identifier exposure for its trusted adapter; do not log.
    pub fn expose_identifier(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for DiscoverySourceIdentifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiscoverySourceIdentifier([REDACTED])")
    }
}
/// Mutable lookup name, deliberately separate from stable identifier type.
#[derive(Clone, PartialEq, Eq)]
pub struct DiscoverySourceAliasKey(String);
impl DiscoverySourceAliasKey {
    /// # Errors
    /// Requires the same bounded exact UTF8 shape as a stable identifier.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        identifier(value).map(Self)
    }
    /// Explicit private alias exposure; this name is not an identity or grant.
    pub fn expose_alias(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for DiscoverySourceAliasKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiscoverySourceAliasKey([REDACTED])")
    }
}
/// Positive installation-local source handle; no wire or restore guarantee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoverySourceId(i64);
impl DiscoverySourceId {
    /// # Errors
    /// Rejects zero and handles beyond the positive local signed domain.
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
/// Local alias header identity; it is not the stable source identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoverySourceAliasId(i64);
impl DiscoverySourceAliasId {
    /// # Errors
    /// Rejects zero and out-of-domain local handles.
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoverySourceRecord {
    pub id: DiscoverySourceId,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub namespace: DiscoverySourceNamespace,
    pub identifier: DiscoverySourceIdentifier,
    pub created_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoverySourceRegistered {
    pub source: DiscoverySourceRecord,
    pub replayed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoverySourceAliasRef {
    pub alias: DiscoverySourceAliasId,
    pub revision: NonZeroU64,
}
/// Explicit observation/edit; None means authoritative unbinding, never outage.
#[derive(Clone, Debug)]
pub struct DiscoverySourceAliasInput {
    pub namespace: DiscoverySourceNamespace,
    pub alias: DiscoverySourceAliasKey,
    pub expected_revision: u64,
    pub target: Option<DiscoverySourceId>,
    pub observed_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoverySourceAliasRecord {
    pub reference: DiscoverySourceAliasRef,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub namespace: DiscoverySourceNamespace,
    pub alias: DiscoverySourceAliasKey,
    pub target: Option<DiscoverySourceId>,
    pub observed_at: i64,
    pub current: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoverySourceAliasSaved {
    pub alias: DiscoverySourceAliasRecord,
    pub replayed: bool,
}

pub(in crate::persistence) enum SourceOperation {
    BindCycle {
        scope: Scope,
        input: DiscoveryCycleSourceInput,
    },
    CycleBinding {
        scope: Scope,
        cycle: super::DiscoveryCycleId,
    },
    Register {
        scope: Scope,
        namespace: DiscoverySourceNamespace,
        identifier: DiscoverySourceIdentifier,
    },
    Inspect {
        scope: Scope,
        id: DiscoverySourceId,
    },
    Find {
        scope: Scope,
        namespace: DiscoverySourceNamespace,
        identifier: DiscoverySourceIdentifier,
    },
    Revise {
        scope: Scope,
        input: DiscoverySourceAliasInput,
    },
    Resolve {
        scope: Scope,
        namespace: DiscoverySourceNamespace,
        alias: DiscoverySourceAliasKey,
    },
    Alias {
        scope: Scope,
        reference: DiscoverySourceAliasRef,
    },
}
impl SourceOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::BindCycle { scope, .. }
            | Self::CycleBinding { scope, .. }
            | Self::Register { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Find { scope, .. }
            | Self::Revise { scope, .. }
            | Self::Resolve { scope, .. }
            | Self::Alias { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum SourceOutcome {
    CycleBound(DiscoveryCycleSourceSaved),
    CycleBinding(Option<DiscoveryCycleSourceRecord>),
    Registered(DiscoverySourceRegistered),
    Record(Option<DiscoverySourceRecord>),
    Revised(DiscoverySourceAliasSaved),
    Alias(Option<DiscoverySourceAliasRecord>),
}
impl StoreClient {
    async fn source_identity(
        &self,
        operation: SourceOperation,
    ) -> Result<SourceOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Source(
                operation,
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Source(value)) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Registers/replays a stable exact scoped provider ID, not an alias or URL.
    ///
    /// # Errors
    /// Requires current grant/operator decision and confirmed stored identity.
    pub async fn register_discovery_source(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        namespace: &DiscoverySourceNamespace,
        identifier: &DiscoverySourceIdentifier,
    ) -> Result<DiscoverySourceRegistered, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .source_identity(SourceOperation::Register {
                scope,
                namespace: namespace.clone(),
                identifier: identifier.clone(),
            })
            .await?
        {
            SourceOutcome::Registered(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads an own-scope stable source without opening source key material.
    ///
    /// # Errors
    /// Requires current permission and valid prepared metadata.
    pub async fn inspect_discovery_source(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: DiscoverySourceId,
    ) -> Result<Option<DiscoverySourceRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .source_identity(SourceOperation::Inspect { scope, id })
            .await?
        {
            SourceOutcome::Record(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Finds exact stable identity bytes in this scope/namespace, not display text.
    ///
    /// # Errors
    /// Requires current permission; this is no cross-account alias inference.
    pub async fn find_discovery_source(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        namespace: &DiscoverySourceNamespace,
        identifier: &DiscoverySourceIdentifier,
    ) -> Result<Option<DiscoverySourceRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .source_identity(SourceOperation::Find {
                scope,
                namespace: namespace.clone(),
                identifier: identifier.clone(),
            })
            .await?
        {
            SourceOutcome::Record(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Appends/replays one exact mutable-alias observation with expected-head CAS.
    /// Old stable source IDs and pinned work never change when a name is rebound.
    ///
    /// # Errors
    /// Requires current grants and exact body/target scope/namespace. None is an
    /// explicit authoritative unbinding, not automatic treatment of fetch failure.
    pub async fn revise_discovery_source_alias(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: DiscoverySourceAliasInput,
    ) -> Result<DiscoverySourceAliasSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if input.expected_revision >= i64::MAX as u64 {
            return Err(RequestError::Operation(AcquisitionError::InvalidId));
        }
        if input.observed_at < 0 {
            return Err(RequestError::Operation(AcquisitionError::Clock));
        }
        match self
            .source_identity(SourceOperation::Revise { scope, input })
            .await?
        {
            SourceOutcome::Revised(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Observes the current alias head, including an explicit unbound observation.
    /// The caller must pin a stable target, not re-resolve this alias at effect time.
    ///
    /// # Errors
    /// Requires current scope/grant and consistent target/head metadata.
    pub async fn resolve_discovery_source_alias(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        namespace: &DiscoverySourceNamespace,
        alias: &DiscoverySourceAliasKey,
    ) -> Result<Option<DiscoverySourceAliasRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .source_identity(SourceOperation::Resolve {
                scope,
                namespace: namespace.clone(),
                alias: alias.clone(),
            })
            .await?
        {
            SourceOutcome::Alias(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads an exact immutable alias revision and its current-head observation.
    ///
    /// # Errors
    /// Requires current permission and a representable local revision.
    pub async fn inspect_discovery_source_alias(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: DiscoverySourceAliasRef,
    ) -> Result<Option<DiscoverySourceAliasRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        alias_revision(reference).map_err(RequestError::Operation)?;
        match self
            .source_identity(SourceOperation::Alias { scope, reference })
            .await?
        {
            SourceOutcome::Alias(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
fn source_id(id: i64) -> Result<DiscoverySourceId, AcquisitionError> {
    DiscoverySourceId::from_u64(u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?)
}
fn alias_reference(id: i64, revision: i64) -> Result<DiscoverySourceAliasRef, AcquisitionError> {
    Ok(DiscoverySourceAliasRef {
        alias: DiscoverySourceAliasId::from_u64(
            u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?,
        )?,
        revision: u64::try_from(revision)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(AcquisitionError::Integrity)?,
    })
}
fn alias_revision(reference: DiscoverySourceAliasRef) -> Result<i64, AcquisitionError> {
    i64::try_from(reference.revision.get()).map_err(|_| AcquisitionError::InvalidId)
}
async fn read_source(
    c: &mut SqliteConnection,
    scope: Scope,
    id: DiscoverySourceId,
) -> Result<Option<DiscoverySourceRecord>, AcquisitionError> {
    let raw:Option<(String,String,i64)>=sqlx::query_as("SELECT namespace_key,identifier,created_at FROM discovery_sources WHERE id=? AND principal_id=? AND library_id=?")
        .bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    raw.map(|(namespace, identifier, created_at)| {
        if created_at < 0 {
            return Err(AcquisitionError::Integrity);
        }
        Ok(DiscoverySourceRecord {
            id,
            principal: scope.principal,
            library: scope.library,
            namespace: DiscoverySourceNamespace::parse(&namespace)
                .map_err(|_| AcquisitionError::Integrity)?,
            identifier: DiscoverySourceIdentifier::parse(&identifier)
                .map_err(|_| AcquisitionError::Integrity)?,
            created_at,
        })
    })
    .transpose()
}
async fn find_source(
    c: &mut SqliteConnection,
    scope: Scope,
    namespace: &DiscoverySourceNamespace,
    identifier: &DiscoverySourceIdentifier,
) -> Result<Option<DiscoverySourceRecord>, AcquisitionError> {
    let id:Option<i64>=sqlx::query_scalar("SELECT id FROM discovery_sources WHERE principal_id=? AND library_id=? AND namespace_key=? AND identifier=?")
        .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&namespace.0).bind(&identifier.0).fetch_optional(&mut *c).await?;
    match id {
        Some(id) => read_source(c, scope, source_id(id)?)
            .await?
            .ok_or(AcquisitionError::Integrity)
            .map(Some),
        None => Ok(None),
    }
}
type StoredAlias = (String, String, i64, Option<i64>, i64, bool);
async fn read_alias(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: DiscoverySourceAliasRef,
) -> Result<Option<DiscoverySourceAliasRecord>, AcquisitionError> {
    let revision = alias_revision(reference)?;
    let raw:Option<StoredAlias>=sqlx::query_as("SELECT h.namespace_key,h.alias_key,h.head_revision,r.target_source_id,r.observed_at,EXISTS(SELECT 1 FROM discovery_source_alias_revisions x WHERE x.alias_id=h.id AND x.revision=h.head_revision) FROM discovery_source_aliases h JOIN discovery_source_alias_revisions r ON r.alias_id=h.id WHERE h.id=? AND h.principal_id=? AND h.library_id=? AND r.revision=?")
        .bind(reference.alias.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(revision).fetch_optional(&mut *c).await?;
    let Some((namespace, alias, head, target, observed_at, head_exists)) = raw else {
        return Ok(None);
    };
    if head < revision || !head_exists || observed_at < 0 {
        return Err(AcquisitionError::Integrity);
    }
    let namespace =
        DiscoverySourceNamespace::parse(&namespace).map_err(|_| AcquisitionError::Integrity)?;
    let alias = DiscoverySourceAliasKey::parse(&alias).map_err(|_| AcquisitionError::Integrity)?;
    let target = target.map(source_id).transpose()?;
    if let Some(target) = target {
        let bound = read_source(c, scope, target)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
        if bound.namespace != namespace {
            return Err(AcquisitionError::Integrity);
        }
    }
    Ok(Some(DiscoverySourceAliasRecord {
        reference,
        principal: scope.principal,
        library: scope.library,
        namespace,
        alias,
        target,
        observed_at,
        current: head == revision,
    }))
}
async fn alias_header(
    c: &mut SqliteConnection,
    scope: Scope,
    namespace: &DiscoverySourceNamespace,
    alias: &DiscoverySourceAliasKey,
) -> Result<Option<(i64, i64)>, AcquisitionError> {
    sqlx::query_as("SELECT id,head_revision FROM discovery_source_aliases WHERE principal_id=? AND library_id=? AND namespace_key=? AND alias_key=?")
        .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&namespace.0).bind(&alias.0).fetch_optional(c).await.map_err(Into::into)
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    operation: SourceOperation,
) -> Result<SourceOutcome, AcquisitionError> {
    match operation {
        SourceOperation::BindCycle { scope, input } => bindings::bind(c, scope, input)
            .await
            .map(SourceOutcome::CycleBound),
        SourceOperation::CycleBinding { scope, cycle } => bindings::read(c, scope, cycle)
            .await
            .map(SourceOutcome::CycleBinding),
        SourceOperation::Register {
            scope,
            namespace,
            identifier,
        } => {
            if let Some(source) = find_source(c, scope, &namespace, &identifier).await? {
                return Ok(SourceOutcome::Registered(DiscoverySourceRegistered {
                    source,
                    replayed: true,
                }));
            }
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            if now < 0 {
                return Err(AcquisitionError::Clock);
            }
            let id:Option<i64>=sqlx::query_scalar("INSERT INTO discovery_sources(principal_id,library_id,namespace_key,identifier,created_at) VALUES(?,?,?,?,?) RETURNING id")
                .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&namespace.0).bind(&identifier.0).bind(now).fetch_optional(&mut *c).await?;
            let source = read_source(c, scope, source_id(id.ok_or(AcquisitionError::Integrity)?)?)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            if source.namespace != namespace
                || source.identifier != identifier
                || source.created_at != now
            {
                return Err(AcquisitionError::Integrity);
            }
            Ok(SourceOutcome::Registered(DiscoverySourceRegistered {
                source,
                replayed: false,
            }))
        }
        SourceOperation::Inspect { scope, id } => {
            read_source(c, scope, id).await.map(SourceOutcome::Record)
        }
        SourceOperation::Find {
            scope,
            namespace,
            identifier,
        } => find_source(c, scope, &namespace, &identifier)
            .await
            .map(SourceOutcome::Record),
        SourceOperation::Revise { scope, input } => revise_alias(c, scope, input)
            .await
            .map(SourceOutcome::Revised),
        SourceOperation::Alias { scope, reference } => read_alias(c, scope, reference)
            .await
            .map(SourceOutcome::Alias),
        SourceOperation::Resolve {
            scope,
            namespace,
            alias,
        } => {
            let header = alias_header(c, scope, &namespace, &alias).await?;
            let value = match header {
                Some((id, head)) => Some(
                    read_alias(c, scope, alias_reference(id, head)?)
                        .await?
                        .ok_or(AcquisitionError::Integrity)?,
                ),
                None => None,
            };
            Ok(SourceOutcome::Alias(value))
        }
    }
}
async fn revise_alias(
    c: &mut SqliteConnection,
    scope: Scope,
    input: DiscoverySourceAliasInput,
) -> Result<DiscoverySourceAliasSaved, AcquisitionError> {
    let expected =
        i64::try_from(input.expected_revision).map_err(|_| AcquisitionError::InvalidId)?;
    let next = expected.checked_add(1).ok_or(AcquisitionError::InvalidId)?;
    let header = alias_header(c, scope, &input.namespace, &input.alias).await?;
    let id = if let Some((id, head)) = header {
        // A persisted header must already have its acknowledged current body.
        // An incomplete stored edit is corruption, not a request to repair it.
        if head <= 0
            || read_alias(c, scope, alias_reference(id, head)?)
                .await?
                .is_none()
        {
            return Err(AcquisitionError::Integrity);
        }
        if let Some(alias) = read_alias(c, scope, alias_reference(id, next)?).await? {
            if alias.target != input.target || alias.observed_at != input.observed_at {
                return Err(AcquisitionError::SourceConflict);
            }
            return Ok(DiscoverySourceAliasSaved {
                alias,
                replayed: true,
            });
        }
        if head != expected {
            return Err(AcquisitionError::SourceConflict);
        }
        id
    } else {
        if expected != 0 {
            return Err(AcquisitionError::SourceConflict);
        }
        let id:Option<i64>=sqlx::query_scalar("INSERT INTO discovery_source_aliases(principal_id,library_id,namespace_key,alias_key) VALUES(?,?,?,?) RETURNING id")
            .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&input.namespace.0).bind(&input.alias.0).fetch_optional(&mut *c).await?;
        id.ok_or(AcquisitionError::Integrity)?
    };
    if let Some(target) = input.target {
        let source = read_source(c, scope, target)
            .await?
            .ok_or(AcquisitionError::SourceConflict)?;
        if source.namespace != input.namespace {
            return Err(AcquisitionError::SourceConflict);
        }
    }
    let inserted=sqlx::query("INSERT INTO discovery_source_alias_revisions(alias_id,revision,target_source_id,observed_at) VALUES(?,?,?,?)")
        .bind(id).bind(next).bind(input.target.map(|id|id.0)).bind(input.observed_at).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let alias = read_alias(c, scope, alias_reference(id, next)?)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if !alias.current
        || alias.target != input.target
        || alias.observed_at != input.observed_at
        || alias.namespace != input.namespace
        || alias.alias != input.alias
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(DiscoverySourceAliasSaved {
        alias,
        replayed: false,
    })
}

pub(super) async fn read_cycle_binding(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: super::DiscoveryCycleId,
) -> Result<Option<DiscoveryCycleSourceRecord>, AcquisitionError> {
    bindings::read(c, scope, cycle).await
}
