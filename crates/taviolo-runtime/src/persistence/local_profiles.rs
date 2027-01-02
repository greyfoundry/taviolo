//! Immutable local preferences, explained against a current operator ceiling.
//!
//! Callers already administer the trusted local root. A library ID is a local
//! storage handle, not authentication; an explanation is not an effect permit.

use super::{DatabaseError, sqlite};
use sqlx::{Connection, SqliteConnection};
use std::fmt;
use std::num::NonZeroU16;
use std::path::Path;
use taviolo_core::policy::{ProfileError, resolve_parallelism};
pub use taviolo_core::security::LibraryId;

mod behavior;
pub(in crate::persistence) mod preferences;
pub use preferences::{
    DiscoveryPreferenceProfileContext, DiscoveryPreferenceProfileExplanation,
    DiscoveryPreferenceProfileInput, DiscoveryPreferenceProfileSnapshot,
    explain_discovery_preference_profile, revise_discovery_preference_profile,
};
pub(in crate::persistence) mod discovery;
pub use behavior::{
    BehaviorProfileExplanation, BehaviorProfileInput, BehaviorProfileSnapshot,
    BehaviorProfileValueSource, ProfileInheritanceDiagnostic, ProfileInheritanceIssue,
    ProfileParent, ProfileResolutionContext, explain_behavior_profile, revise_behavior_profile,
};
pub use discovery::{
    DiscoveryParallelismExplanation, DiscoveryProfileContext, DiscoveryProfileExplanation,
    DiscoveryProfileInput, DiscoveryProfileOrigins, DiscoveryProfileSnapshot,
    DiscoveryProfileValueSource, explain_discovery_profile, revise_discovery_profile,
};

/// A case-sensitive local name, never a credential or executable expression.
#[derive(Clone, PartialEq, Eq)]
pub struct ProfileKey(String);

impl ProfileKey {
    pub(in crate::persistence) fn storage_name(&self) -> &str {
        &self.0
    }
    /// Accepts 1-64 ASCII letters, digits, `.`, `_` and `-` without normalization.
    ///
    /// # Errors
    ///
    /// Returns a value-free error without retaining invalid input.
    pub fn parse(value: &str) -> Result<Self, ProfileStoreError> {
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        {
            return Err(ProfileStoreError::InvalidProfileKey);
        }
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Debug for ProfileKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProfileKey([REDACTED])")
    }
}

/// Copied immutable schema-1 preferences, returned after acknowledged closure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileSnapshot {
    /// Exact positive revision within one library/key chain.
    pub revision: u64,
    /// Desired parallelism; storage does not guarantee current permission.
    pub parallelism: NonZeroU16,
}

/// Which value the current policy explanation selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileValueSource {
    /// The immutable stored preference was selected.
    StoredRevision,
    /// An explicit value replaced the stored preference.
    ExplicitOverride,
}

/// A policy observation, not authentication, a reservation or future permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileExplanation {
    /// Exact requested stored revision, even when an override was selected.
    pub snapshot: ProfileSnapshot,
    /// Selected value after validation against the supplied current ceiling.
    pub effective_parallelism: NonZeroU16,
    /// Whether the stored or explicit value was selected.
    pub source: ProfileValueSource,
    /// Current caller-supplied ceiling; never persisted in the snapshot.
    pub operator_ceiling: NonZeroU16,
}

/// Classified failures retaining no paths, profile names, SQL or raw sources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileStoreError {
    /// The key is outside the supported alphabet or byte bounds.
    InvalidProfileKey,
    /// A library or revision cannot be represented by local storage.
    InvalidRequest,
    /// The exact library or requested revision does not exist.
    NotFound,
    /// The target has different contents or the expected head is not current.
    Conflict,
    /// Desired or selected parallelism violates scalar policy.
    Policy(ProfileError),
    /// Resolved discovery preferences exceed fresh caller-supplied bounds.
    DiscoveryPolicy(taviolo_core::policy::discovery::DiscoveryPolicyError),
    /// This payload kind requires a compatible typed profile interface.
    UnsupportedSchema,
    /// Calendars are disabled by the current caller-supplied conditions.
    CalendarDisabled,
    /// A desired calendar civil definition is invalid; no rules were adopted.
    CalendarPolicy(taviolo_core::subscriptions::calendars::CalendarError),
    /// Bounded copied path information; Display omits all profile names.
    Inheritance(ProfileInheritanceDiagnostic),
    /// Exclusive root ownership could not be acquired.
    Ownership,
    /// The owner thread or async runtime could not be initialized.
    HostThread,
    /// Filesystem, connection or SQL execution failed.
    Storage,
    /// The database history or stored values are incompatible.
    Integrity,
    /// Commit or rollback was not confirmed; retry the same target and contents.
    OutcomeUnknown,
    /// Closure was unconfirmed; ownership remains until process exit.
    ShutdownUnconfirmed,
    /// The owner unwound; unconfirmed resources can retain ownership.
    WorkerPanicked,
}

impl fmt::Display for ProfileStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidProfileKey => "local profile key is invalid",
            Self::InvalidRequest => "local profile request is invalid",
            Self::NotFound => "local profile library or revision was not found",
            Self::Conflict => "local profile revision conflicts with stored history",
            Self::Policy(_) => "local profile parallelism policy failed",
            Self::DiscoveryPolicy(_) => "local profile discovery policy failed",
            Self::CalendarDisabled => "calendar discovery is disabled by current conditions",
            Self::CalendarPolicy(_) => "local profile calendar policy failed",
            Self::UnsupportedSchema => {
                "local profile schema requires a compatible profile operation"
            }
            Self::Inheritance(diagnostic) => return diagnostic.fmt(f),
            Self::Ownership => "local profile ownership failed",
            Self::HostThread => "local profile owner initialization failed",
            Self::Storage => "local profile storage failed",
            Self::Integrity => "local profile state is incompatible",
            Self::OutcomeUnknown => {
                "local profile outcome unknown; retry the same target and contents"
            }
            Self::ShutdownUnconfirmed => {
                "local profile shutdown unconfirmed; process restart required"
            }
            Self::WorkerPanicked => {
                "local profile worker panicked; process restart may be required"
            }
        })
    }
}

impl std::error::Error for ProfileStoreError {}

impl From<DatabaseError> for ProfileStoreError {
    fn from(error: DatabaseError) -> Self {
        match error {
            DatabaseError::Ownership(_) => Self::Ownership,
            DatabaseError::HostThread(_) => Self::HostThread,
            DatabaseError::Sqlite(_) => Self::Storage,
            DatabaseError::ShutdownUnconfirmed => Self::ShutdownUnconfirmed,
            DatabaseError::WorkerPanicked => Self::WorkerPanicked,
            DatabaseError::NativeMismatch
            | DatabaseError::ConfigurationMismatch
            | DatabaseError::ForeignDatabase
            | DatabaseError::Migration(_)
            | DatabaseError::Integrity => Self::Integrity,
        }
    }
}

impl From<sqlx::Error> for ProfileStoreError {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}

/// Appends exactly `expected_revision + 1`, or recovers its identical result.
///
/// Zero expects an absent chain. Retrying the same target and desired value
/// returns the original snapshot even after later edits. Different contents at
/// that target or a missing target with a stale/gapped head return Conflict.
/// Requires an existing, fully current database; never creates or migrates it.
///
/// # Errors
///
/// Impossible IDs, exhausted revisions and zero values fail before I/O.
/// After an uncertain commit, restart if required and retry the same tuple and
/// contents; never advance the expected revision to work around lost output.
pub fn revise_local_profile(
    root: &Path,
    library: LibraryId,
    key: &ProfileKey,
    expected_revision: u64,
    parallelism: u16,
) -> Result<ProfileSnapshot, ProfileStoreError> {
    let operation = ProfileOperation::revise(library, key, expected_revision, parallelism)?;
    match sqlite::run_profile(root, operation)? {
        ProfileOutcome::Revised(snapshot) => Ok(snapshot),
        _ => Err(ProfileStoreError::Integrity),
    }
}

/// Explains an exact stored revision against the currently supplied ceiling.
///
/// An explicit value replaces the stored preference; nothing silently clamps
/// it. Neither the ceiling nor override changes history. Requires current state
/// without initialization, migration, writes or implicit latest selection.
///
/// # Errors
///
/// Unknown exact selections return NotFound. Invalid scalar policy fails
/// closed. The copied result cannot authorize an external effect later.
pub fn explain_local_profile(
    root: &Path,
    library: LibraryId,
    key: &ProfileKey,
    revision: u64,
    explicit_parallelism: Option<u16>,
    operator_ceiling: u16,
) -> Result<ProfileExplanation, ProfileStoreError> {
    let operation = ProfileOperation::explain(
        library,
        key,
        revision,
        explicit_parallelism,
        operator_ceiling,
    )?;
    match sqlite::run_profile(root, operation)? {
        ProfileOutcome::Explained(explanation) => Ok(explanation),
        _ => Err(ProfileStoreError::Integrity),
    }
}

fn local_library(library: LibraryId) -> Result<i64, ProfileStoreError> {
    i64::try_from(library.0)
        .ok()
        .filter(|value| *value > 0)
        .ok_or(ProfileStoreError::InvalidRequest)
}

pub(super) enum ProfileOperation {
    Revise {
        library: i64,
        key: ProfileKey,
        target: i64,
        parallelism: NonZeroU16,
    },
    Explain {
        library: i64,
        key: ProfileKey,
        revision: i64,
        explicit_parallelism: Option<u16>,
        operator_ceiling: u16,
    },
    ReviseBehavior {
        library: i64,
        key: ProfileKey,
        target: i64,
        input: BehaviorProfileInput,
    },
    ExplainBehavior {
        library: i64,
        key: ProfileKey,
        revision: i64,
        context: ProfileResolutionContext,
    },
    ReviseDiscovery {
        library: i64,
        key: ProfileKey,
        target: i64,
        input: Box<DiscoveryProfileInput>,
    },
    RevisePreferences {
        library: i64,
        key: ProfileKey,
        target: i64,
        input: Box<DiscoveryPreferenceProfileInput>,
    },
    ExplainPreferences {
        library: i64,
        key: ProfileKey,
        revision: i64,
        context: Box<DiscoveryPreferenceProfileContext>,
    },
    ExplainDiscovery {
        library: i64,
        key: ProfileKey,
        revision: i64,
        context: Box<DiscoveryProfileContext>,
    },
}

pub(super) enum ProfileOutcome {
    Revised(ProfileSnapshot),
    Explained(ProfileExplanation),
    BehaviorRevised(BehaviorProfileSnapshot),
    BehaviorExplained(BehaviorProfileExplanation),
    PreferencesRevised(DiscoveryPreferenceProfileSnapshot),
    PreferencesExplained(Box<DiscoveryPreferenceProfileExplanation>),
    DiscoveryRevised(DiscoveryProfileSnapshot),
    DiscoveryExplained(Box<DiscoveryProfileExplanation>),
}

impl ProfileOperation {
    pub(super) fn revise(
        library: LibraryId,
        key: &ProfileKey,
        expected_revision: u64,
        parallelism: u16,
    ) -> Result<Self, ProfileStoreError> {
        let library = local_library(library)?;
        let target = i64::try_from(expected_revision)
            .ok()
            .and_then(|value| value.checked_add(1))
            .ok_or(ProfileStoreError::InvalidRequest)?;
        let parallelism =
            NonZeroU16::new(parallelism).ok_or(ProfileStoreError::Policy(ProfileError::Zero))?;
        Ok(Self::Revise {
            library,
            key: key.clone(),
            target,
            parallelism,
        })
    }

    pub(super) fn explain(
        library: LibraryId,
        key: &ProfileKey,
        revision: u64,
        explicit_parallelism: Option<u16>,
        operator_ceiling: u16,
    ) -> Result<Self, ProfileStoreError> {
        let library = local_library(library)?;
        let revision = i64::try_from(revision)
            .ok()
            .filter(|value| *value > 0)
            .ok_or(ProfileStoreError::InvalidRequest)?;
        // Read the stored preference too; this only rejects known scalar errors.
        resolve_parallelism(1, explicit_parallelism, operator_ceiling)
            .map_err(ProfileStoreError::Policy)?;
        Ok(Self::Explain {
            library,
            key: key.clone(),
            revision,
            explicit_parallelism,
            operator_ceiling,
        })
    }
}

async fn read(
    connection: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    revision: i64,
) -> Result<Option<ProfileSnapshot>, ProfileStoreError> {
    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT schema_version, parallelism FROM local_profile_revisions
         WHERE library_id = ? AND profile_key = ? AND revision = ?",
    )
    .bind(library)
    .bind(&key.0)
    .bind(revision)
    .fetch_optional(&mut *connection)
    .await?;
    let snapshot = row
        .map(|(schema, parallelism)| {
            if schema != 1 {
                return Err(ProfileStoreError::Integrity);
            }
            let parallelism = u16::try_from(parallelism)
                .ok()
                .and_then(NonZeroU16::new)
                .ok_or(ProfileStoreError::Integrity)?;
            Ok(ProfileSnapshot {
                revision: revision as u64,
                parallelism,
            })
        })
        .transpose()?;
    if snapshot.is_some() && behavior::schema(connection, library, key, revision).await? != Some(1)
    {
        return Err(ProfileStoreError::Integrity);
    }
    Ok(snapshot)
}

pub(super) async fn apply(
    connection: &mut SqliteConnection,
    operation: ProfileOperation,
) -> Result<ProfileOutcome, ProfileStoreError> {
    match operation {
        ProfileOperation::Explain {
            library,
            key,
            revision,
            explicit_parallelism,
            operator_ceiling,
        } => {
            let snapshot = match read(connection, library, &key, revision).await? {
                Some(snapshot) => snapshot,
                None => {
                    if matches!(
                        behavior::schema(connection, library, &key, revision).await?,
                        Some(2 | 3)
                    ) {
                        return Err(ProfileStoreError::UnsupportedSchema);
                    }
                    return Err(ProfileStoreError::NotFound);
                }
            };
            let effective_parallelism = resolve_parallelism(
                snapshot.parallelism.get(),
                explicit_parallelism,
                operator_ceiling,
            )
            .map_err(ProfileStoreError::Policy)?;
            Ok(ProfileOutcome::Explained(ProfileExplanation {
                snapshot,
                effective_parallelism,
                source: if explicit_parallelism.is_some() {
                    ProfileValueSource::ExplicitOverride
                } else {
                    ProfileValueSource::StoredRevision
                },
                operator_ceiling: NonZeroU16::new(operator_ceiling)
                    .ok_or(ProfileStoreError::Policy(ProfileError::InvalidCeiling))?,
            }))
        }
        ProfileOperation::Revise {
            library,
            key,
            target,
            parallelism,
        } => {
            let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
            let outcome = revise(&mut transaction, library, &key, target, parallelism).await;
            match outcome {
                Ok(snapshot) => {
                    transaction
                        .commit()
                        .await
                        .map_err(|_| ProfileStoreError::OutcomeUnknown)?;
                    Ok(ProfileOutcome::Revised(snapshot))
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
        ProfileOperation::ReviseBehavior {
            library,
            key,
            target,
            input,
        } => behavior::revise_owned(connection, library, &key, target, &input)
            .await
            .map(ProfileOutcome::BehaviorRevised),
        ProfileOperation::ExplainBehavior {
            library,
            key,
            revision,
            context,
        } => behavior::explain_owned(connection, library, &key, revision, context)
            .await
            .map(ProfileOutcome::BehaviorExplained),
        ProfileOperation::RevisePreferences {
            library,
            key,
            target,
            input,
        } => discovery::revise_preferences_owned(connection, library, &key, target, &input, 4)
            .await
            .map(ProfileOutcome::PreferencesRevised),
        ProfileOperation::ExplainPreferences {
            library,
            key,
            revision,
            context,
        } => preferences::explain_owned(connection, library, &key, revision, *context)
            .await
            .map(|e| ProfileOutcome::PreferencesExplained(Box::new(e))),
        ProfileOperation::ReviseDiscovery {
            library,
            key,
            target,
            input,
        } => discovery::revise_owned(connection, library, &key, target, &input)
            .await
            .map(ProfileOutcome::DiscoveryRevised),
        ProfileOperation::ExplainDiscovery {
            library,
            key,
            revision,
            context,
        } => discovery::explain_owned(connection, library, &key, revision, *context)
            .await
            .map(|e| ProfileOutcome::DiscoveryExplained(Box::new(e))),
    }
}

async fn revise(
    connection: &mut SqliteConnection,
    library: i64,
    key: &ProfileKey,
    target: i64,
    parallelism: NonZeroU16,
) -> Result<ProfileSnapshot, ProfileStoreError> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM authority_libraries WHERE id = ?)")
            .bind(library)
            .fetch_one(&mut *connection)
            .await?;
    if !exists {
        return Err(ProfileStoreError::NotFound);
    }
    // Recover the addressed immutable result before consulting a later head.
    if let Some(snapshot) = read(connection, library, key, target).await? {
        return if snapshot.parallelism == parallelism {
            Ok(snapshot)
        } else {
            Err(ProfileStoreError::Conflict)
        };
    }
    if behavior::schema(connection, library, key, target)
        .await?
        .is_some()
    {
        return Err(ProfileStoreError::Conflict);
    }
    let head: Option<(i64, i64)> = sqlx::query_as(
        "SELECT revision,schema_version FROM profile_revision_headers
         WHERE library_id = ? AND profile_key = ? ORDER BY revision DESC LIMIT 1",
    )
    .bind(library)
    .bind(&key.0)
    .fetch_optional(&mut *connection)
    .await?;
    if head.map_or(0, |head| head.0) != target - 1 {
        return Err(ProfileStoreError::Conflict);
    }
    if head.is_some_and(|head| head.1 != 1) {
        return Err(ProfileStoreError::UnsupportedSchema);
    }
    let inserted = sqlx::query(
        "INSERT INTO local_profile_revisions
         (library_id, profile_key, revision, schema_version, parallelism) VALUES (?, ?, ?, 1, ?)",
    )
    .bind(library)
    .bind(&key.0)
    .bind(target)
    .bind(i64::from(parallelism.get()))
    .execute(&mut *connection)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(ProfileStoreError::Integrity);
    }
    let stored = read(connection, library, key, target)
        .await?
        .ok_or(ProfileStoreError::Integrity)?;
    if stored.parallelism != parallelism {
        return Err(ProfileStoreError::Integrity);
    }
    Ok(stored)
}
