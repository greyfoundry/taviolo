//! Whole-cadence desired history in the existing scoped interest owner.
#[cfg(test)]
#[path = "preference_transaction_tests.rs"]
mod transaction_tests;
use super::*;
use crate::{
    execution::calendar::definition_codec,
    persistence::local_profiles::{
        DiscoveryPreferenceProfileContext, DiscoveryPreferenceProfileExplanation,
        preferences as profile_preferences,
    },
};
use taviolo_core::policy::discovery::{
    DiscoveryCadencePreference, DiscoveryPreferenceBounds, DiscoveryPreferencePatch,
    DiscoveryPreferencePolicy,
};

/// Sparse desired intent, without current conditions or adopted civil rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestPreferenceInput {
    pub source: DiscoverySourceId,
    pub profile: ProfileParent,
    pub enabled: bool,
    pub discovery: DiscoveryPreferencePatch,
}
/// Actual immutable payload kind and exact original profile reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestPreferenceSnapshot {
    pub schema_version: u16,
    pub interest: RecurringInterestRecord,
    pub revision: u64,
    pub enabled: bool,
    pub profile: ProfileParent,
    pub discovery: DiscoveryPreferencePatch,
    pub registered_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestPreferenceRevised {
    pub snapshot: RecurringInterestPreferenceSnapshot,
    pub replayed: bool,
}
/// Fresh external layers; the subscription layer comes from exact stored intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestPreferenceContext {
    pub parallelism: ProfileResolutionContext,
    pub default_discovery: DiscoveryPreferencePolicy,
    pub group_discovery: DiscoveryPreferencePatch,
    pub operation_discovery: DiscoveryPreferencePatch,
    pub discovery_bounds: DiscoveryPreferenceBounds,
}
/// Copied configuration observation, without schedule adoption or effect permission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringInterestPreferenceExplanation {
    pub snapshot: RecurringInterestPreferenceSnapshot,
    pub profile: DiscoveryPreferenceProfileExplanation,
}
impl From<RecurringInterestSnapshot> for RecurringInterestPreferenceSnapshot {
    fn from(v: RecurringInterestSnapshot) -> Self {
        Self {
            schema_version: 1,
            interest: v.interest,
            revision: v.revision,
            enabled: v.enabled,
            profile: v.profile,
            discovery: lift_patch(v.discovery),
            registered_at: v.registered_at,
        }
    }
}
impl From<RecurringInterestInput> for RecurringInterestPreferenceInput {
    fn from(v: RecurringInterestInput) -> Self {
        Self {
            source: v.source,
            profile: v.profile,
            enabled: v.enabled,
            discovery: lift_patch(v.discovery),
        }
    }
}
fn lift_patch(p: DiscoveryPatch) -> DiscoveryPreferencePatch {
    DiscoveryPreferencePatch {
        cadence: p.cadence.map(DiscoveryCadencePreference::Interval),
        recurring_item_limit: p.recurring_item_limit,
        initial_backfill: p.initial_backfill,
        order: p.order,
    }
}
pub(in crate::persistence) enum PreferenceOperation {
    Revise {
        key: RecurringInterestKey,
        target: i64,
        input: Box<RecurringInterestPreferenceInput>,
    },
    Find {
        key: RecurringInterestKey,
    },
    Current {
        id: RecurringInterestId,
    },
    Inspect {
        id: RecurringInterestId,
        revision: i64,
    },
    Explain {
        id: RecurringInterestId,
        revision: i64,
        context: Box<RecurringInterestPreferenceContext>,
    },
}
impl PreferenceOperation {
    pub(super) fn is_write(&self) -> bool {
        matches!(self, Self::Revise { .. })
    }
}
pub(in crate::persistence) enum PreferenceOutcome {
    Revised(RecurringInterestPreferenceRevised),
    Snapshot(Option<RecurringInterestPreferenceSnapshot>),
    Explanation(Box<RecurringInterestPreferenceExplanation>),
}
fn operation(
    principal: PrincipalId,
    library: LibraryId,
    permits: bool,
    operation: PreferenceOperation,
) -> Result<InterestOperation, RequestError<RecurringInterestError>> {
    Ok(InterestOperation::Preferences {
        scope: Scope::new(principal, library, permits).map_err(RequestError::Operation)?,
        operation: Box::new(operation),
    })
}
impl StoreClient {
    /// Appends kind2, or recovers the identical complete kind2 target after later heads.
    /// # Errors
    /// Requires current scope/grants, exact bounded ancestry and stable source identity.
    pub async fn revise_recurring_interest_preferences(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: &RecurringInterestKey,
        expected: u64,
        input: &RecurringInterestPreferenceInput,
    ) -> Result<RecurringInterestPreferenceRevised, RequestError<RecurringInterestError>> {
        let target = i64::try_from(expected)
            .ok()
            .and_then(|v| v.checked_add(1))
            .filter(|v| *v > 0)
            .ok_or(RequestError::Operation(
                RecurringInterestError::InvalidRequest,
            ))?;
        revision(input.profile.revision).map_err(RequestError::Operation)?;
        match self
            .interest(operation(
                principal,
                library,
                operator_permits,
                PreferenceOperation::Revise {
                    key: key.clone(),
                    target,
                    input: Box::new(input.clone()),
                },
            )?)
            .await?
        {
            InterestOutcome::Preferences(PreferenceOutcome::Revised(v)) => Ok(v),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
    /// Finds the latest desired history without creating an interest or schedule.
    /// # Errors
    /// Requires current scope/grants and compatible native history.
    pub async fn find_recurring_interest_preferences(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: &RecurringInterestKey,
    ) -> Result<Option<RecurringInterestPreferenceSnapshot>, RequestError<RecurringInterestError>>
    {
        match self
            .interest(operation(
                principal,
                library,
                operator_permits,
                PreferenceOperation::Find { key: key.clone() },
            )?)
            .await?
        {
            InterestOutcome::Preferences(PreferenceOutcome::Snapshot(v)) => Ok(v),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
    /// Reads the current desired revision independently of adopted work.
    /// # Errors
    /// Requires current scope/grants and compatible native history.
    pub async fn current_recurring_interest_preferences(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringInterestId,
    ) -> Result<Option<RecurringInterestPreferenceSnapshot>, RequestError<RecurringInterestError>>
    {
        match self
            .interest(operation(
                principal,
                library,
                operator_permits,
                PreferenceOperation::Current { id },
            )?)
            .await?
        {
            InterestOutcome::Preferences(PreferenceOutcome::Snapshot(v)) => Ok(v),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
    /// Reads an exact kind1 or kind2 revision, retaining its actual payload kind.
    /// # Errors
    /// Requires positive handles/revisions, current scope/grants and compatible history.
    pub async fn inspect_recurring_interest_preferences(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringInterestId,
        requested: u64,
    ) -> Result<Option<RecurringInterestPreferenceSnapshot>, RequestError<RecurringInterestError>>
    {
        let revision = revision(requested).map_err(RequestError::Operation)?;
        match self
            .interest(operation(
                principal,
                library,
                operator_permits,
                PreferenceOperation::Inspect { id, revision },
            )?)
            .await?
        {
            InterestOutcome::Preferences(PreferenceOutcome::Snapshot(v)) => Ok(v),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
    /// Resolves whole cadence and copied origins against complete fresh conditions.
    /// # Errors
    /// Refuses unavailable ancestry and current bounds without clamping or adopting rules.
    pub async fn explain_recurring_interest_preferences(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringInterestId,
        requested: u64,
        context: RecurringInterestPreferenceContext,
    ) -> Result<RecurringInterestPreferenceExplanation, RequestError<RecurringInterestError>> {
        let revision = revision(requested).map_err(RequestError::Operation)?;
        match self
            .interest(operation(
                principal,
                library,
                operator_permits,
                PreferenceOperation::Explain {
                    id,
                    revision,
                    context: Box::new(context),
                },
            )?)
            .await?
        {
            InterestOutcome::Preferences(PreferenceOutcome::Explanation(v)) => Ok(*v),
            _ => Err(RequestError::Operation(RecurringInterestError::Integrity)),
        }
    }
}
type StoredPreference = (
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
    Option<i64>,
    Option<String>,
    bool,
);
async fn read(
    c: &mut SqliteConnection,
    interest: RecurringInterestRecord,
    requested: i64,
) -> Result<Option<RecurringInterestPreferenceSnapshot>, RecurringInterestError> {
    let row: Option<StoredPreference> = sqlx::query_as("SELECT enabled,CASE WHEN length(CAST(profile_key AS BLOB)) BETWEEN 1 AND 64 THEN profile_key END,profile_revision,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,registered_at,schema_version,cadence_kind,CASE WHEN length(CAST(calendar_definition AS BLOB)) BETWEEN 1 AND 4096 THEN calendar_definition END,calendar_definition IS NULL OR length(CAST(calendar_definition AS BLOB)) BETWEEN 1 AND 4096 FROM recurring_interest_revisions WHERE interest_id=? AND revision=? AND library_id=?")
        .bind(interest.id.0).bind(requested).bind(interest.library.0 as i64).fetch_optional(c).await?;
    row.map(|row| decode(interest, requested, row)).transpose()
}
fn decode(
    interest: RecurringInterestRecord,
    requested: i64,
    row: StoredPreference,
) -> Result<RecurringInterestPreferenceSnapshot, RecurringInterestError> {
    let (
        enabled,
        key,
        profile_revision,
        seconds,
        catch,
        recurring,
        backfill,
        admission,
        selection,
        order,
        time,
        schema,
        kind,
        definition,
        bounded,
    ) = row;
    if !bounded || !matches!(schema, 1 | 2) {
        return Err(RecurringInterestError::Integrity);
    }
    let cadence = match (schema, kind, seconds, catch, definition.as_deref()) {
        (1, None, _, _, None) => {
            discovery::decode_patch((seconds, catch, None, None, None, None, None))?
                .cadence
                .map(DiscoveryCadencePreference::Interval)
        }
        (2, None, None, None, None) => None,
        (2, Some(0), Some(s), Some(c), None) => {
            discovery::decode_patch((Some(s), Some(c), None, None, None, None, None))?
                .cadence
                .map(DiscoveryCadencePreference::Interval)
        }
        (2, Some(1), None, None, Some(text)) => Some(DiscoveryCadencePreference::Calendar(
            definition_codec::decode(text).map_err(|_| RecurringInterestError::Integrity)?,
        )),
        _ => return Err(RecurringInterestError::Integrity),
    };
    let base = decode_revision_with_schema(
        interest,
        requested,
        (
            enabled,
            key,
            profile_revision,
            None,
            None,
            recurring,
            backfill,
            admission,
            selection,
            order,
            time,
            schema,
        ),
        schema,
    )?;
    let mut snapshot = RecurringInterestPreferenceSnapshot::from(base);
    snapshot.schema_version = schema as u16;
    snapshot.discovery.cadence = cadence;
    Ok(snapshot)
}
async fn revise(
    c: &mut SqliteConnection,
    scope: Scope,
    key: &RecurringInterestKey,
    target: i64,
    input: &RecurringInterestPreferenceInput,
) -> Result<RecurringInterestPreferenceRevised, RecurringInterestError> {
    let found = by_key(c, scope, key).await?;
    if let Some(interest) = &found {
        if interest.source != input.source {
            return Err(RecurringInterestError::Conflict);
        }
        if let Some(snapshot) = read(c, interest.clone(), target).await? {
            return if snapshot.schema_version == 2
                && snapshot.enabled == input.enabled
                && snapshot.profile == input.profile
                && snapshot.discovery == input.discovery
            {
                Ok(RecurringInterestPreferenceRevised {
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
    let source_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_sources WHERE id=? AND principal_id=? AND library_id=?)")
        .bind(input.source.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64)
        .fetch_one(&mut *c).await?;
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
    let (kind, definition, (seconds, catch, recurring, backfill, admission, selection, order)) =
        profile_preferences::encode_patch(&input.discovery)?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(RecurringInterestError::Clock);
    }
    let interest = match found {
        Some(interest) => interest,
        None => {
            let id: i64 = sqlx::query_scalar("INSERT INTO recurring_interests(principal_id,library_id,interest_key,source_id,registered_at) VALUES(?,?,?,?,?) RETURNING id")
                .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&key.0)
                .bind(input.source.get() as i64).bind(now).fetch_one(&mut *c).await?;
            let actual = by_id(c, scope, stored_id(id)?)
                .await?
                .ok_or(RecurringInterestError::Integrity)?;
            if actual.source != input.source || actual.registered_at != now {
                return Err(RecurringInterestError::Integrity);
            }
            actual
        }
    };
    let inserted = sqlx::query("INSERT INTO recurring_interest_revisions(interest_id,revision,schema_version,library_id,enabled,profile_key,profile_revision,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,registered_at,cadence_kind,calendar_definition) VALUES(?,?,2,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(interest.id.0).bind(target).bind(scope.library.0 as i64).bind(i64::from(input.enabled))
        .bind(input.profile.key.storage_name()).bind(input.profile.revision as i64)
        .bind(seconds).bind(catch).bind(recurring).bind(backfill).bind(admission).bind(selection)
        .bind(order).bind(now).bind(kind).bind(definition).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(RecurringInterestError::Integrity);
    }
    let snapshot = read(c, interest.clone(), target)
        .await?
        .ok_or(RecurringInterestError::Integrity)?;
    if snapshot.schema_version != 2
        || snapshot.interest != interest
        || snapshot.enabled != input.enabled
        || snapshot.profile != input.profile
        || snapshot.discovery != input.discovery
        || snapshot.registered_at != now
    {
        return Err(RecurringInterestError::Integrity);
    }
    Ok(RecurringInterestPreferenceRevised {
        snapshot,
        replayed: false,
    })
}
pub(super) async fn apply_on_connection(
    c: &mut SqliteConnection,
    scope: Scope,
    operation: PreferenceOperation,
) -> Result<PreferenceOutcome, RecurringInterestError> {
    match operation {
        PreferenceOperation::Revise { key, target, input } => {
            revise(c, scope, &key, target, &input)
                .await
                .map(PreferenceOutcome::Revised)
        }
        PreferenceOperation::Find { key } => {
            let Some(interest) = by_key(c, scope, &key).await? else {
                return Ok(PreferenceOutcome::Snapshot(None));
            };
            current(c, interest).await.map(PreferenceOutcome::Snapshot)
        }
        PreferenceOperation::Current { id } => {
            let Some(interest) = by_id(c, scope, id).await? else {
                return Ok(PreferenceOutcome::Snapshot(None));
            };
            current(c, interest).await.map(PreferenceOutcome::Snapshot)
        }
        PreferenceOperation::Inspect { id, revision } => {
            let snapshot = match by_id(c, scope, id).await? {
                Some(interest) => read(c, interest, revision).await?,
                None => None,
            };
            Ok(PreferenceOutcome::Snapshot(snapshot))
        }
        PreferenceOperation::Explain {
            id,
            revision,
            context,
        } => {
            let interest = by_id(c, scope, id)
                .await?
                .ok_or(RecurringInterestError::NotFound)?;
            let snapshot = read(c, interest, revision)
                .await?
                .ok_or(RecurringInterestError::NotFound)?;
            let profile = profile_preferences::explain_on_connection(
                c,
                scope.library.0 as i64,
                &snapshot.profile.key,
                snapshot.profile.revision as i64,
                DiscoveryPreferenceProfileContext {
                    parallelism: context.parallelism,
                    default_discovery: context.default_discovery,
                    group_discovery: context.group_discovery,
                    subscription_discovery: snapshot.discovery.clone(),
                    operation_discovery: context.operation_discovery,
                    discovery_bounds: context.discovery_bounds,
                },
            )
            .await?;
            Ok(PreferenceOutcome::Explanation(Box::new(
                RecurringInterestPreferenceExplanation { snapshot, profile },
            )))
        }
    }
}
async fn current(
    c: &mut SqliteConnection,
    interest: RecurringInterestRecord,
) -> Result<Option<RecurringInterestPreferenceSnapshot>, RecurringInterestError> {
    let revision = head(c, interest.id)
        .await?
        .ok_or(RecurringInterestError::Integrity)?;
    Ok(Some(
        read(c, interest, revision)
            .await?
            .ok_or(RecurringInterestError::Integrity)?,
    ))
}

impl InterestOperation {
    pub(in crate::persistence) fn current_preferences(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
        id: RecurringInterestId,
    ) -> Result<Self, RecurringInterestError> {
        Ok(Self::Preferences {
            scope: Scope::new(principal, library, permits)?,
            operation: Box::new(PreferenceOperation::Current { id }),
        })
    }
    pub(in crate::persistence) fn inspect_preferences(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
        id: RecurringInterestId,
        requested: u64,
    ) -> Result<Self, RecurringInterestError> {
        Ok(Self::Preferences {
            scope: Scope::new(principal, library, permits)?,
            operation: Box::new(PreferenceOperation::Inspect {
                id,
                revision: revision(requested)?,
            }),
        })
    }
    pub(in crate::persistence) fn explain_preferences(
        principal: PrincipalId,
        library: LibraryId,
        permits: bool,
        id: RecurringInterestId,
        requested: u64,
        context: RecurringInterestPreferenceContext,
    ) -> Result<Self, RecurringInterestError> {
        Ok(Self::Preferences {
            scope: Scope::new(principal, library, permits)?,
            operation: Box::new(PreferenceOperation::Explain {
                id,
                revision: revision(requested)?,
                context: Box::new(context),
            }),
        })
    }
}
