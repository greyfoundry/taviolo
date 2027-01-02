//! Calendar-capable desired profiles through the existing profile owner.
use super::{
    LibraryId, ProfileKey, ProfileOperation, ProfileOutcome, ProfileStoreError, behavior,
    discovery, local_library, sqlite,
};
use crate::execution::calendar::definition_codec;
use sqlx::{Connection, SqliteConnection};
use std::num::NonZeroU64;
use taviolo_core::policy::{
    discovery::{
        self as core, DiscoveryCadencePreference, DiscoveryPatch, DiscoveryPreferenceBounds,
        DiscoveryPreferenceError, DiscoveryPreferencePatch, DiscoveryPreferenceRevision,
        DiscoveryResolutionError,
    },
    profiles::ProfileRevisionRef,
};
/// Sparse desired intent; no current operator bounds, adopted rules or effect grant.
pub type DiscoveryPreferenceProfileInput =
    discovery::DiscoveryProfileInputFor<DiscoveryCadencePreference>;
/// Exact immutable payload identity, including legacy1/2/3 projection.
pub type DiscoveryPreferenceProfileSnapshot =
    discovery::DiscoveryProfileSnapshotFor<DiscoveryCadencePreference>;
/// Fresh caller conditions; calendar support is explicit and never persisted.
pub type DiscoveryPreferenceProfileContext =
    discovery::DiscoveryProfileContextFor<DiscoveryCadencePreference, DiscoveryPreferenceBounds>;
/// Copied bounded configuration observation, never an execution permit.
pub type DiscoveryPreferenceProfileExplanation = discovery::DiscoveryProfileExplanationFor<
    DiscoveryCadencePreference,
    DiscoveryPreferenceBounds,
>;

fn lift_patch(p: DiscoveryPatch) -> DiscoveryPreferencePatch {
    DiscoveryPreferencePatch {
        cadence: p.cadence.map(DiscoveryCadencePreference::Interval),
        recurring_item_limit: p.recurring_item_limit,
        initial_backfill: p.initial_backfill,
        order: p.order,
    }
}
pub(super) fn lower_patch(
    p: &DiscoveryPreferencePatch,
) -> Result<DiscoveryPatch, ProfileStoreError> {
    let cadence = match &p.cadence {
        None => None,
        Some(DiscoveryCadencePreference::Interval(v)) => Some(*v),
        Some(DiscoveryCadencePreference::Calendar(_)) => {
            return Err(ProfileStoreError::UnsupportedSchema);
        }
    };
    Ok(DiscoveryPatch {
        cadence,
        recurring_item_limit: p.recurring_item_limit,
        initial_backfill: p.initial_backfill,
        order: p.order,
    })
}
impl From<discovery::DiscoveryProfileInput> for DiscoveryPreferenceProfileInput {
    fn from(v: discovery::DiscoveryProfileInput) -> Self {
        Self {
            parallelism: v.parallelism,
            parent: v.parent,
            discovery: lift_patch(v.discovery),
        }
    }
}
impl From<discovery::DiscoveryProfileSnapshot> for DiscoveryPreferenceProfileSnapshot {
    fn from(v: discovery::DiscoveryProfileSnapshot) -> Self {
        Self {
            schema_version: v.schema_version,
            revision: v.revision,
            parallelism: v.parallelism,
            parent: v.parent,
            discovery: lift_patch(v.discovery),
        }
    }
}
impl TryFrom<DiscoveryPreferenceProfileSnapshot> for discovery::DiscoveryProfileSnapshot {
    type Error = ProfileStoreError;
    fn try_from(v: DiscoveryPreferenceProfileSnapshot) -> Result<Self, Self::Error> {
        if v.schema_version > 3 {
            return Err(ProfileStoreError::UnsupportedSchema);
        }
        Ok(Self {
            schema_version: v.schema_version,
            revision: v.revision,
            parallelism: v.parallelism,
            parent: v.parent,
            discovery: lower_patch(&v.discovery)?,
        })
    }
}
impl ProfileOperation {
    pub(in crate::persistence) fn revise_preferences(
        library: LibraryId,
        key: &ProfileKey,
        expected: u64,
        input: &DiscoveryPreferenceProfileInput,
    ) -> Result<Self, ProfileStoreError> {
        let library = local_library(library)?;
        let target = i64::try_from(expected)
            .ok()
            .and_then(|v| v.checked_add(1))
            .filter(|v| *v > 0)
            .ok_or(ProfileStoreError::InvalidRequest)?;
        if let Some(parent) = &input.parent {
            behavior::revision(parent.revision)?;
        }
        Ok(Self::RevisePreferences {
            library,
            key: key.clone(),
            target,
            input: Box::new(input.clone()),
        })
    }
    pub(in crate::persistence) fn explain_preferences(
        library: LibraryId,
        key: &ProfileKey,
        requested: u64,
        context: DiscoveryPreferenceProfileContext,
    ) -> Result<Self, ProfileStoreError> {
        let library = local_library(library)?;
        let revision = behavior::revision(requested)?;
        if context.parallelism.operator_ceiling == 0 {
            return Err(ProfileStoreError::Policy(
                taviolo_core::policy::ProfileError::InvalidCeiling,
            ));
        }
        Ok(Self::ExplainPreferences {
            library,
            key: key.clone(),
            revision,
            context: Box::new(context),
        })
    }
}
/// Appends/replays schema4 through the existing acknowledged owner and sequence.
/// # Errors
/// Requires current prepared state and exact same-library bounded ancestry.
/// Retry the identical target and complete desired body after uncertain output.
pub fn revise_discovery_preference_profile(
    root: &std::path::Path,
    library: LibraryId,
    key: &ProfileKey,
    expected: u64,
    input: &DiscoveryPreferenceProfileInput,
) -> Result<DiscoveryPreferenceProfileSnapshot, ProfileStoreError> {
    match sqlite::run_profile(
        root,
        ProfileOperation::revise_preferences(library, key, expected, input)?,
    )? {
        ProfileOutcome::PreferencesRevised(s) => Ok(s),
        _ => Err(ProfileStoreError::Integrity),
    }
}
/// Resolves exact desired history against fresh conditions without adopting rules.
/// # Errors
/// Refuses missing/inconsistent ancestry, invalid civil definitions and current
/// bounds. Does not create a schedule, timer, source, job or effect permission.
pub fn explain_discovery_preference_profile(
    root: &std::path::Path,
    library: LibraryId,
    key: &ProfileKey,
    requested: u64,
    context: DiscoveryPreferenceProfileContext,
) -> Result<DiscoveryPreferenceProfileExplanation, ProfileStoreError> {
    match sqlite::run_profile(
        root,
        ProfileOperation::explain_preferences(library, key, requested, context)?,
    )? {
        ProfileOutcome::PreferencesExplained(s) => Ok(*s),
        _ => Err(ProfileStoreError::Integrity),
    }
}
type StoredFields = (
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    bool,
    bool,
);
pub(super) async fn read_v4(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
) -> Result<DiscoveryPreferenceProfileSnapshot, ProfileStoreError> {
    let row:Option<StoredFields>=sqlx::query_as("SELECT parallelism,cadence_kind,poll_seconds,poll_catch_up,CASE WHEN length(CAST(calendar_definition AS BLOB)) BETWEEN 1 AND 4096 THEN calendar_definition END,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,CASE WHEN length(CAST(parent_key AS BLOB)) BETWEEN 1 AND 64 THEN parent_key END,parent_revision,parent_key IS NULL OR length(CAST(parent_key AS BLOB)) BETWEEN 1 AND 64,calendar_definition IS NULL OR length(CAST(calendar_definition AS BLOB)) BETWEEN 1 AND 4096 FROM profile_revisions_v4 WHERE library_id=? AND profile_key=? AND revision=? AND schema_version=4").bind(library).bind(&key.0).bind(requested).fetch_optional(c).await?;
    decode(requested, row.ok_or(ProfileStoreError::Integrity)?)
}
fn decode(
    requested: i64,
    row: StoredFields,
) -> Result<DiscoveryPreferenceProfileSnapshot, ProfileStoreError> {
    let (
        parallelism,
        kind,
        seconds,
        catch,
        definition,
        recurring,
        backfill,
        admission,
        selection,
        order,
        parent_key,
        parent_revision,
        parent_bounded,
        definition_bounded,
    ) = row;
    if !definition_bounded {
        return Err(ProfileStoreError::Integrity);
    }
    let cadence = match (kind, seconds, catch, definition.as_deref()) {
        (None, None, None, None) => None,
        (Some(0), Some(s), Some(c), None) => {
            discovery::decode_patch((Some(s), Some(c), None, None, None, None, None))?
                .cadence
                .map(DiscoveryCadencePreference::Interval)
        }
        (Some(1), None, None, Some(text)) => Some(DiscoveryCadencePreference::Calendar(
            definition_codec::decode(text).map_err(|_| ProfileStoreError::Integrity)?,
        )),
        _ => return Err(ProfileStoreError::Integrity),
    };
    let old = discovery::decode(
        requested,
        (
            parallelism,
            None,
            None,
            recurring,
            backfill,
            admission,
            selection,
            order,
            parent_key,
            parent_revision,
            parent_bounded,
        ),
    )?;
    let mut snapshot = DiscoveryPreferenceProfileSnapshot::from(old);
    snapshot.schema_version = 4;
    snapshot.discovery.cadence = cadence;
    Ok(snapshot)
}
pub(in crate::persistence) fn encode_patch(
    p: &DiscoveryPreferencePatch,
) -> Result<(Option<i64>, Option<String>, discovery::StoredDiscoveryPatch), ProfileStoreError> {
    let (kind, definition, interval) = match &p.cadence {
        None => (None, None, None),
        Some(DiscoveryCadencePreference::Interval(v)) => (Some(0), None, Some(*v)),
        Some(DiscoveryCadencePreference::Calendar(v)) => (
            Some(1),
            Some(definition_codec::encode(v).map_err(ProfileStoreError::CalendarPolicy)?),
            None,
        ),
    };
    Ok((
        kind,
        definition,
        discovery::encode_patch(DiscoveryPatch {
            cadence: interval,
            recurring_item_limit: p.recurring_item_limit,
            initial_backfill: p.initial_backfill,
            order: p.order,
        }),
    ))
}
pub(super) fn explain(
    loaded: &[discovery::Loaded],
    context: DiscoveryPreferenceProfileContext,
) -> Result<DiscoveryPreferenceProfileExplanation, ProfileStoreError> {
    let selected = loaded.first().ok_or(ProfileStoreError::Integrity)?;
    let parallelism = behavior::explain(
        &discovery::parallelism_projection(loaded),
        context.parallelism,
    )?;
    let revisions: Vec<_> = loaded
        .iter()
        .map(|n| DiscoveryPreferenceRevision {
            reference: ProfileRevisionRef {
                profile: n.key.0.as_str(),
                revision: NonZeroU64::new(n.snapshot.revision)
                    .expect("validated exact profile revision"),
            },
            parent: n.snapshot.parent.as_ref().map(behavior::core_reference),
            patch: n.snapshot.discovery.clone(),
        })
        .collect();
    let resolved = core::resolve_discovery_preferences(
        context.default_discovery,
        &revisions,
        Some(revisions[0].reference),
        context.group_discovery,
        context.subscription_discovery,
        context.operation_discovery,
        context.discovery_bounds,
    )
    .map_err(|e| match e {
        DiscoveryPreferenceError::Discovery(DiscoveryResolutionError::Ancestry(e)) => {
            behavior::resolution_error(e)
        }
        DiscoveryPreferenceError::Discovery(DiscoveryResolutionError::Bounds(e)) => {
            ProfileStoreError::DiscoveryPolicy(e)
        }
        DiscoveryPreferenceError::CalendarDisabled => ProfileStoreError::CalendarDisabled,
        DiscoveryPreferenceError::Calendar(e) => ProfileStoreError::CalendarPolicy(e),
    })?;
    let lineage: Vec<_> = resolved
        .chain
        .into_iter()
        .map(behavior::owned_reference)
        .collect();
    if lineage != parallelism.lineage {
        return Err(ProfileStoreError::Integrity);
    }
    Ok(DiscoveryPreferenceProfileExplanation {
        snapshot: selected.snapshot.clone(),
        parallelism: discovery::DiscoveryParallelismExplanation {
            value: parallelism.effective_parallelism,
            ceiling: parallelism.operator_ceiling,
            source: parallelism.source,
        },
        policy: resolved.policy,
        bounds: resolved.bounds,
        origins: discovery::DiscoveryProfileOrigins {
            cadence: discovery::origin(resolved.origins.cadence),
            recurring_item_limit: discovery::origin(resolved.origins.recurring_item_limit),
            initial_backfill: discovery::origin(resolved.origins.initial_backfill),
            order: discovery::origin(resolved.origins.order),
        },
        lineage,
    })
}
pub(super) async fn explain_owned(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
    context: DiscoveryPreferenceProfileContext,
) -> Result<DiscoveryPreferenceProfileExplanation, ProfileStoreError> {
    let mut tx = c.begin().await?;
    let outcome = explain_on_connection(&mut tx, library, key, requested, context).await;
    behavior::finish(tx, outcome).await
}

/// Uses the caller's existing owner and transaction; never reacquires either.
pub(in crate::persistence) async fn explain_on_connection(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
    context: DiscoveryPreferenceProfileContext,
) -> Result<DiscoveryPreferenceProfileExplanation, ProfileStoreError> {
    let snapshot = discovery::read(c, library, key, requested)
        .await?
        .ok_or(ProfileStoreError::NotFound)?;
    let loaded = discovery::ancestry(c, library, key, snapshot).await?;
    explain(&loaded, context)
}
