//! Typed sparse profile revisions through the existing owned profile operations.

use super::{
    LibraryId, ProfileKey, ProfileOperation, ProfileOutcome, ProfileStoreError, local_library,
    sqlite,
};
use sqlx::{Connection, Sqlite, SqliteConnection, Transaction};
use std::{
    fmt,
    num::{NonZeroU16, NonZeroU64},
};
use taviolo_core::policy::{
    ProfileError,
    profiles::{
        self, ParallelismOrigin, ParallelismRevision, ProfileResolutionError, ProfileRevisionRef,
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileParent {
    pub key: ProfileKey,
    pub revision: u64,
}

/// Desired preferences, never a current ceiling or effect permit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BehaviorProfileInput {
    pub parallelism: Option<NonZeroU16>,
    pub parent: Option<ProfileParent>,
}

/// Immutable stored payload; the new reader also projects legacy schema1 rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorProfileSnapshot {
    pub schema_version: u16,
    pub revision: u64,
    pub parallelism: Option<NonZeroU16>,
    pub parent: Option<ProfileParent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileResolutionContext {
    pub default_parallelism: u16,
    pub group_parallelism: Option<u16>,
    pub operation_parallelism: Option<u16>,
    pub operator_ceiling: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BehaviorProfileValueSource {
    Default,
    ProfileRevision(ProfileParent),
    GroupOverride,
    OperationOverride,
}

/// Copied observation after closure, not an execution snapshot or reservation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorProfileExplanation {
    pub snapshot: BehaviorProfileSnapshot,
    pub effective_parallelism: NonZeroU16,
    pub operator_ceiling: NonZeroU16,
    pub source: BehaviorProfileValueSource,
    /// Selected revision to root; at most16 exact references.
    pub lineage: Vec<ProfileParent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileInheritanceIssue {
    MissingRevision,
    Cycle,
    DepthExceeded,
    DuplicateRevision,
    PacketTooLarge,
}

/// Deliberately selected bounded metadata; Debug preserves ProfileKey redaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileInheritanceDiagnostic {
    pub issue: ProfileInheritanceIssue,
    pub path: Vec<ProfileParent>,
    pub next: Option<ProfileParent>,
}
impl fmt::Display for ProfileInheritanceDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.issue {
            ProfileInheritanceIssue::MissingRevision => {
                "local profile parent revision was not found"
            }
            ProfileInheritanceIssue::Cycle => "local profile inheritance contains a cycle",
            ProfileInheritanceIssue::DepthExceeded => {
                "local profile inheritance exceeds the depth limit"
            }
            ProfileInheritanceIssue::DuplicateRevision => {
                "local profile inheritance contains duplicate revisions"
            }
            ProfileInheritanceIssue::PacketTooLarge => {
                "local profile inheritance packet is too large"
            }
        })
    }
}

fn revision(value: u64) -> Result<i64, ProfileStoreError> {
    i64::try_from(value)
        .ok()
        .filter(|n| *n > 0)
        .ok_or(ProfileStoreError::InvalidRequest)
}

impl ProfileOperation {
    pub(in crate::persistence) fn revise_behavior(
        library: LibraryId,
        key: &ProfileKey,
        expected: u64,
        input: &BehaviorProfileInput,
    ) -> Result<Self, ProfileStoreError> {
        let library = local_library(library)?;
        let target = i64::try_from(expected)
            .ok()
            .and_then(|n| n.checked_add(1))
            .filter(|n| *n > 0)
            .ok_or(ProfileStoreError::InvalidRequest)?;
        if let Some(parent) = &input.parent {
            revision(parent.revision)?;
        }
        Ok(Self::ReviseBehavior {
            library,
            key: key.clone(),
            target,
            input: input.clone(),
        })
    }
    pub(in crate::persistence) fn explain_behavior(
        library: LibraryId,
        key: &ProfileKey,
        requested: u64,
        context: ProfileResolutionContext,
    ) -> Result<Self, ProfileStoreError> {
        let library = local_library(library)?;
        let revision = revision(requested)?;
        if context.operator_ceiling == 0 {
            return Err(ProfileStoreError::Policy(ProfileError::InvalidCeiling));
        }
        Ok(Self::ExplainBehavior {
            library,
            key: key.clone(),
            revision,
            context,
        })
    }
}

/// Appends/replays one immutable schema2 desired payload in the unified chain.
///
/// # Errors
/// Requires prepared current state and trusted local ownership. Exact parent
/// ancestry must resolve within the core bound; retries use identical contents.
pub fn revise_behavior_profile(
    root: &std::path::Path,
    library: LibraryId,
    key: &ProfileKey,
    expected: u64,
    input: &BehaviorProfileInput,
) -> Result<BehaviorProfileSnapshot, ProfileStoreError> {
    let operation = ProfileOperation::revise_behavior(library, key, expected, input)?;
    match sqlite::run_profile(root, operation)? {
        ProfileOutcome::BehaviorRevised(snapshot) => Ok(snapshot),
        _ => Err(ProfileStoreError::Integrity),
    }
}

/// Explains an exact legacy or sparse revision with freshly supplied layering.
/// No implicit latest revision, source IO, grant or job state is involved.
///
/// # Errors
/// Rejects missing/damaged records, unresolved ancestry and current policy.
pub fn explain_behavior_profile(
    root: &std::path::Path,
    library: LibraryId,
    key: &ProfileKey,
    requested: u64,
    context: ProfileResolutionContext,
) -> Result<BehaviorProfileExplanation, ProfileStoreError> {
    let operation = ProfileOperation::explain_behavior(library, key, requested, context)?;
    match sqlite::run_profile(root, operation)? {
        ProfileOutcome::BehaviorExplained(explanation) => Ok(explanation),
        _ => Err(ProfileStoreError::Integrity),
    }
}

pub(super) async fn schema(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    revision: i64,
) -> Result<Option<u16>, ProfileStoreError> {
    let raw:Option<i64>=sqlx::query_scalar("SELECT schema_version FROM profile_revision_headers WHERE library_id=? AND profile_key=? AND revision=?")
        .bind(library).bind(&key.0).bind(revision).fetch_optional(c).await?;
    raw.map(|n| match n {
        1 => Ok(1),
        2 => Ok(2),
        3 => Ok(3),
        _ => Err(ProfileStoreError::Integrity),
    })
    .transpose()
}

fn scalar(raw: i64) -> Result<NonZeroU16, ProfileStoreError> {
    u16::try_from(raw)
        .ok()
        .and_then(NonZeroU16::new)
        .ok_or(ProfileStoreError::Integrity)
}

async fn read(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
) -> Result<Option<BehaviorProfileSnapshot>, ProfileStoreError> {
    let Some(schema_version) = schema(c, library, key, requested).await? else {
        return Ok(None);
    };
    if schema_version == 3 {
        return Err(ProfileStoreError::UnsupportedSchema);
    }
    let (parallelism, parent) = if schema_version == 1 {
        let raw:Option<i64>=sqlx::query_scalar("SELECT parallelism FROM local_profile_revisions WHERE library_id=? AND profile_key=? AND revision=? AND schema_version=1")
            .bind(library).bind(&key.0).bind(requested).fetch_optional(c).await?;
        (
            Some(scalar(raw.ok_or(ProfileStoreError::Integrity)?)?),
            None,
        )
    } else {
        let raw:Option<(Option<i64>,Option<String>,Option<i64>)>=sqlx::query_as("SELECT parallelism,CASE WHEN length(CAST(parent_key AS BLOB)) BETWEEN 1 AND 64 THEN parent_key END,parent_revision FROM profile_revisions_v2 WHERE library_id=? AND profile_key=? AND revision=? AND schema_version=2")
            .bind(library).bind(&key.0).bind(requested).fetch_optional(c).await?;
        let (value, parent_key, parent_revision) = raw.ok_or(ProfileStoreError::Integrity)?;
        let parent = match (parent_key, parent_revision) {
            (None, None) => None,
            (Some(key), Some(revision)) if revision > 0 => Some(ProfileParent {
                key: ProfileKey::parse(&key).map_err(|_| ProfileStoreError::Integrity)?,
                revision: revision as u64,
            }),
            _ => return Err(ProfileStoreError::Integrity),
        };
        (value.map(scalar).transpose()?, parent)
    };
    Ok(Some(BehaviorProfileSnapshot {
        schema_version,
        revision: requested as u64,
        parallelism,
        parent,
    }))
}

struct Loaded {
    key: ProfileKey,
    snapshot: BehaviorProfileSnapshot,
}

async fn ancestry(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    snapshot: BehaviorProfileSnapshot,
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
        let Some(snapshot) = read(c, library, &parent.key, revision(parent.revision)?).await?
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

fn core_reference(parent: &ProfileParent) -> ProfileRevisionRef<&str> {
    ProfileRevisionRef {
        profile: &parent.key.0,
        revision: NonZeroU64::new(parent.revision).expect("validated profile revision"),
    }
}
fn owned_reference(reference: ProfileRevisionRef<&str>) -> ProfileParent {
    ProfileParent {
        key: ProfileKey(reference.profile.to_owned()),
        revision: reference.revision.get(),
    }
}
fn resolution_error(error: ProfileResolutionError<&str>) -> ProfileStoreError {
    use ProfileInheritanceIssue as Issue;
    let (issue, path, next) = match error {
        ProfileResolutionError::Policy(error) => return ProfileStoreError::Policy(error),
        ProfileResolutionError::MissingRevision { path, .. } => {
            (Issue::MissingRevision, path, None)
        }
        ProfileResolutionError::Cycle { path } => (Issue::Cycle, path, None),
        ProfileResolutionError::DepthExceeded { path, next } => {
            (Issue::DepthExceeded, path, Some(next))
        }
        ProfileResolutionError::DuplicateRevision(reference) => {
            (Issue::DuplicateRevision, vec![reference], None)
        }
        ProfileResolutionError::PacketTooLarge => (Issue::PacketTooLarge, Vec::new(), None),
    };
    ProfileStoreError::Inheritance(ProfileInheritanceDiagnostic {
        issue,
        path: path.into_iter().map(owned_reference).collect(),
        next: next.map(owned_reference),
    })
}

fn explain(
    loaded: &[Loaded],
    context: ProfileResolutionContext,
) -> Result<BehaviorProfileExplanation, ProfileStoreError> {
    let selected = loaded.first().ok_or(ProfileStoreError::Integrity)?;
    let revisions: Vec<_> = loaded
        .iter()
        .map(|node| ParallelismRevision {
            reference: ProfileRevisionRef {
                profile: node.key.0.as_str(),
                revision: NonZeroU64::new(node.snapshot.revision)
                    .expect("validated profile revision"),
            },
            parent: node.snapshot.parent.as_ref().map(core_reference),
            parallelism: node.snapshot.parallelism,
        })
        .collect();
    let result = profiles::resolve_profile_parallelism(
        context.default_parallelism,
        &revisions,
        Some(revisions[0].reference),
        context.group_parallelism,
        context.operation_parallelism,
        context.operator_ceiling,
    )
    .map_err(resolution_error)?;
    let source = match result.origin {
        ParallelismOrigin::Default => BehaviorProfileValueSource::Default,
        ParallelismOrigin::Profile(reference) => {
            BehaviorProfileValueSource::ProfileRevision(owned_reference(reference))
        }
        ParallelismOrigin::GroupOverride => BehaviorProfileValueSource::GroupOverride,
        ParallelismOrigin::OperationOverride => BehaviorProfileValueSource::OperationOverride,
    };
    Ok(BehaviorProfileExplanation {
        snapshot: selected.snapshot.clone(),
        effective_parallelism: result.value,
        operator_ceiling: result.ceiling,
        source,
        lineage: result.chain.into_iter().map(owned_reference).collect(),
    })
}

async fn finish<T>(
    transaction: Transaction<'_, Sqlite>,
    outcome: Result<T, ProfileStoreError>,
) -> Result<T, ProfileStoreError> {
    match outcome {
        Ok(value) => {
            transaction
                .commit()
                .await
                .map_err(|_| ProfileStoreError::OutcomeUnknown)?;
            Ok(value)
        }
        Err(error) => {
            transaction
                .rollback()
                .await
                .map_err(|_| ProfileStoreError::OutcomeUnknown)?;
            Err(error)
        }
    }
}

pub(super) async fn explain_owned(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    requested: i64,
    context: ProfileResolutionContext,
) -> Result<BehaviorProfileExplanation, ProfileStoreError> {
    let mut transaction = c.begin().await?;
    let outcome = async {
        let snapshot = read(&mut transaction, library, key, requested)
            .await?
            .ok_or(ProfileStoreError::NotFound)?;
        let loaded = ancestry(&mut transaction, library, key, snapshot).await?;
        explain(&loaded, context)
    }
    .await;
    finish(transaction, outcome).await
}

pub(super) async fn revise_owned(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    target: i64,
    input: &BehaviorProfileInput,
) -> Result<BehaviorProfileSnapshot, ProfileStoreError> {
    let mut transaction = c.begin_with("BEGIN IMMEDIATE").await?;
    let outcome = revise(&mut transaction, library, key, target, input).await;
    finish(transaction, outcome).await
}

async fn revise(
    c: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    target: i64,
    input: &BehaviorProfileInput,
) -> Result<BehaviorProfileSnapshot, ProfileStoreError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM authority_libraries WHERE id=?)")
            .bind(library)
            .fetch_one(&mut *c)
            .await?;
    if !exists {
        return Err(ProfileStoreError::NotFound);
    }
    if let Some(snapshot) = read(c, library, key, target).await? {
        return if snapshot.schema_version == 2
            && snapshot.parallelism == input.parallelism
            && snapshot.parent == input.parent
        {
            Ok(snapshot)
        } else {
            Err(ProfileStoreError::Conflict)
        };
    }
    let head:Option<(i64,i64)>=sqlx::query_as("SELECT revision,schema_version FROM profile_revision_headers WHERE library_id=? AND profile_key=? ORDER BY revision DESC LIMIT 1")
        .bind(library).bind(&key.0).fetch_optional(&mut *c).await?;
    if head.map_or(0, |head| head.0) != target - 1 {
        return Err(ProfileStoreError::Conflict);
    }
    if head.is_some_and(|head| head.1 > 2) {
        return Err(ProfileStoreError::UnsupportedSchema);
    }
    let snapshot = BehaviorProfileSnapshot {
        schema_version: 2,
        revision: target as u64,
        parallelism: input.parallelism,
        parent: input.parent.clone(),
    };
    let loaded = ancestry(c, library, key, snapshot.clone()).await?;
    explain(
        &loaded,
        ProfileResolutionContext {
            default_parallelism: 1,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: u16::MAX,
        },
    )?;
    let inserted = sqlx::query("INSERT INTO profile_revisions_v2(library_id,profile_key,revision,parallelism,parent_key,parent_revision) VALUES(?,?,?,?,?,?)")
        .bind(library).bind(&key.0).bind(target).bind(input.parallelism.map(|p|i64::from(p.get())))
        .bind(input.parent.as_ref().map(|p|p.key.0.as_str())).bind(input.parent.as_ref().map(|p|p.revision as i64))
        .execute(&mut *c).await?;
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
