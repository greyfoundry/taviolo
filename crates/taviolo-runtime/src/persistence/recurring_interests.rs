//! Scoped recurring interests with immutable desired policy references and overrides.
//! These records start no timer, provider operation, acquisition or job.
use super::{
    acquisitions::DiscoverySourceId,
    local_authority::{self, AuthorityOperation, AuthorityOutcome},
    local_profiles::{
        DiscoveryProfileContext, DiscoveryProfileExplanation, ProfileKey, ProfileParent,
        ProfileResolutionContext, ProfileStoreError, discovery,
    },
    store::{RequestError, StoreClient},
};
use sqlx::{Connection, SqliteConnection};
use std::fmt;
use taviolo_core::{
    policy::discovery::{DiscoveryBounds, DiscoveryPatch, DiscoveryPolicy},
    security::{Action, LibraryId, PrincipalId},
};
mod preferences;
pub(in crate::persistence) use preferences::PreferenceOutcome;
pub use preferences::{
    RecurringInterestPreferenceContext, RecurringInterestPreferenceExplanation,
    RecurringInterestPreferenceInput, RecurringInterestPreferenceRevised,
    RecurringInterestPreferenceSnapshot,
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecurringInterestError {
    Denied,
    InvalidKey,
    InvalidRequest,
    NotFound,
    Conflict,
    Storage,
    Integrity,
    Clock,
    OutcomeUnknown,
    Profile(ProfileStoreError),
}
impl fmt::Display for RecurringInterestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
 Self::Denied=>"recurring interest operation is not permitted",Self::InvalidKey=>"recurring interest key is invalid",Self::InvalidRequest=>"recurring interest handle or revision is invalid",Self::NotFound=>"recurring interest source or revision is unavailable",Self::Conflict=>"recurring interest revision conflicts with stored history",Self::Storage=>"recurring interest storage failed",Self::Integrity=>"recurring interest state is incompatible",Self::Clock=>"recurring interest registration time is unavailable",Self::OutcomeUnknown=>"recurring interest outcome unknown; retry the identical target and desired contents after closure",Self::Profile(_)=>"recurring interest profile preferences failed"})
    }
}
impl std::error::Error for RecurringInterestError {}
impl From<sqlx::Error> for RecurringInterestError {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}
impl From<ProfileStoreError> for RecurringInterestError {
    fn from(error: ProfileStoreError) -> Self {
        match error {
            ProfileStoreError::NotFound => Self::NotFound,
            ProfileStoreError::Integrity => Self::Integrity,
            ProfileStoreError::Storage => Self::Storage,
            ProfileStoreError::OutcomeUnknown => Self::OutcomeUnknown,
            other => Self::Profile(other),
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct RecurringInterestKey(String);
impl RecurringInterestKey {
    /// # Errors
    /// Requires 1–64 exact ASCII letters, digits, `.`, `_` or `-`.
    pub fn parse(value: &str) -> Result<Self, RecurringInterestError> {
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(RecurringInterestError::InvalidKey);
        }
        Ok(Self(value.to_owned()))
    }
}
impl fmt::Debug for RecurringInterestKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecurringInterestKey([REDACTED])")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringInterestId(i64);
impl RecurringInterestId {
    /// # Errors
    /// Requires a positive local signed handle.
    pub fn from_u64(value: u64) -> Result<Self, RecurringInterestError> {
        i64::try_from(value)
            .ok()
            .filter(|v| *v > 0)
            .map(Self)
            .ok_or(RecurringInterestError::InvalidRequest)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
/// Native registration metadata; this is not a discovery or publication clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestRecord {
    pub id: RecurringInterestId,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub source: DiscoverySourceId,
    pub registered_at: i64,
}
/// Desired intent only. Disable does not cancel old jobs, refund charges or rearm items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestInput {
    pub source: DiscoverySourceId,
    pub profile: ProfileParent,
    pub enabled: bool,
    pub discovery: DiscoveryPatch,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestSnapshot {
    pub interest: RecurringInterestRecord,
    pub revision: u64,
    pub enabled: bool,
    pub profile: ProfileParent,
    pub discovery: DiscoveryPatch,
    pub registered_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestRevised {
    pub snapshot: RecurringInterestSnapshot,
    pub replayed: bool,
}
/// Complete fresh defaults and external layers; the subscription layer is stored intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringInterestContext {
    pub parallelism: ProfileResolutionContext,
    pub default_discovery: DiscoveryPolicy,
    pub group_discovery: DiscoveryPatch,
    pub operation_discovery: DiscoveryPatch,
    pub discovery_bounds: DiscoveryBounds,
}
/// Copied explanation of an exact revision, not an effect permit or persisted work plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestExplanation {
    pub snapshot: RecurringInterestSnapshot,
    pub profile: DiscoveryProfileExplanation,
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
    ) -> Result<Self, RecurringInterestError> {
        AuthorityOperation::check(principal, library, Action::CreateJob, permits)
            .ok_or(RecurringInterestError::Denied)?;
        Ok(Self {
            principal,
            library,
            permits,
        })
    }
}
pub(super) enum InterestOperation {
    Preferences {
        scope: Scope,
        operation: Box<preferences::PreferenceOperation>,
    },
    Revise {
        scope: Scope,
        key: RecurringInterestKey,
        target: i64,
        input: Box<RecurringInterestInput>,
    },
    Find {
        scope: Scope,
        key: RecurringInterestKey,
    },
    Current {
        scope: Scope,
        id: RecurringInterestId,
    },
    Inspect {
        scope: Scope,
        id: RecurringInterestId,
        revision: i64,
    },
    Explain {
        scope: Scope,
        id: RecurringInterestId,
        revision: i64,
        context: Box<RecurringInterestContext>,
    },
}
fn revision(value: u64) -> Result<i64, RecurringInterestError> {
    i64::try_from(value)
        .ok()
        .filter(|v| *v > 0)
        .ok_or(RecurringInterestError::InvalidRequest)
}
impl InterestOperation {
    pub(in crate::persistence) fn revise(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
        key: &RecurringInterestKey,
        expected: u64,
        input: &RecurringInterestInput,
    ) -> Result<Self, RecurringInterestError> {
        let scope = Scope::new(principal, library, permits)?;
        let target = i64::try_from(expected)
            .ok()
            .and_then(|v| v.checked_add(1))
            .filter(|v| *v > 0)
            .ok_or(RecurringInterestError::InvalidRequest)?;
        revision(input.profile.revision)?;
        Ok(Self::Revise {
            scope,
            key: key.clone(),
            target,
            input: Box::new(input.clone()),
        })
    }
    pub(in crate::persistence) fn current(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
        id: RecurringInterestId,
    ) -> Result<Self, RecurringInterestError> {
        Ok(Self::Current {
            scope: Scope::new(principal, library, permits)?,
            id,
        })
    }
    pub(in crate::persistence) fn explain(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
        id: RecurringInterestId,
        requested: u64,
        context: RecurringInterestContext,
    ) -> Result<Self, RecurringInterestError> {
        Ok(Self::Explain {
            scope: Scope::new(principal, library, permits)?,
            id,
            revision: revision(requested)?,
            context: Box::new(context),
        })
    }
    pub(in crate::persistence) fn inspect(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
        id: RecurringInterestId,
        requested: u64,
    ) -> Result<Self, RecurringInterestError> {
        Ok(Self::Inspect {
            scope: Scope::new(principal, library, permits)?,
            id,
            revision: revision(requested)?,
        })
    }
    fn scope(&self) -> Scope {
        match self {
            Self::Preferences { scope, .. }
            | Self::Revise { scope, .. }
            | Self::Find { scope, .. }
            | Self::Current { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Explain { scope, .. } => *scope,
        }
    }
}
pub(super) enum InterestOutcome {
    Preferences(preferences::PreferenceOutcome),
    Revised(RecurringInterestRevised),
    Snapshot(Option<RecurringInterestSnapshot>),
    Explanation(Box<RecurringInterestExplanation>),
}
impl StoreClient {
    /// Appends desired intent or recovers the identical historical revision.
    /// # Errors
    /// Requires current grants, stable source scope and valid exact profile ancestry.
    pub async fn revise_recurring_interest(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: &RecurringInterestKey,
        expected: u64,
        input: &RecurringInterestInput,
    ) -> Result<RecurringInterestRevised, RequestError<RecurringInterestError>> {
        let op =
            InterestOperation::revise(principal, library, operator_permits, key, expected, input)
                .map_err(RequestError::Operation)?;
        match self.interest(op).await? {
            InterestOutcome::Revised(saved) => Ok(saved),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
    /// Finds the current desired revision without creating an interest.
    /// # Errors
    /// Requires current own-scope grants and prepared state.
    pub async fn find_recurring_interest(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: &RecurringInterestKey,
    ) -> Result<Option<RecurringInterestSnapshot>, RequestError<RecurringInterestError>> {
        let scope =
            Scope::new(principal, library, operator_permits).map_err(RequestError::Operation)?;
        match self
            .interest(InterestOperation::Find {
                scope,
                key: key.clone(),
            })
            .await?
        {
            InterestOutcome::Snapshot(saved) => Ok(saved),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
    /// Reads an exact immutable revision independently of later heads.
    /// # Errors
    /// Requires positive local handles, current grants and compatible native history.
    pub async fn inspect_recurring_interest(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringInterestId,
        requested: u64,
    ) -> Result<Option<RecurringInterestSnapshot>, RequestError<RecurringInterestError>> {
        let scope =
            Scope::new(principal, library, operator_permits).map_err(RequestError::Operation)?;
        let revision = revision(requested).map_err(RequestError::Operation)?;
        match self
            .interest(InterestOperation::Inspect {
                scope,
                id,
                revision,
            })
            .await?
        {
            InterestOutcome::Snapshot(saved) => Ok(saved),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
    /// Explains exact stored preferences through the existing profile/core resolver.
    /// # Errors
    /// Requires current scope/grants, complete ancestry and fresh independent bounds.
    pub async fn explain_recurring_interest(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringInterestId,
        requested: u64,
        context: RecurringInterestContext,
    ) -> Result<RecurringInterestExplanation, RequestError<RecurringInterestError>> {
        let scope =
            Scope::new(principal, library, operator_permits).map_err(RequestError::Operation)?;
        let revision = revision(requested).map_err(RequestError::Operation)?;
        match self
            .interest(InterestOperation::Explain {
                scope,
                id,
                revision,
                context: Box::new(context),
            })
            .await?
        {
            InterestOutcome::Explanation(saved) => Ok(*saved),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
}
async fn authorize(c: &mut SqliteConnection, scope: Scope) -> Result<(), RecurringInterestError> {
    let op = AuthorityOperation::check(
        scope.principal,
        scope.library,
        Action::CreateJob,
        scope.permits,
    )
    .ok_or(RecurringInterestError::Denied)?;
    match local_authority::apply(c, op)
        .await
        .map_err(|_| RecurringInterestError::Storage)?
    {
        AuthorityOutcome::Allowed(true) => Ok(()),
        AuthorityOutcome::Allowed(false) => Err(RecurringInterestError::Denied),
        _ => Err(RecurringInterestError::Integrity),
    }
}
fn stored_id(value: i64) -> Result<RecurringInterestId, RecurringInterestError> {
    RecurringInterestId::from_u64(value as u64).map_err(|_| RecurringInterestError::Integrity)
}
fn record(
    scope: Scope,
    id: i64,
    source: i64,
    time: i64,
) -> Result<RecurringInterestRecord, RecurringInterestError> {
    if time < 0 {
        return Err(RecurringInterestError::Integrity);
    }
    Ok(RecurringInterestRecord {
        id: stored_id(id)?,
        principal: scope.principal,
        library: scope.library,
        source: DiscoverySourceId::from_u64(source as u64)
            .map_err(|_| RecurringInterestError::Integrity)?,
        registered_at: time,
    })
}
async fn by_key(
    c: &mut SqliteConnection,
    scope: Scope,
    key: &RecurringInterestKey,
) -> Result<Option<RecurringInterestRecord>, RecurringInterestError> {
    let row:Option<(i64,i64,i64)>=sqlx::query_as("SELECT id,source_id,registered_at FROM recurring_interests WHERE principal_id=? AND library_id=? AND interest_key=?").bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&key.0).fetch_optional(c).await?;
    row.map(|(id, source, time)| record(scope, id, source, time))
        .transpose()
}
async fn by_id(
    c: &mut SqliteConnection,
    scope: Scope,
    id: RecurringInterestId,
) -> Result<Option<RecurringInterestRecord>, RecurringInterestError> {
    let row:Option<(i64,i64)>=sqlx::query_as("SELECT source_id,registered_at FROM recurring_interests WHERE id=? AND principal_id=? AND library_id=?").bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    row.map(|(source, time)| record(scope, id.0, source, time))
        .transpose()
}
type StoredRevision = (
    i64,
    Option<String>,
    i64,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    i64,
    i64,
);
async fn read_snapshot(
    c: &mut SqliteConnection,
    interest: RecurringInterestRecord,
    revision: i64,
) -> Result<Option<RecurringInterestSnapshot>, RecurringInterestError> {
    let row:Option<StoredRevision>=sqlx::query_as("SELECT enabled,CASE WHEN length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64 THEN profile_key END,profile_revision,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,registered_at,schema_version FROM recurring_interest_revisions WHERE interest_id=? AND revision=? AND library_id=?").bind(interest.id.0).bind(revision).bind(interest.library.0 as i64).fetch_optional(c).await?;
    row.map(|fields| decode_revision(interest, revision, fields))
        .transpose()
}
fn decode_revision(
    interest: RecurringInterestRecord,
    revision: i64,
    row: StoredRevision,
) -> Result<RecurringInterestSnapshot, RecurringInterestError> {
    decode_revision_with_schema(interest, revision, row, 1)
}
fn decode_revision_with_schema(
    interest: RecurringInterestRecord,
    revision: i64,
    row: StoredRevision,
    expected_schema: i64,
) -> Result<RecurringInterestSnapshot, RecurringInterestError> {
    let (
        enabled,
        key,
        profile_revision,
        seconds,
        catch,
        recurring,
        kind,
        admission,
        selection,
        order,
        time,
        schema,
    ) = row;

    if time < 0 || schema != expected_schema || revision <= 0 || profile_revision <= 0 {
        return Err(RecurringInterestError::Integrity);
    }
    let enabled = match enabled {
        0 => false,
        1 => true,
        _ => return Err(RecurringInterestError::Integrity),
    };
    Ok(RecurringInterestSnapshot {
        interest,
        revision: revision as u64,
        enabled,
        profile: ProfileParent {
            key: ProfileKey::parse(&key.ok_or(RecurringInterestError::Integrity)?)
                .map_err(|_| RecurringInterestError::Integrity)?,
            revision: profile_revision as u64,
        },
        discovery: discovery::decode_patch((
            seconds, catch, recurring, kind, admission, selection, order,
        ))?,
        registered_at: time,
    })
}

async fn head(
    c: &mut SqliteConnection,
    id: RecurringInterestId,
) -> Result<Option<i64>, RecurringInterestError> {
    let head: Option<i64> = sqlx::query_scalar(
        "SELECT max(revision) FROM recurring_interest_revisions WHERE interest_id=?",
    )
    .bind(id.0)
    .fetch_one(c)
    .await?;
    if head.is_some_and(|v| v <= 0) {
        return Err(RecurringInterestError::Integrity);
    }
    Ok(head)
}
async fn revise(
    c: &mut SqliteConnection,
    scope: Scope,
    key: &RecurringInterestKey,
    target: i64,
    input: &RecurringInterestInput,
) -> Result<RecurringInterestRevised, RecurringInterestError> {
    let found = by_key(c, scope, key).await?;
    if let Some(interest) = &found {
        if interest.source != input.source {
            return Err(RecurringInterestError::Conflict);
        }
        if let Some(snapshot) = read_snapshot(c, interest.clone(), target).await? {
            return if snapshot.enabled == input.enabled
                && snapshot.profile == input.profile
                && snapshot.discovery == input.discovery
            {
                Ok(RecurringInterestRevised {
                    snapshot,
                    replayed: true,
                })
            } else {
                Err(RecurringInterestError::Conflict)
            };
        }
    }
    let current = match &found {
        Some(interest) => head(c, interest.id)
            .await?
            .ok_or(RecurringInterestError::Integrity)?,
        None => 0,
    };
    if current != target - 1 {
        return Err(RecurringInterestError::Conflict);
    }
    if let Some(interest) = &found {
        let schema: i64 = sqlx::query_scalar("SELECT schema_version FROM recurring_interest_revisions WHERE interest_id=? AND revision=?")
            .bind(interest.id.0).bind(current).fetch_one(&mut *c).await?;
        if schema != 1 {
            return Err(RecurringInterestError::Integrity);
        }
    }
    let source_exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_sources WHERE id=? AND principal_id=? AND library_id=?)").bind(input.source.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_one(&mut *c).await?;
    if !source_exists {
        return Err(RecurringInterestError::NotFound);
    }
    discovery::validate_reference_on_connection(
        c,
        scope.library.0 as i64,
        &input.profile.key,
        revision(input.profile.revision)?,
    )
    .await?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(RecurringInterestError::Clock);
    }
    let interest = if let Some(interest) = found {
        interest
    } else {
        let id:Option<i64>=sqlx::query_scalar("INSERT INTO recurring_interests(principal_id,library_id,interest_key,source_id,registered_at) VALUES(?,?,?,?,?) RETURNING id").bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&key.0).bind(input.source.get() as i64).bind(now).fetch_optional(&mut *c).await?;
        let actual = by_id(
            c,
            scope,
            stored_id(id.ok_or(RecurringInterestError::Integrity)?)?,
        )
        .await?
        .ok_or(RecurringInterestError::Integrity)?;
        if actual.source != input.source || actual.registered_at != now {
            return Err(RecurringInterestError::Integrity);
        }
        actual
    };
    let (seconds, catch, recurring, kind, admission, selection, order) =
        discovery::encode_patch(input.discovery);
    let inserted=sqlx::query("INSERT INTO recurring_interest_revisions(interest_id,revision,library_id,enabled,profile_key,profile_revision,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,registered_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
 .bind(interest.id.0).bind(target).bind(scope.library.0 as i64).bind(i64::from(input.enabled)).bind(input.profile.key.storage_name()).bind(input.profile.revision as i64).bind(seconds).bind(catch).bind(recurring).bind(kind).bind(admission).bind(selection).bind(order).bind(now).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(RecurringInterestError::Integrity);
    }
    let stored = read_snapshot(c, interest.clone(), target)
        .await?
        .ok_or(RecurringInterestError::Integrity)?;
    if stored.interest != interest
        || stored.enabled != input.enabled
        || stored.profile != input.profile
        || stored.discovery != input.discovery
        || stored.registered_at != now
    {
        return Err(RecurringInterestError::Integrity);
    }
    Ok(RecurringInterestRevised {
        snapshot: stored,
        replayed: false,
    })
}
/// Executes inside the caller's held owner/transaction; starts neither a root nor a transaction.
pub(in crate::persistence) async fn apply_on_connection(
    c: &mut SqliteConnection,
    operation: InterestOperation,
) -> Result<InterestOutcome, RecurringInterestError> {
    let scope = operation.scope();
    authorize(c, scope).await?;
    match operation {
        InterestOperation::Preferences { scope, operation } => {
            preferences::apply_on_connection(c, scope, *operation)
                .await
                .map(InterestOutcome::Preferences)
        }
        InterestOperation::Revise {
            scope,
            key,
            target,
            input,
        } => revise(c, scope, &key, target, &input)
            .await
            .map(InterestOutcome::Revised),
        InterestOperation::Current { scope, id } => {
            let Some(interest) = by_id(c, scope, id).await? else {
                return Ok(InterestOutcome::Snapshot(None));
            };
            let revision = head(c, interest.id)
                .await?
                .ok_or(RecurringInterestError::Integrity)?;
            Ok(InterestOutcome::Snapshot(Some(
                read_snapshot(c, interest, revision)
                    .await?
                    .ok_or(RecurringInterestError::Integrity)?,
            )))
        }
        InterestOperation::Find { scope, key } => {
            let Some(interest) = by_key(c, scope, &key).await? else {
                return Ok(InterestOutcome::Snapshot(None));
            };
            let revision = head(c, interest.id)
                .await?
                .ok_or(RecurringInterestError::Integrity)?;
            let snapshot = read_snapshot(c, interest, revision)
                .await?
                .ok_or(RecurringInterestError::Integrity)?;
            Ok(InterestOutcome::Snapshot(Some(snapshot)))
        }
        InterestOperation::Inspect {
            scope,
            id,
            revision,
        } => {
            let snapshot = match by_id(c, scope, id).await? {
                None => None,
                Some(interest) => read_snapshot(c, interest, revision).await?,
            };
            Ok(InterestOutcome::Snapshot(snapshot))
        }
        InterestOperation::Explain {
            scope,
            id,
            revision,
            context,
        } => {
            let interest = by_id(c, scope, id)
                .await?
                .ok_or(RecurringInterestError::NotFound)?;
            let snapshot = read_snapshot(c, interest, revision)
                .await?
                .ok_or(RecurringInterestError::NotFound)?;
            let profile = discovery::explain_on_connection(
                c,
                scope.library.0 as i64,
                &snapshot.profile.key,
                snapshot.profile.revision as i64,
                DiscoveryProfileContext {
                    parallelism: context.parallelism,
                    default_discovery: context.default_discovery,
                    group_discovery: context.group_discovery,
                    subscription_discovery: snapshot.discovery,
                    operation_discovery: context.operation_discovery,
                    discovery_bounds: context.discovery_bounds,
                },
            )
            .await?;
            Ok(InterestOutcome::Explanation(Box::new(
                RecurringInterestExplanation { snapshot, profile },
            )))
        }
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    operation: InterestOperation,
) -> Result<InterestOutcome, RecurringInterestError> {
    let writes = matches!(operation, InterestOperation::Revise { .. })
        || matches!(&operation, InterestOperation::Preferences { operation, .. } if operation.is_write());
    let mut tx = if writes {
        c.begin_with("BEGIN IMMEDIATE").await?
    } else {
        c.begin().await?
    };
    let result = apply_on_connection(&mut tx, operation).await;
    match result {
        Ok(value) => {
            tx.commit()
                .await
                .map_err(|_| RecurringInterestError::OutcomeUnknown)?;
            Ok(value)
        }
        Err(error) => {
            tx.rollback()
                .await
                .map_err(|_| RecurringInterestError::OutcomeUnknown)?;
            Err(error)
        }
    }
}

#[cfg(test)]
mod decoder_tests {
    use super::*;
    fn interest() -> RecurringInterestRecord {
        RecurringInterestRecord {
            id: RecurringInterestId::from_u64(7).unwrap(),
            principal: PrincipalId(2),
            library: LibraryId(3),
            source: DiscoverySourceId::from_u64(11).unwrap(),
            registered_at: 20,
        }
    }
    fn row() -> StoredRevision {
        (
            1,
            Some("exact-policy-profile".to_owned()),
            4,
            Some(90),
            Some(1),
            Some(3),
            Some(2),
            Some(1),
            Some(16),
            Some(1),
            23,
            1,
        )
    }
    #[test]
    fn interest_decoder_preserves_exact_profile_administrative_intent_sparse_choices_and_registration_times()
     {
        let decoded = decode_revision(interest(), 5, row()).unwrap();
        assert_eq!(decoded.interest, interest());
        assert_eq!(decoded.revision, 5);
        assert!(decoded.enabled);
        assert_eq!(
            decoded.profile,
            ProfileParent {
                key: ProfileKey::parse("exact-policy-profile").unwrap(),
                revision: 4
            }
        );
        assert_eq!(decoded.registered_at, 23);
        assert_eq!(
            decoded.discovery,
            DiscoveryPatch {
                cadence: Some(taviolo_core::policy::discovery::DiscoveryCadence {
                    interval_seconds: std::num::NonZeroU32::new(90).unwrap(),
                    catch_up: taviolo_core::subscriptions::intervals::IntervalCatchUp::Latest
                }),
                recurring_item_limit: std::num::NonZeroU32::new(3),
                initial_backfill: Some(
                    taviolo_core::policy::discovery::InitialBackfill::MostRecentObserved {
                        selection_limit: std::num::NonZeroU32::new(16).unwrap(),
                        admission_limit: std::num::NonZeroU32::new(1).unwrap()
                    }
                ),
                order: Some(taviolo_core::policy::discovery::CandidateOrder::NewestObserved)
            }
        );
        let omitted = decode_revision(
            interest(),
            1,
            (
                0,
                Some("exact-policy-profile".to_owned()),
                1,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                0,
                1,
            ),
        )
        .unwrap();
        assert!(!omitted.enabled);
        assert_eq!(omitted.discovery, DiscoveryPatch::default());
        assert_eq!(omitted.registered_at, 0);
        let disabled = decode_revision(
            interest(),
            2,
            (
                1,
                Some("exact-policy-profile".to_owned()),
                1,
                None,
                None,
                None,
                Some(0),
                None,
                None,
                None,
                24,
                1,
            ),
        )
        .unwrap();
        assert_eq!(
            disabled.discovery.initial_backfill,
            Some(taviolo_core::policy::discovery::InitialBackfill::Disabled)
        );
        assert_ne!(disabled.discovery, omitted.discovery);
    }
    #[test]
    fn interest_decoder_refuses_unknown_or_partial_native_fields_with_fixed_integrity_errors() {
        let mut bad = Vec::new();
        let mut r = row();
        r.0 = 2;
        bad.push(r);
        let mut r = row();
        r.1 = None;
        bad.push(r);
        let mut r = row();
        r.1 = Some("x".repeat(65));
        bad.push(r);
        let mut r = row();
        r.1 = Some("invalid/name".to_owned());
        bad.push(r);
        let mut r = row();
        r.2 = 0;
        bad.push(r);
        let mut r = row();
        r.3 = Some(0);
        bad.push(r);
        let mut r = row();
        r.4 = None;
        bad.push(r);
        let mut r = row();
        r.4 = Some(2);
        bad.push(r);
        let mut r = row();
        r.5 = Some(i64::from(u32::MAX) + 1);
        bad.push(r);
        let mut r = row();
        r.6 = Some(3);
        bad.push(r);
        let mut r = row();
        r.7 = None;
        bad.push(r);
        let mut r = row();
        r.8 = Some(0);
        bad.push(r);
        let mut r = row();
        r.9 = Some(-1);
        bad.push(r);
        let mut r = row();
        r.10 = -1;
        bad.push(r);
        let mut r = row();
        r.11 = 2;
        bad.push(r);
        for row in bad {
            let error = decode_revision(interest(), 1, row).unwrap_err();
            assert_eq!(error, RecurringInterestError::Integrity);
            assert!(std::error::Error::source(&error).is_none());
            assert!(!format!("{error:?} {error}").contains("exact-policy-profile"));
        }
        assert_eq!(
            decode_revision(interest(), 0, row()),
            Err(RecurringInterestError::Integrity)
        );
    }
}

#[cfg(test)]
mod transaction_tests {
    use super::*;
    use crate::persistence::local_profiles;
    use crate::persistence::{
        StateAuthority,
        acquisitions::{DiscoverySourceIdentifier, DiscoverySourceNamespace},
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    };
    use sqlx::ConnectOptions;
    use std::num::{NonZeroU16, NonZeroU32};
    #[test]
    fn interest_revision_and_exact_explanation_compose_inside_the_callers_held_transaction_without_implicit_commit()
     {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("held-interest").unwrap(),
        )
        .unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let profile = ProfileParent {
            key: ProfileKey::parse("held-profile").unwrap(),
            revision: 1,
        };
        let source = rt.block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            c.revise_local_profile(scope.library, &profile.key, 0, 2)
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
        let input = RecurringInterestInput {
            source,
            profile,
            enabled: true,
            discovery: DiscoveryPatch {
                recurring_item_limit: NonZeroU32::new(4),
                ..DiscoveryPatch::default()
            },
        };
        let key = RecurringInterestKey::parse("held-interest").unwrap();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let uncommitted=rt.block_on(async {
 let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();
let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();
let saved=match apply_on_connection(&mut tx,InterestOperation::revise(scope.principal,scope.library,true,&key,0,&input).unwrap()).await.unwrap(){InterestOutcome::Revised(saved)=>saved,_=>panic!("unexpected held operation outcome")};
let context=RecurringInterestContext{parallelism:ProfileResolutionContext{default_parallelism:2,group_parallelism:None,operation_parallelism:None,operator_ceiling:8},default_discovery:DiscoveryPolicy{cadence:taviolo_core::policy::discovery::DiscoveryCadence{interval_seconds:NonZeroU32::new(300).unwrap(),catch_up:taviolo_core::subscriptions::intervals::IntervalCatchUp::All},recurring_item_limit:NonZeroU32::new(8).unwrap(),initial_backfill:taviolo_core::policy::discovery::InitialBackfill::Disabled,order:taviolo_core::policy::discovery::CandidateOrder::OldestObserved},group_discovery:DiscoveryPatch::default(),operation_discovery:DiscoveryPatch::default(),discovery_bounds:DiscoveryBounds{minimum_interval_seconds:NonZeroU32::new(30).unwrap(),max_recurring_items:16,max_backfill_admissions:4,max_recent_selection:64}};
 let explanation=match apply_on_connection(&mut tx,InterestOperation::Explain{scope:Scope::new(scope.principal,scope.library,true).unwrap(),id:saved.snapshot.interest.id,revision:1,context:Box::new(context)}).await.unwrap(){InterestOutcome::Explanation(explanation)=>explanation,_=>panic!("unexpected held explanation outcome")};
assert_eq!(explanation.snapshot,saved.snapshot);
assert_eq!(explanation.profile.snapshot.schema_version,1);
assert_eq!(explanation.profile.policy.recurring_item_limit.get(),4);
assert_eq!(explanation.profile.origins.recurring_item_limit,local_profiles::DiscoveryProfileValueSource::SubscriptionOverride);
 let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_interests),(SELECT count(*) FROM recurring_interest_revisions)").fetch_one(&mut *tx).await.unwrap();
assert_eq!(counts,(1,1));
assert!(StateAuthority::try_acquire(root.path()).is_err());tx.rollback().await.unwrap();
c.close().await.unwrap();saved.snapshot});
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        rt.block_on(async {
            let c = owner.client();
            assert_eq!(
                c.find_recurring_interest(scope.principal, scope.library, true, &key)
                    .await
                    .unwrap(),
                None
            );
            assert_eq!(
                c.inspect_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    uncommitted.interest.id,
                    1
                )
                .await
                .unwrap(),
                None
            );
            owner.shutdown().await.unwrap();
        });
        assert!(!root.path().join("acquisition.key").exists());
    }
}
