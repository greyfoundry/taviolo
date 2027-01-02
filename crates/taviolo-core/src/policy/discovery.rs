//! Typed discovery preferences and bounded exact-revision resolution.
//! This observes configuration; it grants no effect, timer, cursor or reservation.

use super::profiles::{
    ProfileResolutionError, ProfileRevisionRef, SelectedProfileChain, selected_profile_chain,
};
use crate::subscriptions::intervals::IntervalCatchUp;
use std::{fmt, num::NonZeroU32};

/// Desired interval/catch-up, distinct from a per-interest anchor or occurrence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryCadence {
    pub interval_seconds: NonZeroU32,
    pub catch_up: IntervalCatchUp,
}
/// Initial-window intent, not permission to scan/admit or proof of completeness.
/// "Recent" here is durable observation order, never inferred publication time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitialBackfill {
    Disabled,
    AllDiscovered {
        admission_limit: NonZeroU32,
    },
    MostRecentObserved {
        selection_limit: NonZeroU32,
        admission_limit: NonZeroU32,
    },
}
/// Explicit pending-candidate order based on durable observations, not wall time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateOrder {
    OldestObserved,
    NewestObserved,
}
/// Complete caller-supplied preference; no implicit deployment defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryPolicyFor<Cadence> {
    pub cadence: Cadence,
    pub recurring_item_limit: NonZeroU32,
    pub initial_backfill: InitialBackfill,
    pub order: CandidateOrder,
}
/// Omission inherits. Some(Disabled) explicitly disables initial backfill intent.
/// A backfill choice is atomic; nested fields never mix across profile layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryPatchFor<Cadence> {
    pub cadence: Option<Cadence>,
    pub recurring_item_limit: Option<NonZeroU32>,
    pub initial_backfill: Option<InitialBackfill>,
    pub order: Option<CandidateOrder>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryRevisionFor<Id, Cadence> {
    pub reference: ProfileRevisionRef<Id>,
    pub parent: Option<ProfileRevisionRef<Id>>,
    pub patch: DiscoveryPatchFor<Cadence>,
}
/// Fresh caller-supplied operator bounds, never inherited from desired profiles.
/// Selection and admission have distinct ceilings; these are not total provider
/// scan/history quotas. Zero item ceilings refuse positive requests; disabled initial backfill is still
/// representable under a zero backfill ceiling. These are observations, not
/// reserved capacity or future authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryBounds {
    pub minimum_interval_seconds: NonZeroU32,
    pub max_recurring_items: u32,
    pub max_backfill_admissions: u32,
    pub max_recent_selection: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryOrigin<Id> {
    Default,
    Profile(ProfileRevisionRef<Id>),
    GroupOverride,
    SubscriptionOverride,
    OperationOverride,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryOrigins<Id> {
    pub cadence: DiscoveryOrigin<Id>,
    pub recurring_item_limit: DiscoveryOrigin<Id>,
    pub initial_backfill: DiscoveryOrigin<Id>,
    pub order: DiscoveryOrigin<Id>,
}
/// Bounded explainable configuration, not persisted execution/interest state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedDiscoveryPolicyFor<Id, Cadence> {
    pub policy: DiscoveryPolicyFor<Cadence>,
    pub bounds: DiscoveryBounds,
    pub origins: DiscoveryOrigins<Id>,
    pub chain: Vec<ProfileRevisionRef<Id>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryPolicyError {
    PollTooFrequent { requested: u32, minimum: u32 },
    RecurringLimitExceeded { requested: u32, maximum: u32 },
    BackfillAdmissionLimitExceeded { requested: u32, maximum: u32 },
    BackfillSelectionLimitExceeded { requested: u32, maximum: u32 },
}
impl fmt::Display for DiscoveryPolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PollTooFrequent { .. } => "discovery interval is below the current minimum",
            Self::RecurringLimitExceeded { .. } => {
                "recurring item limit exceeds the current ceiling"
            }
            Self::BackfillAdmissionLimitExceeded { .. } => {
                "initial backfill admission limit exceeds the current ceiling"
            }
            Self::BackfillSelectionLimitExceeded { .. } => {
                "initial backfill selection limit exceeds the current ceiling"
            }
        })
    }
}
impl std::error::Error for DiscoveryPolicyError {}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscoveryResolutionError<Id> {
    Ancestry(ProfileResolutionError<Id>),
    Bounds(DiscoveryPolicyError),
}
impl<Id> fmt::Display for DiscoveryResolutionError<Id> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ancestry(_) => f.write_str("discovery profile ancestry is inconsistent"),
            Self::Bounds(error) => fmt::Display::fmt(error, f),
        }
    }
}
impl<Id: fmt::Debug> std::error::Error for DiscoveryResolutionError<Id> {}

/// Complete interval policy; existing constructors retain their concrete cadence.
pub type DiscoveryPolicy = DiscoveryPolicyFor<DiscoveryCadence>;
/// Empty interval patches retain unannotated Default inference and Copy semantics.
pub type DiscoveryPatch = DiscoveryPatchFor<DiscoveryCadence>;
/// Exact interval-only named revision, with the existing identity semantics.
pub type DiscoveryRevision<Id> = DiscoveryRevisionFor<Id, DiscoveryCadence>;
/// Existing interval-only resolution observation.
pub type ResolvedDiscoveryPolicy<Id> = ResolvedDiscoveryPolicyFor<Id, DiscoveryCadence>;

fn resolve_field<Id: Copy, Cadence, Value>(
    default: Value,
    revisions: &[DiscoveryRevisionFor<Id, Cadence>],
    chain: &SelectedProfileChain<Id>,
    field: impl Fn(&DiscoveryPatchFor<Cadence>) -> Option<Value>,
    group: &DiscoveryPatchFor<Cadence>,
    subscription: &DiscoveryPatchFor<Cadence>,
    operation: &DiscoveryPatchFor<Cadence>,
) -> (Value, DiscoveryOrigin<Id>) {
    if let Some(value) = field(operation) {
        return (value, DiscoveryOrigin::OperationOverride);
    }
    if let Some(value) = field(subscription) {
        return (value, DiscoveryOrigin::SubscriptionOverride);
    }
    if let Some(value) = field(group) {
        return (value, DiscoveryOrigin::GroupOverride);
    }
    chain
        .indices
        .iter()
        .find_map(|&index| {
            field(&revisions[index].patch)
                .map(|value| (value, DiscoveryOrigin::Profile(revisions[index].reference)))
        })
        .unwrap_or((default, DiscoveryOrigin::Default))
}
fn validate_interval(
    cadence: DiscoveryCadence,
    bounds: DiscoveryBounds,
) -> Result<(), DiscoveryPolicyError> {
    if cadence.interval_seconds < bounds.minimum_interval_seconds {
        return Err(DiscoveryPolicyError::PollTooFrequent {
            requested: cadence.interval_seconds.get(),
            minimum: bounds.minimum_interval_seconds.get(),
        });
    }
    Ok(())
}
fn validate_budgets<Cadence>(
    policy: &DiscoveryPolicyFor<Cadence>,
    bounds: DiscoveryBounds,
) -> Result<(), DiscoveryPolicyError> {
    if policy.recurring_item_limit.get() > bounds.max_recurring_items {
        return Err(DiscoveryPolicyError::RecurringLimitExceeded {
            requested: policy.recurring_item_limit.get(),
            maximum: bounds.max_recurring_items,
        });
    }
    let (admission, selection) = match policy.initial_backfill {
        InitialBackfill::Disabled => return Ok(()),
        InitialBackfill::AllDiscovered { admission_limit } => (admission_limit, None),
        InitialBackfill::MostRecentObserved {
            selection_limit,
            admission_limit,
        } => (admission_limit, Some(selection_limit)),
    };
    if admission.get() > bounds.max_backfill_admissions {
        return Err(DiscoveryPolicyError::BackfillAdmissionLimitExceeded {
            requested: admission.get(),
            maximum: bounds.max_backfill_admissions,
        });
    }
    if let Some(selection) = selection
        && selection.get() > bounds.max_recent_selection
    {
        return Err(DiscoveryPolicyError::BackfillSelectionLimitExceeded {
            requested: selection.get(),
            maximum: bounds.max_recent_selection,
        });
    }
    Ok(())
}
/// Resolves each typed field through defaults, nearest exact named value, group,
/// subscription and operation replacement; then validates current operator bounds.
/// The complete selected chain is required even when explicit layers supply fields.
/// Identities must already be scoped/validated by the caller. No IO or effects.
///
/// # Errors
/// Rejects bounded ancestry failures and effective values outside current limits.
/// Values are never clamped; a permitted replacement can repair an earlier candidate.
pub fn resolve_discovery_policy<Id: Copy + Eq>(
    default: DiscoveryPolicy,
    revisions: &[DiscoveryRevision<Id>],
    selected: Option<ProfileRevisionRef<Id>>,
    group: DiscoveryPatch,
    subscription: DiscoveryPatch,
    operation: DiscoveryPatch,
    bounds: DiscoveryBounds,
) -> Result<ResolvedDiscoveryPolicy<Id>, DiscoveryResolutionError<Id>> {
    let resolved = resolve_fields(
        default,
        revisions,
        selected,
        group,
        subscription,
        operation,
        bounds,
    )?;
    validate_interval(resolved.policy.cadence, bounds).map_err(DiscoveryResolutionError::Bounds)?;
    validate_budgets(&resolved.policy, bounds).map_err(DiscoveryResolutionError::Bounds)?;
    Ok(resolved)
}

fn resolve_fields<Id: Copy + Eq, Cadence: Clone>(
    default: DiscoveryPolicyFor<Cadence>,
    revisions: &[DiscoveryRevisionFor<Id, Cadence>],
    selected: Option<ProfileRevisionRef<Id>>,
    group: DiscoveryPatchFor<Cadence>,
    subscription: DiscoveryPatchFor<Cadence>,
    operation: DiscoveryPatchFor<Cadence>,
    bounds: DiscoveryBounds,
) -> Result<ResolvedDiscoveryPolicyFor<Id, Cadence>, DiscoveryResolutionError<Id>> {
    let chain = selected_profile_chain(revisions, selected, |r| r.reference, |r| r.parent)
        .map_err(DiscoveryResolutionError::Ancestry)?;
    let (cadence, cadence_origin) = resolve_field(
        default.cadence,
        revisions,
        &chain,
        |p| p.cadence.clone(),
        &group,
        &subscription,
        &operation,
    );
    let (recurring_item_limit, recurring_origin) = resolve_field(
        default.recurring_item_limit,
        revisions,
        &chain,
        |p| p.recurring_item_limit,
        &group,
        &subscription,
        &operation,
    );
    let (initial_backfill, backfill_origin) = resolve_field(
        default.initial_backfill,
        revisions,
        &chain,
        |p| p.initial_backfill,
        &group,
        &subscription,
        &operation,
    );
    let (order, order_origin) = resolve_field(
        default.order,
        revisions,
        &chain,
        |p| p.order,
        &group,
        &subscription,
        &operation,
    );
    let policy = DiscoveryPolicyFor {
        cadence,
        recurring_item_limit,
        initial_backfill,
        order,
    };
    Ok(ResolvedDiscoveryPolicyFor {
        policy,
        bounds,
        origins: DiscoveryOrigins {
            cadence: cadence_origin,
            recurring_item_limit: recurring_origin,
            initial_backfill: backfill_origin,
            order: order_origin,
        },
        chain: chain.references,
    })
}

impl<Cadence> Default for DiscoveryPatchFor<Cadence> {
    fn default() -> Self {
        Self {
            cadence: None,
            recurring_item_limit: None,
            initial_backfill: None,
            order: None,
        }
    }
}

/// Complete desired cadence choice. Calendar fields replace as one value.
/// An adopted schedule, retained rule bytes and effect permission remain separate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscoveryCadencePreference {
    Interval(DiscoveryCadence),
    Calendar(crate::subscriptions::calendars::CalendarDefinition),
}

/// Complete interval/calendar preference, not an adopted schedule or permission.
pub type DiscoveryPreferencePolicy = DiscoveryPolicyFor<DiscoveryCadencePreference>;
/// Sparse interval/calendar preferences; omission inherits the complete cadence.
pub type DiscoveryPreferencePatch = DiscoveryPatchFor<DiscoveryCadencePreference>;
/// One exact named revision with an explicit interval/calendar cadence choice.
pub type DiscoveryPreferenceRevision<Id> = DiscoveryRevisionFor<Id, DiscoveryCadencePreference>;

/// Current caller-supplied operator conditions, never inherited preferences.
/// The interval floor applies to interval choices. Calendar support is explicit;
/// civil definitions are not approximated by a duration in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryPreferenceBounds {
    pub discovery: DiscoveryBounds,
    pub calendar_allowed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedDiscoveryPreferences<Id> {
    pub policy: DiscoveryPreferencePolicy,
    pub bounds: DiscoveryPreferenceBounds,
    pub origins: DiscoveryOrigins<Id>,
    pub chain: Vec<ProfileRevisionRef<Id>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscoveryPreferenceError<Id> {
    Discovery(DiscoveryResolutionError<Id>),
    CalendarDisabled,
    Calendar(crate::subscriptions::calendars::CalendarError),
}
impl<Id> fmt::Display for DiscoveryPreferenceError<Id> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Discovery(error) => fmt::Display::fmt(error, f),
            Self::CalendarDisabled => {
                f.write_str("calendar discovery is disabled by current conditions")
            }
            Self::Calendar(error) => fmt::Display::fmt(error, f),
        }
    }
}
impl<Id: fmt::Debug> std::error::Error for DiscoveryPreferenceError<Id> {}

/// Resolves an explicit interval/calendar preference without starting work.
/// # Errors
/// Rejects inconsistent exact ancestry, unsupported calendars and current limits.
pub fn resolve_discovery_preferences<Id: Copy + Eq>(
    default: DiscoveryPreferencePolicy,
    revisions: &[DiscoveryPreferenceRevision<Id>],
    selected: Option<ProfileRevisionRef<Id>>,
    group: DiscoveryPreferencePatch,
    subscription: DiscoveryPreferencePatch,
    operation: DiscoveryPreferencePatch,
    bounds: DiscoveryPreferenceBounds,
) -> Result<ResolvedDiscoveryPreferences<Id>, DiscoveryPreferenceError<Id>> {
    let resolved = resolve_fields(
        default,
        revisions,
        selected,
        group,
        subscription,
        operation,
        bounds.discovery,
    )
    .map_err(DiscoveryPreferenceError::Discovery)?;
    match &resolved.policy.cadence {
        DiscoveryCadencePreference::Interval(cadence) => {
            validate_interval(*cadence, bounds.discovery).map_err(|error| {
                DiscoveryPreferenceError::Discovery(DiscoveryResolutionError::Bounds(error))
            })?
        }
        DiscoveryCadencePreference::Calendar(definition) => {
            if !bounds.calendar_allowed {
                return Err(DiscoveryPreferenceError::CalendarDisabled);
            }
            definition
                .validate()
                .map_err(DiscoveryPreferenceError::Calendar)?;
        }
    }
    validate_budgets(&resolved.policy, bounds.discovery).map_err(|error| {
        DiscoveryPreferenceError::Discovery(DiscoveryResolutionError::Bounds(error))
    })?;
    Ok(ResolvedDiscoveryPreferences {
        policy: resolved.policy,
        bounds,
        origins: resolved.origins,
        chain: resolved.chain,
    })
}
