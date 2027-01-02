//! Versioned configuration observations through the established profile owner.
use super::{DiscoveryProfileExplanationInput, explain_discovery_profile};
use crate::{
    configuration::BootstrapConfig,
    persistence::local_profiles::{
        BehaviorProfileValueSource, DiscoveryProfileExplanation, DiscoveryProfileValueSource,
        LibraryId, ProfileParent, ProfileStoreError,
    },
};
use std::fmt;
use taviolo_api::v1::discovery_profiles as wire;
use taviolo_core::{
    policy::discovery::{self, CandidateOrder, InitialBackfill},
    subscriptions::intervals::IntervalCatchUp,
};

/// Keeps original acknowledged profile errors distinct from output failures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeDiscoveryProfileExplanationError {
    Profile(ProfileStoreError),
    Output,
}
impl fmt::Display for NativeDiscoveryProfileExplanationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Profile(error) => error.fmt(f),
            Self::Output => f.write_str("native discovery profile output failed"),
        }
    }
}
impl std::error::Error for NativeDiscoveryProfileExplanationError {}

fn cadence(value: discovery::DiscoveryCadence) -> wire::DiscoveryCadence {
    wire::DiscoveryCadence {
        interval_seconds: value.interval_seconds.get(),
        catch_up: match value.catch_up {
            IntervalCatchUp::All => wire::DiscoveryCatchUp::All,
            IntervalCatchUp::Latest => wire::DiscoveryCatchUp::Latest,
        },
    }
}
pub(super) fn backfill(value: InitialBackfill) -> wire::DiscoveryBackfill {
    match value {
        InitialBackfill::Disabled => wire::DiscoveryBackfill::Disabled,
        InitialBackfill::AllDiscovered { admission_limit } => {
            wire::DiscoveryBackfill::AllDiscovered {
                admission_limit: admission_limit.get(),
            }
        }
        InitialBackfill::MostRecentObserved {
            selection_limit,
            admission_limit,
        } => wire::DiscoveryBackfill::MostRecentObserved {
            selection_limit: selection_limit.get(),
            admission_limit: admission_limit.get(),
        },
    }
}
pub(super) fn order(value: CandidateOrder) -> wire::DiscoveryOrder {
    match value {
        CandidateOrder::OldestObserved => wire::DiscoveryOrder::OldestObserved,
        CandidateOrder::NewestObserved => wire::DiscoveryOrder::NewestObserved,
    }
}
fn patch(value: discovery::DiscoveryPatch) -> wire::DiscoveryPatchObservation {
    wire::DiscoveryPatchObservation {
        cadence: value.cadence.map(cadence),
        recurring_item_limit: value.recurring_item_limit.map(|n| n.get()),
        initial_backfill: value.initial_backfill.map(backfill),
        order: value.order.map(order),
    }
}
pub(super) fn position(
    reference: &ProfileParent,
    lineage: &[ProfileParent],
) -> Result<u16, NativeDiscoveryProfileExplanationError> {
    lineage
        .iter()
        .position(|candidate| candidate == reference)
        .filter(|index| *index < 16)
        .and_then(|index| u16::try_from(index).ok())
        .ok_or(NativeDiscoveryProfileExplanationError::Output)
}
pub(super) fn parallelism_origin(
    value: &BehaviorProfileValueSource,
    lineage: &[ProfileParent],
) -> Result<wire::DiscoveryParallelismOrigin, NativeDiscoveryProfileExplanationError> {
    Ok(match value {
        BehaviorProfileValueSource::Default => wire::DiscoveryParallelismOrigin::Default,
        BehaviorProfileValueSource::ProfileRevision(reference) => {
            wire::DiscoveryParallelismOrigin::ProfileRevision {
                lineage_index: position(reference, lineage)?,
            }
        }
        BehaviorProfileValueSource::GroupOverride => {
            wire::DiscoveryParallelismOrigin::GroupOverride
        }
        BehaviorProfileValueSource::OperationOverride => {
            wire::DiscoveryParallelismOrigin::OperationOverride
        }
    })
}
pub(super) fn origin(
    value: &DiscoveryProfileValueSource,
    lineage: &[ProfileParent],
) -> Result<wire::DiscoveryValueOrigin, NativeDiscoveryProfileExplanationError> {
    Ok(match value {
        DiscoveryProfileValueSource::Default => wire::DiscoveryValueOrigin::Default,
        DiscoveryProfileValueSource::ProfileRevision(reference) => {
            wire::DiscoveryValueOrigin::ProfileRevision {
                lineage_index: position(reference, lineage)?,
            }
        }
        DiscoveryProfileValueSource::GroupOverride => wire::DiscoveryValueOrigin::GroupOverride,
        DiscoveryProfileValueSource::SubscriptionOverride => {
            wire::DiscoveryValueOrigin::SubscriptionOverride
        }
        DiscoveryProfileValueSource::OperationOverride => {
            wire::DiscoveryValueOrigin::OperationOverride
        }
    })
}
fn observation(
    value: DiscoveryProfileExplanation,
) -> Result<wire::DiscoveryProfileExplanationObservation, NativeDiscoveryProfileExplanationError> {
    if value.lineage.is_empty() || value.lineage.len() > 16 {
        return Err(NativeDiscoveryProfileExplanationError::Output);
    }
    let lineage = &value.lineage;
    Ok(wire::DiscoveryProfileExplanationObservation {
        api_major: 1,
        snapshot: wire::DiscoveryProfileSnapshotObservation {
            schema_version: value.snapshot.schema_version,
            revision: value.snapshot.revision.to_string(),
            parallelism: value.snapshot.parallelism.map(|n| n.get()),
            parent_lineage_index: value
                .snapshot
                .parent
                .as_ref()
                .map(|parent| position(parent, lineage))
                .transpose()?,
            discovery: patch(value.snapshot.discovery),
        },
        parallelism: wire::DiscoveryParallelismObservation {
            value: value.parallelism.value.get(),
            ceiling: value.parallelism.ceiling.get(),
            source: parallelism_origin(&value.parallelism.source, lineage)?,
        },
        policy: wire::DiscoveryPolicyObservation {
            cadence: cadence(value.policy.cadence),
            recurring_item_limit: value.policy.recurring_item_limit.get(),
            initial_backfill: backfill(value.policy.initial_backfill),
            order: order(value.policy.order),
        },
        bounds: wire::DiscoveryBoundsObservation {
            minimum_interval_seconds: value.bounds.minimum_interval_seconds.get(),
            max_recurring_items: value.bounds.max_recurring_items,
            max_backfill_admissions: value.bounds.max_backfill_admissions,
            max_recent_selection: value.bounds.max_recent_selection,
        },
        origins: wire::DiscoveryOriginsObservation {
            cadence: origin(&value.origins.cadence, lineage)?,
            recurring_item_limit: origin(&value.origins.recurring_item_limit, lineage)?,
            initial_backfill: origin(&value.origins.initial_backfill, lineage)?,
            order: origin(&value.origins.order, lineage)?,
        },
        lineage: lineage
            .iter()
            .map(|reference| wire::DiscoveryProfileLineageEntry {
                revision: reference.revision.to_string(),
            })
            .collect(),
    })
}

/// Explains an exact profile revision through the existing trusted-native SDK,
/// then serializes copied v1 metadata after acknowledged owner closure. Current
/// explicit context and bootstrap ceilings retain their existing meanings.
/// Private profile keys are omitted; response-local lineage positions preserve
/// distinct references even when their revision numbers are equal.
///
/// This opens no source key, creates no schedule/job and supplies no remote
/// authentication, effect permission or pinned future execution policy.
///
/// # Errors
/// Preserves original profile SDK error categories, including closure failures.
/// Unrepresentable output uses a fixed value-free category; no partial JSON is
/// returned on error. Existing profile worker/runtime lifecycle is unchanged.
pub fn explain_discovery_profile_json_v1(
    config: &BootstrapConfig,
    library: LibraryId,
    revision: u64,
    input: &DiscoveryProfileExplanationInput,
) -> Result<String, NativeDiscoveryProfileExplanationError> {
    let value = explain_discovery_profile(config, library, revision, input)
        .map_err(NativeDiscoveryProfileExplanationError::Profile)?;
    serde_json::to_string(&observation(value)?)
        .map_err(|_| NativeDiscoveryProfileExplanationError::Output)
}
