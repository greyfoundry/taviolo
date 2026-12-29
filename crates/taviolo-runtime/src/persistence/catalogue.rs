//! Installation-local logical items and exact provider identity/source provenance.
//! Registration is metadata, not discovery completeness, custody or completion.
use super::{
    local_authority::{self, AuthorityOperation, AuthorityOutcome},
    store::{RequestError, StoreClient},
};
use crate::persistence::acquisitions::{DiscoverySourceId, DiscoverySourceNamespace};
use sqlx::{Connection, SqliteConnection};
use std::fmt;
use taviolo_core::security::{Action, LibraryId, PrincipalId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogueError {
    Denied,
    InvalidIdentifier,
    InvalidId,
    NotFound,
    Storage,
    Integrity,
    Clock,
    OutcomeUnknown,
}
impl fmt::Display for CatalogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Denied => "catalogue operation is not permitted",
            Self::InvalidIdentifier => "catalogue item identifier is invalid",
            Self::InvalidId => "catalogue handle is invalid",
            Self::NotFound => "catalogue source or item is unavailable",
            Self::Storage => "catalogue storage failed",
            Self::Integrity => "catalogue state is incompatible",
            Self::Clock => "catalogue registration time is unavailable",
            Self::OutcomeUnknown => {
                "catalogue outcome unknown; retry the identical registration after closure"
            }
        })
    }
}
impl std::error::Error for CatalogueError {}
impl From<sqlx::Error> for CatalogueError {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}
/// Exact adapter-native noncredential identity; canonicalization belongs to its adapter.
#[derive(Clone, PartialEq, Eq)]
pub struct SourceItemIdentifier(String);
impl SourceItemIdentifier {
    /// # Errors
    /// Requires 1–1024 exact UTF-8 bytes without controls or surrounding whitespace.
    pub fn parse(value: &str) -> Result<Self, CatalogueError> {
        if value.is_empty()
            || value.len() > 1024
            || value.trim() != value
            || value.chars().any(char::is_control)
        {
            return Err(CatalogueError::InvalidIdentifier);
        }
        Ok(Self(value.to_owned()))
    }
    /// Explicit private exposure for trusted adapter composition; do not log.
    pub fn expose_identifier(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for SourceItemIdentifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SourceItemIdentifier([REDACTED])")
    }
}
/// Positive local logical-item handle, distinct from jobs, assets and blobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentItemId(i64);
impl ContentItemId {
    /// # Errors
    /// Rejects zero and handles outside the positive signed local domain.
    pub fn from_u64(value: u64) -> Result<Self, CatalogueError> {
        i64::try_from(value)
            .ok()
            .filter(|n| *n > 0)
            .map(Self)
            .ok_or(CatalogueError::InvalidId)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
/// Positive local provider-identity handle, separate from its logical item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceItemIdentityId(i64);
impl SourceItemIdentityId {
    /// # Errors
    /// Rejects zero and handles outside the positive signed local domain.
    pub fn from_u64(value: u64) -> Result<Self, CatalogueError> {
        i64::try_from(value)
            .ok()
            .filter(|n| *n > 0)
            .map(Self)
            .ok_or(CatalogueError::InvalidId)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentItemRecord {
    pub id: ContentItemId,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub registered_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceItemIdentityRecord {
    pub id: SourceItemIdentityId,
    pub item: ContentItemId,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub namespace: DiscoverySourceNamespace,
    pub identifier: SourceItemIdentifier,
    pub registered_at: i64,
}
/// First native registration of this source/identity link, not a publication date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceItemProvenance {
    pub source: DiscoverySourceId,
    pub identity: SourceItemIdentityId,
    pub registered_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceItemLookup {
    pub item: ContentItemRecord,
    pub identity: SourceItemIdentityRecord,
    pub provenance: Option<SourceItemProvenance>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceItemRegistered {
    pub item: ContentItemRecord,
    pub identity: SourceItemIdentityRecord,
    pub provenance: SourceItemProvenance,
    pub replayed: bool,
}
#[derive(Clone, Copy)]
pub(super) struct Scope {
    principal: PrincipalId,
    library: LibraryId,
    permits: bool,
}
impl Scope {
    fn new(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
    ) -> Result<Self, RequestError<CatalogueError>> {
        AuthorityOperation::check(principal, library, Action::CreateJob, permits)
            .ok_or(RequestError::Operation(CatalogueError::Denied))?;
        Ok(Self {
            principal,
            library,
            permits,
        })
    }
}
pub(super) enum CatalogueOperation {
    Register {
        scope: Scope,
        source: DiscoverySourceId,
        identifier: SourceItemIdentifier,
    },
    Find {
        scope: Scope,
        source: DiscoverySourceId,
        identifier: SourceItemIdentifier,
    },
    Item {
        scope: Scope,
        id: ContentItemId,
    },
    Identity {
        scope: Scope,
        id: SourceItemIdentityId,
    },
}
impl CatalogueOperation {
    fn scope(&self) -> Scope {
        match self {
            Self::Register { scope, .. }
            | Self::Find { scope, .. }
            | Self::Item { scope, .. }
            | Self::Identity { scope, .. } => *scope,
        }
    }
}
pub(super) enum CatalogueOutcome {
    Registered(SourceItemRegistered),
    Found(Option<SourceItemLookup>),
    Item(Option<ContentItemRecord>),
    Identity(Option<SourceItemIdentityRecord>),
}
impl StoreClient {
    /// Registers a stable provider item and its distinct source provenance.
    ///
    /// # Errors
    /// Requires current source scope/grants and atomic confirmed metadata.
    pub async fn register_source_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
        identifier: &SourceItemIdentifier,
    ) -> Result<SourceItemRegistered, RequestError<CatalogueError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .catalogue(CatalogueOperation::Register {
                scope,
                source,
                identifier: identifier.clone(),
            })
            .await?
        {
            CatalogueOutcome::Registered(r) => Ok(r),
            _ => Err(RequestError::Operation(CatalogueError::Integrity)),
        }
    }
    /// Looks up the canonical identity without claiming observation by this source.
    ///
    /// # Errors
    /// Requires current scope/grants; unknown/foreign metadata is unavailable.
    pub async fn find_source_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        source: DiscoverySourceId,
        identifier: &SourceItemIdentifier,
    ) -> Result<Option<SourceItemLookup>, RequestError<CatalogueError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .catalogue(CatalogueOperation::Find {
                scope,
                source,
                identifier: identifier.clone(),
            })
            .await?
        {
            CatalogueOutcome::Found(r) => Ok(r),
            _ => Err(RequestError::Operation(CatalogueError::Integrity)),
        }
    }
    /// Reads an exact own-scope logical item independently of bytes or jobs.
    ///
    /// # Errors
    /// Requires current scope/grants and valid prepared metadata.
    pub async fn inspect_content_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: ContentItemId,
    ) -> Result<Option<ContentItemRecord>, RequestError<CatalogueError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .catalogue(CatalogueOperation::Item { scope, id })
            .await?
        {
            CatalogueOutcome::Item(r) => Ok(r),
            _ => Err(RequestError::Operation(CatalogueError::Integrity)),
        }
    }
    /// Reads an exact own-scope provider identity with redacted Debug fields.
    ///
    /// # Errors
    /// Requires current scope/grants and valid prepared metadata.
    pub async fn inspect_source_item_identity(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: SourceItemIdentityId,
    ) -> Result<Option<SourceItemIdentityRecord>, RequestError<CatalogueError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .catalogue(CatalogueOperation::Identity { scope, id })
            .await?
        {
            CatalogueOutcome::Identity(r) => Ok(r),
            _ => Err(RequestError::Operation(CatalogueError::Integrity)),
        }
    }
}
async fn authorize(c: &mut SqliteConnection, scope: Scope) -> Result<(), CatalogueError> {
    let operation = AuthorityOperation::check(
        scope.principal,
        scope.library,
        Action::CreateJob,
        scope.permits,
    )
    .ok_or(CatalogueError::Denied)?;
    match local_authority::apply(c, operation)
        .await
        .map_err(|_| CatalogueError::Storage)?
    {
        AuthorityOutcome::Allowed(true) => Ok(()),
        AuthorityOutcome::Allowed(false) => Err(CatalogueError::Denied),
        _ => Err(CatalogueError::Integrity),
    }
}
fn item_id(raw: i64) -> Result<ContentItemId, CatalogueError> {
    ContentItemId::from_u64(raw as u64).map_err(|_| CatalogueError::Integrity)
}
fn identity_id(raw: i64) -> Result<SourceItemIdentityId, CatalogueError> {
    SourceItemIdentityId::from_u64(raw as u64).map_err(|_| CatalogueError::Integrity)
}
async fn source_namespace(
    c: &mut SqliteConnection,
    scope: Scope,
    source: DiscoverySourceId,
) -> Result<Option<DiscoverySourceNamespace>, CatalogueError> {
    let row:Option<Option<String>>=sqlx::query_scalar("SELECT CASE WHEN length(CAST(namespace_key AS BLOB)) BETWEEN 1 AND 64 THEN namespace_key END FROM discovery_sources WHERE id=? AND principal_id=? AND library_id=?")
        .bind(source.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    row.map(|v| {
        DiscoverySourceNamespace::parse(&v.ok_or(CatalogueError::Integrity)?)
            .map_err(|_| CatalogueError::Integrity)
    })
    .transpose()
}
async fn read_item(
    c: &mut SqliteConnection,
    scope: Scope,
    id: ContentItemId,
) -> Result<Option<ContentItemRecord>, CatalogueError> {
    let time: Option<i64> = sqlx::query_scalar(
        "SELECT registered_at FROM catalogue_items WHERE id=? AND principal_id=? AND library_id=?",
    )
    .bind(id.0)
    .bind(scope.principal.0 as i64)
    .bind(scope.library.0 as i64)
    .fetch_optional(c)
    .await?;
    time.map(|registered_at| {
        if registered_at < 0 {
            return Err(CatalogueError::Integrity);
        }
        Ok(ContentItemRecord {
            id,
            principal: scope.principal,
            library: scope.library,
            registered_at,
        })
    })
    .transpose()
}
async fn read_identity(
    c: &mut SqliteConnection,
    scope: Scope,
    id: SourceItemIdentityId,
) -> Result<Option<SourceItemIdentityRecord>, CatalogueError> {
    let row:Option<(i64,Option<String>,Option<String>,i64)>=sqlx::query_as("SELECT item_id,CASE WHEN length(CAST(namespace_key AS BLOB)) BETWEEN 1 AND 64 THEN namespace_key END,CASE WHEN length(CAST(identifier AS BLOB)) BETWEEN 1 AND 1024 THEN identifier END,registered_at FROM catalogue_item_identities WHERE id=? AND principal_id=? AND library_id=?")
        .bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    row.map(|(item, namespace, identifier, registered_at)| {
        if registered_at < 0 {
            return Err(CatalogueError::Integrity);
        }
        Ok(SourceItemIdentityRecord {
            id,
            item: item_id(item)?,
            principal: scope.principal,
            library: scope.library,
            namespace: DiscoverySourceNamespace::parse(
                &namespace.ok_or(CatalogueError::Integrity)?,
            )
            .map_err(|_| CatalogueError::Integrity)?,
            identifier: SourceItemIdentifier::parse(&identifier.ok_or(CatalogueError::Integrity)?)
                .map_err(|_| CatalogueError::Integrity)?,
            registered_at,
        })
    })
    .transpose()
}
async fn find_identity(
    c: &mut SqliteConnection,
    scope: Scope,
    namespace: &DiscoverySourceNamespace,
    identifier: &SourceItemIdentifier,
) -> Result<Option<SourceItemIdentityRecord>, CatalogueError> {
    let id:Option<i64>=sqlx::query_scalar("SELECT id FROM catalogue_item_identities WHERE principal_id=? AND library_id=? AND namespace_key=? AND identifier=?")
        .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(namespace.as_str()).bind(&identifier.0).fetch_optional(&mut *c).await?;
    match id {
        None => Ok(None),
        Some(id) => read_identity(c, scope, identity_id(id)?).await,
    }
}
async fn provenance(
    c: &mut SqliteConnection,
    source: DiscoverySourceId,
    identity: SourceItemIdentityId,
) -> Result<Option<SourceItemProvenance>, CatalogueError> {
    let time: Option<i64> = sqlx::query_scalar(
        "SELECT registered_at FROM catalogue_source_items WHERE source_id=? AND identity_id=?",
    )
    .bind(source.get() as i64)
    .bind(identity.0)
    .fetch_optional(c)
    .await?;
    time.map(|registered_at| {
        if registered_at < 0 {
            return Err(CatalogueError::Integrity);
        }
        Ok(SourceItemProvenance {
            source,
            identity,
            registered_at,
        })
    })
    .transpose()
}
async fn find(
    c: &mut SqliteConnection,
    scope: Scope,
    source: DiscoverySourceId,
    identifier: &SourceItemIdentifier,
) -> Result<Option<SourceItemLookup>, CatalogueError> {
    let Some(namespace) = source_namespace(c, scope, source).await? else {
        return Ok(None);
    };
    let Some(identity) = find_identity(c, scope, &namespace, identifier).await? else {
        return Ok(None);
    };
    let item = read_item(c, scope, identity.item)
        .await?
        .ok_or(CatalogueError::Integrity)?;
    let provenance = provenance(c, source, identity.id).await?;
    Ok(Some(SourceItemLookup {
        item,
        identity,
        provenance,
    }))
}
async fn register(
    c: &mut SqliteConnection,
    scope: Scope,
    source: DiscoverySourceId,
    identifier: &SourceItemIdentifier,
) -> Result<SourceItemRegistered, CatalogueError> {
    let namespace = source_namespace(c, scope, source)
        .await?
        .ok_or(CatalogueError::NotFound)?;
    let found = find_identity(c, scope, &namespace, identifier).await?;
    if let Some(identity) = &found {
        let item = read_item(c, scope, identity.item)
            .await?
            .ok_or(CatalogueError::Integrity)?;
        if let Some(provenance) = provenance(c, source, identity.id).await? {
            return Ok(SourceItemRegistered {
                item,
                identity: identity.clone(),
                provenance,
                replayed: true,
            });
        }
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(CatalogueError::Clock);
    }
    let identity = if let Some(identity) = found {
        identity
    } else {
        let id:Option<i64>=sqlx::query_scalar("INSERT INTO catalogue_items(principal_id,library_id,registered_at) VALUES(?,?,?) RETURNING id").bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(now).fetch_optional(&mut *c).await?;
        let item = item_id(id.ok_or(CatalogueError::Integrity)?)?;
        let stored = read_item(c, scope, item)
            .await?
            .ok_or(CatalogueError::Integrity)?;
        if stored.registered_at != now {
            return Err(CatalogueError::Integrity);
        }
        let id:Option<i64>=sqlx::query_scalar("INSERT INTO catalogue_item_identities(principal_id,library_id,namespace_key,identifier,item_id,registered_at) VALUES(?,?,?,?,?,?) RETURNING id")
            .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(namespace.as_str()).bind(&identifier.0).bind(item.0).bind(now).fetch_optional(&mut *c).await?;
        let identity = read_identity(c, scope, identity_id(id.ok_or(CatalogueError::Integrity)?)?)
            .await?
            .ok_or(CatalogueError::Integrity)?;
        if identity.item != item
            || identity.namespace != namespace
            || identity.identifier != *identifier
            || identity.registered_at != now
        {
            return Err(CatalogueError::Integrity);
        }
        identity
    };
    let item = read_item(c, scope, identity.item)
        .await?
        .ok_or(CatalogueError::Integrity)?;
    if let Some(provenance) = provenance(c, source, identity.id).await? {
        return Ok(SourceItemRegistered {
            item,
            identity,
            provenance,
            replayed: true,
        });
    }
    let inserted = sqlx::query(
        "INSERT INTO catalogue_source_items(source_id,identity_id,registered_at) VALUES(?,?,?)",
    )
    .bind(source.get() as i64)
    .bind(identity.id.0)
    .bind(now)
    .execute(&mut *c)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(CatalogueError::Integrity);
    }
    let provenance = provenance(c, source, identity.id)
        .await?
        .ok_or(CatalogueError::Integrity)?;
    if provenance.registered_at != now {
        return Err(CatalogueError::Integrity);
    }
    Ok(SourceItemRegistered {
        item,
        identity,
        provenance,
        replayed: false,
    })
}
/// Composes registration inside an already-held owner and caller transaction.
/// This function starts no transaction and never reacquires an installation root.
pub(in crate::persistence) async fn register_on_connection(
    c: &mut SqliteConnection,
    principal: PrincipalId,
    library: LibraryId,
    operator_permits: bool,
    source: DiscoverySourceId,
    identifier: &SourceItemIdentifier,
) -> Result<SourceItemRegistered, CatalogueError> {
    let scope =
        Scope::new(principal, library, operator_permits).map_err(|_| CatalogueError::Denied)?;
    authorize(c, scope).await?;
    register(c, scope, source, identifier).await
}

pub(super) async fn apply(
    c: &mut SqliteConnection,
    operation: CatalogueOperation,
) -> Result<CatalogueOutcome, CatalogueError> {
    let mut tx = if matches!(operation, CatalogueOperation::Register { .. }) {
        c.begin_with("BEGIN IMMEDIATE").await?
    } else {
        c.begin().await?
    };
    let outcome = async {
        let scope = operation.scope();
        if !matches!(operation, CatalogueOperation::Register { .. }) {
            authorize(&mut tx, scope).await?;
        }
        match operation {
            CatalogueOperation::Register {
                scope,
                source,
                identifier,
            } => register_on_connection(
                &mut tx,
                scope.principal,
                scope.library,
                scope.permits,
                source,
                &identifier,
            )
            .await
            .map(CatalogueOutcome::Registered),
            CatalogueOperation::Find {
                scope,
                source,
                identifier,
            } => find(&mut tx, scope, source, &identifier)
                .await
                .map(CatalogueOutcome::Found),
            CatalogueOperation::Item { scope, id } => read_item(&mut tx, scope, id)
                .await
                .map(CatalogueOutcome::Item),
            CatalogueOperation::Identity { scope, id } => read_identity(&mut tx, scope, id)
                .await
                .map(CatalogueOutcome::Identity),
        }
    }
    .await;
    match outcome {
        Ok(value) => {
            tx.commit()
                .await
                .map_err(|_| CatalogueError::OutcomeUnknown)?;
            Ok(value)
        }
        Err(error) => {
            tx.rollback()
                .await
                .map_err(|_| CatalogueError::OutcomeUnknown)?;
            Err(error)
        }
    }
}

/// Reads an existing source-native identity and its actual provenance in the caller transaction.
pub(in crate::persistence) async fn source_identity_on_connection(
    c: &mut SqliteConnection,
    principal: PrincipalId,
    library: LibraryId,
    source: DiscoverySourceId,
    id: SourceItemIdentityId,
) -> Result<Option<SourceItemIdentityRecord>, CatalogueError> {
    let scope = Scope::new(principal, library, true).map_err(|_| CatalogueError::Denied)?;
    let Some(namespace) = source_namespace(c, scope, source).await? else {
        return Ok(None);
    };
    let Some(identity) = read_identity(c, scope, id).await? else {
        return Ok(None);
    };
    if identity.namespace != namespace || provenance(c, source, id).await?.is_none() {
        return Ok(None);
    }
    Ok(Some(identity))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{
        StateAuthority,
        acquisitions::DiscoverySourceIdentifier,
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    };
    use sqlx::ConnectOptions;
    use std::num::NonZeroU16;
    #[test]
    fn canonical_registration_uses_the_callers_held_transaction_and_rolls_back_all_three_entities()
    {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("held-catalogue").unwrap(),
        )
        .unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let source = rt.block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let source = c
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoverySourceNamespace::parse("held-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("held-source").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            owner.shutdown().await.unwrap();
            source
        });
        let item = SourceItemIdentifier::parse("uncommitted-native-item").unwrap();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let uncommitted=rt.block_on(async {
            let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();
            let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();
            let saved=register_on_connection(&mut tx,scope.principal,scope.library,true,source,&item).await.unwrap();
            let copied=find(&mut tx,Scope::new(scope.principal,scope.library,true).unwrap(),source,&item).await.unwrap().unwrap();
            assert_eq!(copied.item,saved.item);assert_eq!(copied.identity,saved.identity);assert_eq!(copied.provenance,Some(saved.provenance.clone()));
            let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM catalogue_items),(SELECT count(*) FROM catalogue_item_identities),(SELECT count(*) FROM catalogue_source_items)").fetch_one(&mut *tx).await.unwrap();assert_eq!(counts,(1,1,1));
            assert!(StateAuthority::try_acquire(root.path()).is_err());tx.rollback().await.unwrap();c.close().await.unwrap();saved
        });
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        rt.block_on(async {
            let c = owner.client();
            assert_eq!(
                c.find_source_item(scope.principal, scope.library, true, source, &item)
                    .await
                    .unwrap(),
                None
            );
            assert_eq!(
                c.inspect_content_item(scope.principal, scope.library, true, uncommitted.item.id)
                    .await
                    .unwrap(),
                None
            );
            owner.shutdown().await.unwrap();
        });
        assert!(!root.path().join("acquisition.key").exists());
    }
}
