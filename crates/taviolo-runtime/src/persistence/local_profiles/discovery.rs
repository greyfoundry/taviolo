//! Composite desired profiles through the existing profile owner and revision identity.
use super::{
    BehaviorProfileSnapshot, BehaviorProfileValueSource, LibraryId, ProfileKey, ProfileOperation,
    ProfileOutcome, ProfileParent, ProfileResolutionContext, ProfileStoreError, behavior,
    local_library, preferences, sqlite,
};
use sqlx::{Connection, SqliteConnection};
use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use taviolo_core::{
    policy::{
        discovery::{
            self, CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryOrigin,
            DiscoveryPatch, DiscoveryPatchFor, DiscoveryPolicyFor, DiscoveryResolutionError,
            DiscoveryRevision, InitialBackfill,
        },
        profiles::{self, ProfileRevisionRef},
    },
    subscriptions::intervals::IntervalCatchUp,
};

/// Desired fields only; current operator conditions and effect grants are separate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryProfileInputFor<Cadence> {
    pub parallelism: Option<NonZeroU16>,
    pub parent: Option<ProfileParent>,
    pub discovery: DiscoveryPatchFor<Cadence>,
}
/// Actual immutable payload kind. Legacy kinds project omitted discovery fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryProfileSnapshotFor<Cadence> {
    pub schema_version: u16,
    pub revision: u64,
    pub parallelism: Option<NonZeroU16>,
    pub parent: Option<ProfileParent>,
    pub discovery: DiscoveryPatchFor<Cadence>,
}
impl<Cadence> From<BehaviorProfileSnapshot> for DiscoveryProfileSnapshotFor<Cadence> {
    fn from(value: BehaviorProfileSnapshot) -> Self {
        Self {
            schema_version: value.schema_version,
            revision: value.revision,
            parallelism: value.parallelism,
            parent: value.parent,
            discovery: DiscoveryPatchFor::default(),
        }
    }
}
impl<Cadence> DiscoveryProfileSnapshotFor<Cadence> {
    fn parallelism_projection(&self) -> BehaviorProfileSnapshot {
        BehaviorProfileSnapshot {
            schema_version: self.schema_version,
            revision: self.revision,
            parallelism: self.parallelism,
            parent: self.parent.clone(),
        }
    }
}
/// Fresh observations. Parallelism retains its existing scalar-context semantics.
/// Discovery separately supports group, subscription and operation replacements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryProfileContextFor<Cadence, Bounds> {
    pub parallelism: ProfileResolutionContext,
    pub default_discovery: DiscoveryPolicyFor<Cadence>,
    pub group_discovery: DiscoveryPatchFor<Cadence>,
    pub subscription_discovery: DiscoveryPatchFor<Cadence>,
    pub operation_discovery: DiscoveryPatchFor<Cadence>,
    pub discovery_bounds: Bounds,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscoveryProfileValueSource {
    Default,
    ProfileRevision(ProfileParent),
    GroupOverride,
    SubscriptionOverride,
    OperationOverride,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryProfileOrigins {
    pub cadence: DiscoveryProfileValueSource,
    pub recurring_item_limit: DiscoveryProfileValueSource,
    pub initial_backfill: DiscoveryProfileValueSource,
    pub order: DiscoveryProfileValueSource,
}
/// Copied scalar projection, never a lower-kind stored snapshot or effect permit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryParallelismExplanation {
    pub value: NonZeroU16,
    pub ceiling: NonZeroU16,
    pub source: BehaviorProfileValueSource,
}
/// A bounded current configuration observation, not a job plan or reservation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryProfileExplanationFor<Cadence, Bounds> {
    pub snapshot: DiscoveryProfileSnapshotFor<Cadence>,
    pub parallelism: DiscoveryParallelismExplanation,
    pub policy: DiscoveryPolicyFor<Cadence>,
    pub bounds: Bounds,
    pub origins: DiscoveryProfileOrigins,
    pub lineage: Vec<ProfileParent>,
}
/// Existing concrete interval aliases retain source-compatible construction and defaults.
pub type DiscoveryProfileInput = DiscoveryProfileInputFor<DiscoveryCadence>;
pub type DiscoveryProfileSnapshot = DiscoveryProfileSnapshotFor<DiscoveryCadence>;
pub type DiscoveryProfileContext = DiscoveryProfileContextFor<DiscoveryCadence, DiscoveryBounds>;
pub type DiscoveryProfileExplanation =
    DiscoveryProfileExplanationFor<DiscoveryCadence, DiscoveryBounds>;
impl<Cadence> Default for DiscoveryProfileInputFor<Cadence> {
    fn default() -> Self {
        Self {
            parallelism: None,
            parent: None,
            discovery: DiscoveryPatchFor::default(),
        }
    }
}
impl ProfileOperation {
    pub(in crate::persistence) fn revise_discovery(
        library: LibraryId,
        key: &ProfileKey,
        expected: u64,
        input: &DiscoveryProfileInput,
    ) -> Result<Self, ProfileStoreError> {
        let library = local_library(library)?;
        let target = i64::try_from(expected)
            .ok()
            .and_then(|v| v.checked_add(1))
            .filter(|n| *n > 0)
            .ok_or(ProfileStoreError::InvalidRequest)?;
        if let Some(parent) = &input.parent {
            behavior::revision(parent.revision)?;
        }
        Ok(Self::ReviseDiscovery {
            library,
            key: key.clone(),
            target,
            input: Box::new(input.clone()),
        })
    }
    pub(in crate::persistence) fn explain_discovery(
        library: LibraryId,
        key: &ProfileKey,
        requested: u64,
        context: DiscoveryProfileContext,
    ) -> Result<Self, ProfileStoreError> {
        let library = local_library(library)?;
        let revision = behavior::revision(requested)?;
        if context.parallelism.operator_ceiling == 0 {
            return Err(ProfileStoreError::Policy(
                taviolo_core::policy::ProfileError::InvalidCeiling,
            ));
        }
        Ok(Self::ExplainDiscovery {
            library,
            key: key.clone(),
            revision,
            context: Box::new(context),
        })
    }
}
/// Appends/replays schema3 through the existing acknowledged native owner.
///
/// # Errors
/// Requires current prepared state and exact same-library bounded ancestry.
/// After uncertain output retry the identical target and complete desired body.
pub fn revise_discovery_profile(
    root: &std::path::Path,
    library: LibraryId,
    key: &ProfileKey,
    expected: u64,
    input: &DiscoveryProfileInput,
) -> Result<DiscoveryProfileSnapshot, ProfileStoreError> {
    match sqlite::run_profile(
        root,
        ProfileOperation::revise_discovery(library, key, expected, input)?,
    )? {
        ProfileOutcome::DiscoveryRevised(snapshot) => Ok(snapshot),
        _ => Err(ProfileStoreError::Integrity),
    }
}
/// Reads an exact supported payload and resolves copied current preferences.
///
/// # Errors
/// Rejects malformed/missing records, inconsistent ancestry and current bounds.
/// This operation creates no state, source, timer, job, reservation or permission.
pub fn explain_discovery_profile(
    root: &std::path::Path,
    library: LibraryId,
    key: &ProfileKey,
    requested: u64,
    context: DiscoveryProfileContext,
) -> Result<DiscoveryProfileExplanation, ProfileStoreError> {
    match sqlite::run_profile(
        root,
        ProfileOperation::explain_discovery(library, key, requested, context)?,
    )? {
        ProfileOutcome::DiscoveryExplained(explanation) => Ok(*explanation),
        _ => Err(ProfileStoreError::Integrity),
    }
}
fn positive(raw: i64) -> Result<NonZeroU32, ProfileStoreError> {
    u32::try_from(raw)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(ProfileStoreError::Integrity)
}
fn catch_up(raw: i64) -> Result<IntervalCatchUp, ProfileStoreError> {
    match raw {
        0 => Ok(IntervalCatchUp::All),
        1 => Ok(IntervalCatchUp::Latest),
        _ => Err(ProfileStoreError::Integrity),
    }
}
/// One storage codec shared by named and recurring-interest discovery preferences.
pub(in crate::persistence) type StoredDiscoveryPatch = (
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
);
pub(in crate::persistence) fn decode_patch(
    fields: StoredDiscoveryPatch,
) -> Result<DiscoveryPatch, ProfileStoreError> {
    let (seconds, catch, recurring, kind, admission, selection, order) = fields;
    let cadence = match (seconds, catch) {
        (None, None) => None,
        (Some(s), Some(c)) => Some(DiscoveryCadence {
            interval_seconds: positive(s)?,
            catch_up: catch_up(c)?,
        }),
        _ => return Err(ProfileStoreError::Integrity),
    };
    let initial_backfill = match (kind, admission, selection) {
        (None, None, None) => None,
        (Some(0), None, None) => Some(InitialBackfill::Disabled),
        (Some(1), Some(a), None) => Some(InitialBackfill::AllDiscovered {
            admission_limit: positive(a)?,
        }),
        (Some(2), Some(a), Some(s)) => Some(InitialBackfill::MostRecentObserved {
            selection_limit: positive(s)?,
            admission_limit: positive(a)?,
        }),
        _ => return Err(ProfileStoreError::Integrity),
    };
    let order = match order {
        None => None,
        Some(0) => Some(CandidateOrder::OldestObserved),
        Some(1) => Some(CandidateOrder::NewestObserved),
        _ => return Err(ProfileStoreError::Integrity),
    };
    Ok(DiscoveryPatch {
        cadence,
        recurring_item_limit: recurring.map(positive).transpose()?,
        initial_backfill,
        order,
    })
}
pub(in crate::persistence) fn encode_patch(discovery: DiscoveryPatch) -> StoredDiscoveryPatch {
    let (backfill, admission, selection) = match discovery.initial_backfill {
        None => (None, None, None),
        Some(InitialBackfill::Disabled) => (Some(0_i64), None, None),
        Some(InitialBackfill::AllDiscovered { admission_limit }) => {
            (Some(1), Some(i64::from(admission_limit.get())), None)
        }
        Some(InitialBackfill::MostRecentObserved {
            selection_limit,
            admission_limit,
        }) => (
            Some(2),
            Some(i64::from(admission_limit.get())),
            Some(i64::from(selection_limit.get())),
        ),
    };
    (
        discovery
            .cadence
            .map(|p| i64::from(p.interval_seconds.get())),
        discovery.cadence.map(|p| match p.catch_up {
            IntervalCatchUp::All => 0_i64,
            IntervalCatchUp::Latest => 1,
        }),
        discovery.recurring_item_limit.map(|n| i64::from(n.get())),
        backfill,
        admission,
        selection,
        discovery.order.map(|o| match o {
            CandidateOrder::OldestObserved => 0_i64,
            CandidateOrder::NewestObserved => 1,
        }),
    )
}
pub(super) type StoredFields = (
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    bool,
);
pub(super) async fn read(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
) -> Result<Option<preferences::DiscoveryPreferenceProfileSnapshot>, ProfileStoreError> {
    let Some(kind) = behavior::schema(c, library, key, requested).await? else {
        return Ok(None);
    };
    if kind < 3 {
        return behavior::read(c, library, key, requested)
            .await
            .map(|s| s.map(Into::into));
    }
    if kind == 4 {
        return preferences::read_v4(c, library, key, requested)
            .await
            .map(Some);
    }
    let row:Option<StoredFields>=sqlx::query_as("SELECT parallelism,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,CASE WHEN length(CAST(parent_key AS BLOB)) BETWEEN 1 AND 64 THEN parent_key END,parent_revision,parent_key IS NULL OR length(CAST(parent_key AS BLOB)) BETWEEN 1 AND 64 FROM profile_revisions_v3 WHERE library_id=? AND profile_key=? AND revision=? AND schema_version=3")
        .bind(library).bind(&key.0).bind(requested).fetch_optional(c).await?;
    decode(requested, row.ok_or(ProfileStoreError::Integrity)?).map(|s| Some(s.into()))
}
pub(super) fn decode(
    requested: i64,
    row: StoredFields,
) -> Result<DiscoveryProfileSnapshot, ProfileStoreError> {
    if requested <= 0 {
        return Err(ProfileStoreError::Integrity);
    }
    let (
        parallelism,
        seconds,
        catch,
        recurring,
        kind,
        admission,
        selection,
        order,
        parent_key,
        parent_revision,
        parent_bounded,
    ) = row;
    if !parent_bounded {
        return Err(ProfileStoreError::Integrity);
    }
    let discovery = decode_patch((seconds, catch, recurring, kind, admission, selection, order))?;
    let parent = match (parent_key, parent_revision) {
        (None, None) => None,
        (Some(key), Some(revision)) if revision > 0 => Some(ProfileParent {
            key: ProfileKey::parse(&key).map_err(|_| ProfileStoreError::Integrity)?,
            revision: revision as u64,
        }),
        _ => return Err(ProfileStoreError::Integrity),
    };
    Ok(DiscoveryProfileSnapshot {
        schema_version: 3,
        revision: requested as u64,
        parallelism: parallelism.map(behavior::scalar).transpose()?,
        parent,
        discovery,
    })
}

pub(super) struct Loaded {
    pub(super) key: ProfileKey,
    pub(super) snapshot: preferences::DiscoveryPreferenceProfileSnapshot,
}
/// The one bounded native fetch loop; core remains the ancestry authority.
pub(super) async fn ancestry(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    snapshot: preferences::DiscoveryPreferenceProfileSnapshot,
) -> Result<Vec<Loaded>, ProfileStoreError> {
    let mut next = snapshot.parent.clone();
    let mut loaded = vec![Loaded {
        key: key.clone(),
        snapshot,
    }];
    while let Some(parent) = next {
        if loaded.len() == profiles::MAX_PROFILE_DEPTH
            || loaded
                .iter()
                .any(|n| n.key == parent.key && n.snapshot.revision == parent.revision)
        {
            break;
        }
        let Some(snapshot) = read(
            c,
            library,
            &parent.key,
            behavior::revision(parent.revision)?,
        )
        .await?
        else {
            break;
        };
        next = snapshot.parent.clone();
        loaded.push(Loaded {
            key: parent.key,
            snapshot,
        });
    }
    Ok(loaded)
}
pub(super) fn legacy_projection(
    loaded: Vec<Loaded>,
) -> Result<Vec<behavior::Loaded>, ProfileStoreError> {
    if loaded.iter().any(|n| n.snapshot.schema_version > 2) {
        return Err(ProfileStoreError::UnsupportedSchema);
    }
    Ok(parallelism_projection(&loaded))
}
pub(super) fn parallelism_projection(loaded: &[Loaded]) -> Vec<behavior::Loaded> {
    loaded
        .iter()
        .map(|n| behavior::Loaded {
            key: n.key.clone(),
            snapshot: n.snapshot.parallelism_projection(),
        })
        .collect()
}
pub(super) fn origin(origin: DiscoveryOrigin<&str>) -> DiscoveryProfileValueSource {
    match origin {
        DiscoveryOrigin::Default => DiscoveryProfileValueSource::Default,
        DiscoveryOrigin::Profile(r) => {
            DiscoveryProfileValueSource::ProfileRevision(behavior::owned_reference(r))
        }
        DiscoveryOrigin::GroupOverride => DiscoveryProfileValueSource::GroupOverride,
        DiscoveryOrigin::SubscriptionOverride => DiscoveryProfileValueSource::SubscriptionOverride,
        DiscoveryOrigin::OperationOverride => DiscoveryProfileValueSource::OperationOverride,
    }
}
fn explain(
    loaded: &[Loaded],
    context: DiscoveryProfileContext,
) -> Result<DiscoveryProfileExplanation, ProfileStoreError> {
    if loaded.iter().any(|n| n.snapshot.schema_version > 3) {
        return Err(ProfileStoreError::UnsupportedSchema);
    }
    let selected = loaded.first().ok_or(ProfileStoreError::Integrity)?;
    let parallelism = behavior::explain(&parallelism_projection(loaded), context.parallelism)?;
    let revisions: Vec<_> = loaded
        .iter()
        .map(|n| {
            Ok(DiscoveryRevision {
                reference: ProfileRevisionRef {
                    profile: n.key.0.as_str(),
                    revision: NonZeroU64::new(n.snapshot.revision)
                        .expect("validated exact profile revision"),
                },
                parent: n.snapshot.parent.as_ref().map(behavior::core_reference),
                patch: preferences::lower_patch(&n.snapshot.discovery)?,
            })
        })
        .collect::<Result<_, ProfileStoreError>>()?;
    let result = discovery::resolve_discovery_policy(
        context.default_discovery,
        &revisions,
        Some(revisions[0].reference),
        context.group_discovery,
        context.subscription_discovery,
        context.operation_discovery,
        context.discovery_bounds,
    )
    .map_err(|e| match e {
        DiscoveryResolutionError::Ancestry(e) => behavior::resolution_error(e),
        DiscoveryResolutionError::Bounds(e) => ProfileStoreError::DiscoveryPolicy(e),
    })?;
    let lineage: Vec<_> = result
        .chain
        .into_iter()
        .map(behavior::owned_reference)
        .collect();
    if lineage != parallelism.lineage {
        return Err(ProfileStoreError::Integrity);
    }
    Ok(DiscoveryProfileExplanation {
        snapshot: selected.snapshot.clone().try_into()?,
        parallelism: DiscoveryParallelismExplanation {
            value: parallelism.effective_parallelism,
            ceiling: parallelism.operator_ceiling,
            source: parallelism.source,
        },
        policy: result.policy,
        bounds: result.bounds,
        origins: DiscoveryProfileOrigins {
            cadence: origin(result.origins.cadence),
            recurring_item_limit: origin(result.origins.recurring_item_limit),
            initial_backfill: origin(result.origins.initial_backfill),
            order: origin(result.origins.order),
        },
        lineage,
    })
}
/// Checks the exact complete bounded ancestry without applying current bounds to desired intent.
pub(in crate::persistence) async fn validate_reference_on_connection(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
) -> Result<(), ProfileStoreError> {
    let snapshot = read(c, library, key, requested)
        .await?
        .ok_or(ProfileStoreError::NotFound)?;
    let loaded = ancestry(c, library, key, snapshot).await?;
    behavior::explain(
        &parallelism_projection(&loaded),
        ProfileResolutionContext {
            default_parallelism: 1,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: u16::MAX,
        },
    )?;
    Ok(())
}
/// Connection-scoped resolution for callers already holding the existing owner
/// and transaction. It never reacquires a root, starts a transaction or grants effects.
pub(in crate::persistence) async fn explain_on_connection(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
    context: DiscoveryProfileContext,
) -> Result<DiscoveryProfileExplanation, ProfileStoreError> {
    let snapshot = read(c, library, key, requested)
        .await?
        .ok_or(ProfileStoreError::NotFound)?;
    let loaded = ancestry(c, library, key, snapshot).await?;
    explain(&loaded, context)
}
pub(super) async fn explain_owned(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
    context: DiscoveryProfileContext,
) -> Result<DiscoveryProfileExplanation, ProfileStoreError> {
    let mut tx = c.begin().await?;
    let outcome = explain_on_connection(&mut tx, library, key, requested, context).await;
    behavior::finish(tx, outcome).await
}
pub(super) async fn revise_owned(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    target: i64,
    input: &DiscoveryProfileInput,
) -> Result<DiscoveryProfileSnapshot, ProfileStoreError> {
    revise_preferences_owned(c, library, key, target, &input.clone().into(), 3)
        .await?
        .try_into()
}
pub(super) async fn revise_preferences_owned(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    target: i64,
    input: &preferences::DiscoveryPreferenceProfileInput,
    kind: u16,
) -> Result<preferences::DiscoveryPreferenceProfileSnapshot, ProfileStoreError> {
    let mut tx = c.begin_with("BEGIN IMMEDIATE").await?;
    let outcome = revise(&mut tx, library, key, target, input, kind).await;
    behavior::finish(tx, outcome).await
}

async fn revise(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    target: i64,
    input: &preferences::DiscoveryPreferenceProfileInput,
    kind: u16,
) -> Result<preferences::DiscoveryPreferenceProfileSnapshot, ProfileStoreError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM authority_libraries WHERE id=?)")
            .bind(library)
            .fetch_one(&mut *c)
            .await?;
    if !exists {
        return Err(ProfileStoreError::NotFound);
    }
    if let Some(snapshot) = read(c, library, key, target).await? {
        return if snapshot.schema_version == kind
            && snapshot.parallelism == input.parallelism
            && snapshot.parent == input.parent
            && snapshot.discovery == input.discovery
        {
            Ok(snapshot)
        } else {
            Err(ProfileStoreError::Conflict)
        };
    }
    let head: Option<(i64,i64)> = sqlx::query_as(
        "SELECT revision,schema_version FROM profile_revision_headers WHERE library_id=? AND profile_key=? ORDER BY revision DESC LIMIT 1",
    )
    .bind(library)
    .bind(&key.0)
    .fetch_optional(&mut *c)
    .await?;
    if head.map_or(0, |v| v.0) != target - 1 {
        return Err(ProfileStoreError::Conflict);
    }
    if head.is_some_and(|v| v.1 > i64::from(kind)) {
        return Err(ProfileStoreError::UnsupportedSchema);
    }
    let snapshot = preferences::DiscoveryPreferenceProfileSnapshot {
        schema_version: kind,
        revision: target as u64,
        parallelism: input.parallelism,
        parent: input.parent.clone(),
        discovery: input.discovery.clone(),
    };
    let loaded = ancestry(c, library, key, snapshot.clone()).await?;
    if loaded
        .iter()
        .any(|node| node.snapshot.schema_version > kind)
    {
        return Err(ProfileStoreError::UnsupportedSchema);
    }
    // Validate complete exact ancestry with the existing scalar core rule. Desired
    // positive types already fit their storage ranges; no current bounds are stored.
    behavior::explain(
        &parallelism_projection(&loaded),
        ProfileResolutionContext {
            default_parallelism: 1,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: u16::MAX,
        },
    )?;
    let (
        cadence_kind,
        definition,
        (seconds, catch, recurring, backfill, admission, selection, order),
    ) = preferences::encode_patch(&input.discovery)?;
    let inserted = if kind == 4 {
        sqlx::query("INSERT INTO profile_revisions_v4(library_id,profile_key,revision,parallelism,cadence_kind,poll_seconds,poll_catch_up,calendar_definition,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,parent_key,parent_revision) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(library).bind(&key.0).bind(target).bind(input.parallelism.map(|n|i64::from(n.get())))
        .bind(cadence_kind).bind(seconds).bind(catch).bind(definition).bind(recurring).bind(backfill).bind(admission).bind(selection).bind(order)
        .bind(input.parent.as_ref().map(|p|p.key.0.as_str())).bind(input.parent.as_ref().map(|p|p.revision as i64)).execute(&mut *c).await?
    } else {
        if kind != 3 || definition.is_some() {
            return Err(ProfileStoreError::UnsupportedSchema);
        }
        sqlx::query("INSERT INTO profile_revisions_v3(library_id,profile_key,revision,parallelism,poll_seconds,poll_catch_up,recurring_item_limit,backfill_kind,backfill_admission_limit,backfill_selection_limit,candidate_order,parent_key,parent_revision) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(library).bind(&key.0).bind(target).bind(input.parallelism.map(|n|i64::from(n.get())))
        .bind(seconds).bind(catch).bind(recurring).bind(backfill).bind(admission).bind(selection).bind(order)
        .bind(input.parent.as_ref().map(|p|p.key.0.as_str())).bind(input.parent.as_ref().map(|p|p.revision as i64)).execute(&mut *c).await?
    };
    if inserted.rows_affected() != 1 {
        return Err(ProfileStoreError::Integrity);
    }
    let stored = read(c, library, key, target)
        .await?
        .ok_or(ProfileStoreError::Integrity)?;
    if stored != snapshot {
        return Err(ProfileStoreError::Integrity);
    }
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row() -> StoredFields {
        (
            Some(7),
            Some(60),
            Some(1),
            Some(4),
            Some(2),
            Some(2),
            Some(32),
            Some(1),
            Some("exact-parent".to_owned()),
            Some(1),
            true,
        )
    }
    #[test]
    fn composite_decoder_preserves_exact_discriminants_nullable_choices_and_u32_boundaries() {
        let decoded = decode(1, row()).unwrap();
        assert_eq!(decoded.schema_version, 3);
        assert_eq!(
            decoded.discovery.cadence.unwrap().catch_up,
            IntervalCatchUp::Latest
        );
        assert_eq!(
            decoded.discovery.order,
            Some(CandidateOrder::NewestObserved)
        );
        assert_eq!(
            decoded.discovery.initial_backfill,
            Some(InitialBackfill::MostRecentObserved {
                selection_limit: NonZeroU32::new(32).unwrap(),
                admission_limit: NonZeroU32::new(2).unwrap()
            })
        );
        let mut maximum = row();
        maximum.0 = Some(65535);
        maximum.1 = Some(u32::MAX as i64);
        maximum.2 = Some(0);
        maximum.3 = Some(u32::MAX as i64);
        maximum.4 = Some(1);
        maximum.5 = Some(u32::MAX as i64);
        maximum.6 = None;
        maximum.7 = Some(0);
        maximum.8 = None;
        maximum.9 = None;
        let value = decode(i64::MAX, maximum).unwrap();
        assert_eq!(value.revision, i64::MAX as u64);
        assert_eq!(value.parallelism.unwrap().get(), u16::MAX);
        assert_eq!(
            value.discovery.cadence.unwrap().interval_seconds.get(),
            u32::MAX
        );
        assert_eq!(
            value.discovery.cadence.unwrap().catch_up,
            IntervalCatchUp::All
        );
        assert_eq!(value.discovery.order, Some(CandidateOrder::OldestObserved));
        assert_eq!(
            value.discovery.initial_backfill,
            Some(InitialBackfill::AllDiscovered {
                admission_limit: NonZeroU32::MAX
            })
        );
        let omitted: StoredFields = (
            None, None, None, None, None, None, None, None, None, None, true,
        );
        assert_eq!(
            decode(1, omitted.clone()).unwrap().discovery,
            DiscoveryPatch::default()
        );
        let mut disabled = omitted;
        disabled.4 = Some(0);
        assert_eq!(
            decode(1, disabled).unwrap().discovery.initial_backfill,
            Some(InitialBackfill::Disabled)
        );
        assert!(!format!("{decoded:?}").contains("exact-parent"));
    }
    #[test]
    fn composite_decoder_refuses_malformed_partial_or_unknown_stored_values_without_raw_sources() {
        let mut malformed = Vec::new();
        for value in [0, -1, 65536] {
            let mut r = row();
            r.0 = Some(value);
            malformed.push(r);
        }
        for value in [0, -1, u32::MAX as i64 + 1] {
            for field in [1, 3, 5, 6] {
                let mut r = row();
                match field {
                    1 => r.1 = Some(value),
                    3 => r.3 = Some(value),
                    5 => r.5 = Some(value),
                    6 => r.6 = Some(value),
                    _ => unreachable!(),
                };
                malformed.push(r);
            }
        }
        for value in [-1, 2] {
            let mut r = row();
            r.2 = Some(value);
            malformed.push(r);
            let mut r = row();
            r.7 = Some(value);
            malformed.push(r);
        }
        let mut r = row();
        r.1 = None;
        malformed.push(r);
        let mut r = row();
        r.2 = None;
        malformed.push(r);
        for kind in [None, Some(-1), Some(0), Some(1), Some(3)] {
            let mut r = row();
            r.4 = kind;
            malformed.push(r);
        }
        let mut r = row();
        r.5 = None;
        malformed.push(r);
        let mut r = row();
        r.6 = None;
        malformed.push(r);
        let mut r = row();
        r.8 = None;
        malformed.push(r);
        let mut r = row();
        r.9 = None;
        malformed.push(r);
        let mut r = row();
        r.9 = Some(0);
        malformed.push(r);
        for invalid in ["bad parent".to_owned(), "x".repeat(65), "é".to_owned()] {
            let mut r = row();
            r.8 = Some(invalid);
            malformed.push(r);
        }
        // A bounded SQL projection must never turn a discarded parent into omission.
        let mut r = row();
        r.8 = None;
        r.9 = None;
        r.10 = false;
        malformed.push(r);
        for r in malformed {
            let error = decode(1, r).unwrap_err();
            assert_eq!(error, ProfileStoreError::Integrity);
            assert!(std::error::Error::source(&error).is_none());
        }
        for revision in [0, -1] {
            assert_eq!(decode(revision, row()), Err(ProfileStoreError::Integrity));
        }
    }
}

#[cfg(test)]
mod held_connection_tests {
    use super::*;
    use crate::persistence::{
        StateAuthority,
        local_authority::{ProvisioningKey, provision_local_scope},
    };
    use sqlx::ConnectOptions;
    use taviolo_core::policy::discovery::DiscoveryPolicy;
    #[test]
    fn composite_explanation_uses_the_callers_held_connection_and_does_not_commit_its_transaction()
    {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("held-discovery").unwrap(),
        )
        .unwrap();
        let name = ProfileKey::parse("uncommitted-profile").unwrap();
        let input = DiscoveryProfileInput {
            parallelism: NonZeroU16::new(3),
            parent: None,
            discovery: DiscoveryPatch {
                initial_backfill: Some(InitialBackfill::Disabled),
                ..DiscoveryPatch::default()
            },
        };
        let context = DiscoveryProfileContext {
            parallelism: ProfileResolutionContext {
                default_parallelism: 1,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
            default_discovery: DiscoveryPolicy {
                cadence: DiscoveryCadence {
                    interval_seconds: NonZeroU32::new(60).unwrap(),
                    catch_up: IntervalCatchUp::All,
                },
                recurring_item_limit: NonZeroU32::new(4).unwrap(),
                initial_backfill: InitialBackfill::Disabled,
                order: CandidateOrder::OldestObserved,
            },
            group_discovery: DiscoveryPatch::default(),
            subscription_discovery: DiscoveryPatch::default(),
            operation_discovery: DiscoveryPatch::default(),
            discovery_bounds: DiscoveryBounds {
                minimum_interval_seconds: NonZeroU32::MIN,
                max_recurring_items: 4,
                max_backfill_admissions: 0,
                max_recent_selection: 0,
            },
        };
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(guard.root().join("state.sqlite3"))
                    .foreign_keys(true)
                    .pragma("trusted_schema", "OFF")
                    .connect()
                    .await
                    .unwrap();
                let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
                let library = local_library(scope.library).unwrap();
                let saved: DiscoveryProfileSnapshot =
                    revise(&mut tx, library, &name, 1, &input.clone().into(), 3)
                        .await
                        .unwrap()
                        .try_into()
                        .unwrap();
                let explained = explain_on_connection(&mut tx, library, &name, 1, context)
                    .await
                    .unwrap();
                assert_eq!(explained.snapshot, saved);
                assert_eq!(explained.parallelism.value.get(), 3);
                assert_eq!(explained.policy.initial_backfill, InitialBackfill::Disabled);
                assert_eq!(
                    explained.origins.initial_backfill,
                    DiscoveryProfileValueSource::ProfileRevision(ProfileParent {
                        key: name.clone(),
                        revision: 1
                    })
                );
                assert!(StateAuthority::try_acquire(root.path()).is_err());
                tx.rollback().await.unwrap();
                c.close().await.unwrap();
            });
        drop(guard);
        assert_eq!(
            explain_discovery_profile(root.path(), scope.library, &name, 1, context),
            Err(ProfileStoreError::NotFound)
        );
        assert_eq!(
            revise_discovery_profile(root.path(), scope.library, &name, 0, &input)
                .unwrap()
                .revision,
            1
        );
        assert!(!root.path().join("acquisition.key").exists());
    }
}
