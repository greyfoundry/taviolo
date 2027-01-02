//! Draft calendar-capable preference observations. These response models carry
//! desired/current configuration, not commands, adopted rules or effect permission.
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub use super::discovery_profiles::{
    DiscoveryBackfill, DiscoveryBoundsObservation, DiscoveryCatchUp, DiscoveryOrder,
    DiscoveryOriginsObservation, DiscoveryParallelismObservation, DiscoveryParallelismOrigin,
    DiscoveryProfileLineageEntry, DiscoveryValueOrigin,
};

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CalendarDateObservation {
    #[schema(minimum = 1970, maximum = 9999)]
    pub year: u16,
    #[schema(minimum = 1, maximum = 12)]
    pub month: u8,
    #[schema(minimum = 1, maximum = 31)]
    pub day: u8,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CalendarTimeObservation {
    #[schema(maximum = 23)]
    pub hour: u8,
    #[schema(maximum = 59)]
    pub minute: u8,
    #[schema(maximum = 59)]
    pub second: u8,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CalendarMonthOverflowObservation {
    Skip,
    LastDay,
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CalendarGapObservation {
    Skip,
    ShiftForward,
    Reject,
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CalendarFoldObservation {
    Earlier,
    Later,
    Both,
    Reject,
    #[serde(other)]
    Unknown,
}
/// Civil recurrence; no conversion to elapsed interval seconds is implied.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CalendarCadenceObservation {
    Daily {
        #[schema(minimum = 1)]
        every: u16,
    },
    Weekly {
        #[schema(minimum = 1)]
        every: u16,
        /// Monday is bit 0, Sunday bit 6; a known recurrence selects a day.
        #[schema(minimum = 1, maximum = 127)]
        days: u8,
    },
    Monthly {
        #[schema(minimum = 1)]
        every: u16,
        #[schema(minimum = 1, maximum = 31)]
        day: u8,
        missing: CalendarMonthOverflowObservation,
    },
    #[serde(other)]
    Unknown,
}
/// Public zone reference and immutable rule fingerprint only. This contains no
/// TZif bytes or adopted schedule, and grants no current execution permission.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CalendarDefinitionObservation {
    pub anchor: CalendarDateObservation,
    pub time: CalendarTimeObservation,
    pub cadence: CalendarCadenceObservation,
    pub zone: String,
    #[schema(min_items = 32, max_items = 32)]
    pub fingerprint: [u8; 32],
    pub catch_up: DiscoveryCatchUp,
    pub gap: CalendarGapObservation,
    pub fold: CalendarFoldObservation,
}
/// Replaces the complete cadence. Interval and calendar fields never combine.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiscoveryPreferenceCadenceObservation {
    Interval {
        #[schema(minimum = 1)]
        interval_seconds: u32,
        catch_up: DiscoveryCatchUp,
    },
    Calendar {
        definition: CalendarDefinitionObservation,
    },
    #[serde(other)]
    Unknown,
}
/// Required nullable members preserve explicit inheritance in a response.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryPreferencePatchObservation {
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub cadence: Option<DiscoveryPreferenceCadenceObservation>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub recurring_item_limit: Option<u32>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub initial_backfill: Option<DiscoveryBackfill>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub order: Option<DiscoveryOrder>,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryPreferencePolicyObservation {
    pub cadence: DiscoveryPreferenceCadenceObservation,
    pub recurring_item_limit: u32,
    pub initial_backfill: DiscoveryBackfill,
    pub order: DiscoveryOrder,
}
/// Fresh conditions observed for this call; neither desired intent nor a permit.
/// The interval floor applies only to intervals. The four discovery limits stay
/// independent; none expresses provider scan/history completeness.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryPreferenceBoundsObservation {
    pub calendar_allowed: bool,
    pub discovery: DiscoveryBoundsObservation,
}
/// Selected immutable payload kind is independent of the draft API major.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryPreferenceProfileSnapshotObservation {
    pub schema_version: u16,
    /// Exact local 64-bit revision, represented without floating-point loss.
    pub revision: String,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub parallelism: Option<u16>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true, maximum = 15)]
    pub parent_lineage_index: Option<u16>,
    pub discovery: DiscoveryPreferencePatchObservation,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryPreferenceProfileExplanationObservation {
    pub api_major: u16,
    pub snapshot: DiscoveryPreferenceProfileSnapshotObservation,
    pub parallelism: DiscoveryParallelismObservation,
    pub policy: DiscoveryPreferencePolicyObservation,
    pub bounds: DiscoveryPreferenceBoundsObservation,
    pub origins: DiscoveryOriginsObservation,
    /// Selected-to-root exact references, with private keys omitted. Positions
    /// apply only to this response, including when revision numbers are equal.
    #[schema(min_items = 1, max_items = 16)]
    pub lineage: Vec<DiscoveryProfileLineageEntry>,
}

fn required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "Taviolo draft calendar-capable preference observation components",
        description = "Read-only desired/current configuration, not commands, adopted rules or execution permission. No endpoints or complete stable API guarantee."
    ),
    components(schemas(
        CalendarDateObservation,
        CalendarTimeObservation,
        CalendarMonthOverflowObservation,
        CalendarGapObservation,
        CalendarFoldObservation,
        CalendarCadenceObservation,
        CalendarDefinitionObservation,
        DiscoveryPreferenceCadenceObservation,
        DiscoveryPreferencePatchObservation,
        DiscoveryPreferencePolicyObservation,
        DiscoveryPreferenceBoundsObservation,
        DiscoveryPreferenceProfileSnapshotObservation,
        DiscoveryPreferenceProfileExplanationObservation,
        DiscoveryBackfill,
        DiscoveryBoundsObservation,
        DiscoveryCatchUp,
        DiscoveryOrder,
        DiscoveryOriginsObservation,
        DiscoveryParallelismObservation,
        DiscoveryParallelismOrigin,
        DiscoveryProfileLineageEntry,
        DiscoveryValueOrigin
    ))
)]
struct DiscoveryPreferenceComponents;

/// Separate draft response components; existing default, browser and interval
/// documents stay unchanged. Representation checks do not validate civil-time
/// semantics, current operator bounds, caller authority or execution capability.
#[must_use]
pub fn components_schema() -> utoipa::openapi::OpenApi {
    let mut schema = <DiscoveryPreferenceComponents as utoipa::OpenApi>::openapi();
    schema.info.license = None;
    schema
}
