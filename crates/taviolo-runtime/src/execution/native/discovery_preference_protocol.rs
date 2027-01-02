//! Read-only calendar-capable profile observations through the established owner.
use super::discovery_profile_protocol::{self as shared, NativeDiscoveryProfileExplanationError};
use crate::{
    configuration::BootstrapConfig,
    persistence::local_profiles::{
        self, DiscoveryPreferenceProfileContext, DiscoveryPreferenceProfileExplanation, LibraryId,
        ProfileKey, ProfileResolutionContext,
    },
};
use std::num::NonZeroU16;
use taviolo_api::v1::discovery_preferences as wire;
use taviolo_core::{
    policy::discovery::{
        DiscoveryCadencePreference, DiscoveryPreferenceBounds, DiscoveryPreferencePatch,
        DiscoveryPreferencePolicy,
    },
    subscriptions::{calendars as civil, intervals::IntervalCatchUp},
};

/// Complete trusted-native current context, without a caller-settable bootstrap
/// ceiling. Desired preferences and current conditions convey no effect permit.
#[derive(Clone, Debug)]
pub struct DiscoveryPreferenceExplanationContext {
    pub default_parallelism: NonZeroU16,
    pub group_parallelism: Option<NonZeroU16>,
    pub operation_parallelism: Option<NonZeroU16>,
    pub default_discovery: DiscoveryPreferencePolicy,
    pub group_discovery: DiscoveryPreferencePatch,
    pub subscription_discovery: DiscoveryPreferencePatch,
    pub operation_discovery: DiscoveryPreferencePatch,
    pub bounds: DiscoveryPreferenceBounds,
}
impl DiscoveryPreferenceExplanationContext {
    fn current_context(&self, config: &BootstrapConfig) -> DiscoveryPreferenceProfileContext {
        DiscoveryPreferenceProfileContext {
            parallelism: ProfileResolutionContext {
                default_parallelism: self.default_parallelism.get(),
                group_parallelism: self.group_parallelism.map(NonZeroU16::get),
                operation_parallelism: self.operation_parallelism.map(NonZeroU16::get),
                operator_ceiling: config.max_parallelism().get(),
            },
            default_discovery: self.default_discovery.clone(),
            group_discovery: self.group_discovery.clone(),
            subscription_discovery: self.subscription_discovery.clone(),
            operation_discovery: self.operation_discovery.clone(),
            discovery_bounds: self.bounds,
        }
    }
}

fn calendar(value: civil::CalendarDefinition) -> wire::CalendarDefinitionObservation {
    wire::CalendarDefinitionObservation {
        anchor: wire::CalendarDateObservation {
            year: value.anchor.year(),
            month: value.anchor.month(),
            day: value.anchor.day(),
        },
        time: wire::CalendarTimeObservation {
            hour: value.time.hour(),
            minute: value.time.minute(),
            second: value.time.second(),
        },
        cadence: match value.cadence {
            civil::CalendarCadence::Daily { every } => {
                wire::CalendarCadenceObservation::Daily { every: every.get() }
            }
            civil::CalendarCadence::Weekly { every, days } => {
                wire::CalendarCadenceObservation::Weekly {
                    every: every.get(),
                    days: days.bits(),
                }
            }
            civil::CalendarCadence::Monthly {
                every,
                day,
                missing,
            } => wire::CalendarCadenceObservation::Monthly {
                every: every.get(),
                day,
                missing: match missing {
                    civil::CalendarMonthOverflow::Skip => {
                        wire::CalendarMonthOverflowObservation::Skip
                    }
                    civil::CalendarMonthOverflow::LastDay => {
                        wire::CalendarMonthOverflowObservation::LastDay
                    }
                },
            },
        },
        zone: value.zone.name().to_owned(),
        fingerprint: *value.zone.fingerprint(),
        catch_up: match value.catch_up {
            civil::CalendarCatchUp::All => wire::DiscoveryCatchUp::All,
            civil::CalendarCatchUp::Latest => wire::DiscoveryCatchUp::Latest,
        },
        gap: match value.gap {
            civil::CalendarGap::Skip => wire::CalendarGapObservation::Skip,
            civil::CalendarGap::ShiftForward => wire::CalendarGapObservation::ShiftForward,
            civil::CalendarGap::Reject => wire::CalendarGapObservation::Reject,
        },
        fold: match value.fold {
            civil::CalendarFold::Earlier => wire::CalendarFoldObservation::Earlier,
            civil::CalendarFold::Later => wire::CalendarFoldObservation::Later,
            civil::CalendarFold::Both => wire::CalendarFoldObservation::Both,
            civil::CalendarFold::Reject => wire::CalendarFoldObservation::Reject,
        },
    }
}
fn cadence(value: DiscoveryCadencePreference) -> wire::DiscoveryPreferenceCadenceObservation {
    match value {
        DiscoveryCadencePreference::Interval(value) => {
            wire::DiscoveryPreferenceCadenceObservation::Interval {
                interval_seconds: value.interval_seconds.get(),
                catch_up: match value.catch_up {
                    IntervalCatchUp::All => wire::DiscoveryCatchUp::All,
                    IntervalCatchUp::Latest => wire::DiscoveryCatchUp::Latest,
                },
            }
        }
        DiscoveryCadencePreference::Calendar(value) => {
            wire::DiscoveryPreferenceCadenceObservation::Calendar {
                definition: calendar(value),
            }
        }
    }
}
fn patch(value: DiscoveryPreferencePatch) -> wire::DiscoveryPreferencePatchObservation {
    wire::DiscoveryPreferencePatchObservation {
        cadence: value.cadence.map(cadence),
        recurring_item_limit: value.recurring_item_limit.map(|n| n.get()),
        initial_backfill: value.initial_backfill.map(shared::backfill),
        order: value.order.map(shared::order),
    }
}
fn observation(
    value: DiscoveryPreferenceProfileExplanation,
) -> Result<
    wire::DiscoveryPreferenceProfileExplanationObservation,
    NativeDiscoveryProfileExplanationError,
> {
    if value.lineage.is_empty() || value.lineage.len() > 16 {
        return Err(NativeDiscoveryProfileExplanationError::Output);
    }
    let lineage = &value.lineage;
    Ok(wire::DiscoveryPreferenceProfileExplanationObservation {
        api_major: 1,
        snapshot: wire::DiscoveryPreferenceProfileSnapshotObservation {
            schema_version: value.snapshot.schema_version,
            revision: value.snapshot.revision.to_string(),
            parallelism: value.snapshot.parallelism.map(|n| n.get()),
            parent_lineage_index: value
                .snapshot
                .parent
                .as_ref()
                .map(|p| shared::position(p, lineage))
                .transpose()?,
            discovery: patch(value.snapshot.discovery),
        },
        parallelism: wire::DiscoveryParallelismObservation {
            value: value.parallelism.value.get(),
            ceiling: value.parallelism.ceiling.get(),
            source: shared::parallelism_origin(&value.parallelism.source, lineage)?,
        },
        policy: wire::DiscoveryPreferencePolicyObservation {
            cadence: cadence(value.policy.cadence),
            recurring_item_limit: value.policy.recurring_item_limit.get(),
            initial_backfill: shared::backfill(value.policy.initial_backfill),
            order: shared::order(value.policy.order),
        },
        bounds: wire::DiscoveryPreferenceBoundsObservation {
            calendar_allowed: value.bounds.calendar_allowed,
            discovery: wire::DiscoveryBoundsObservation {
                minimum_interval_seconds: value.bounds.discovery.minimum_interval_seconds.get(),
                max_recurring_items: value.bounds.discovery.max_recurring_items,
                max_backfill_admissions: value.bounds.discovery.max_backfill_admissions,
                max_recent_selection: value.bounds.discovery.max_recent_selection,
            },
        },
        origins: wire::DiscoveryOriginsObservation {
            cadence: shared::origin(&value.origins.cadence, lineage)?,
            recurring_item_limit: shared::origin(&value.origins.recurring_item_limit, lineage)?,
            initial_backfill: shared::origin(&value.origins.initial_backfill, lineage)?,
            order: shared::origin(&value.origins.order, lineage)?,
        },
        lineage: lineage
            .iter()
            .map(|r| wire::DiscoveryProfileLineageEntry {
                revision: r.revision.to_string(),
            })
            .collect(),
    })
}

/// Explains an exact desired profile through the existing acknowledged SDK and
/// serializes copied v1 metadata after owner closure. Config owns the parallelism
/// ceiling; caller context is explicit and fresh. Private profile keys and adopted
/// rule bytes are omitted. Response-local positions are not reusable identities.
///
/// This trusted-native observation grants no scheduling or execution authority.
/// # Errors
/// Preserves original profile errors and rejects unrepresentable output without
/// returning partial JSON or echoing caller context.
pub fn explain_discovery_preference_profile_json_v1(
    config: &BootstrapConfig,
    library: LibraryId,
    key: &ProfileKey,
    revision: u64,
    context: &DiscoveryPreferenceExplanationContext,
) -> Result<String, NativeDiscoveryProfileExplanationError> {
    let value = local_profiles::explain_discovery_preference_profile(
        config.state_root(),
        library,
        key,
        revision,
        context.current_context(config),
    )
    .map_err(NativeDiscoveryProfileExplanationError::Profile)?;
    serde_json::to_string(&observation(value)?)
        .map_err(|_| NativeDiscoveryProfileExplanationError::Output)
}
