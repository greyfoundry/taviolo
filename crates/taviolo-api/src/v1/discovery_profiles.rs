//! Draft current discovery-profile explanations. These are response observations,
//! not desired-input commands, pinned execution policies or scheduling authority.
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryCatchUp {
    All,
    Latest,
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryOrder {
    OldestObserved,
    NewestObserved,
    #[serde(other)]
    Unknown,
}
/// An atomic initial-window preference; selection and admission are distinct.
/// Observation order does not establish publication time or scan completeness.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiscoveryBackfill {
    Disabled,
    AllDiscovered {
        admission_limit: u32,
    },
    MostRecentObserved {
        selection_limit: u32,
        admission_limit: u32,
    },
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryCadence {
    pub interval_seconds: u32,
    pub catch_up: DiscoveryCatchUp,
}
/// Complete effective preference observed against this call's current context.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryPolicyObservation {
    pub cadence: DiscoveryCadence,
    pub recurring_item_limit: u32,
    pub initial_backfill: DiscoveryBackfill,
    pub order: DiscoveryOrder,
}
/// Sparse desired fields. Explicit null inherits; backfill Disabled is distinct.
/// Optional members are required in responses so omission cannot invent intent.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryPatchObservation {
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub cadence: Option<DiscoveryCadence>,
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
pub struct DiscoveryBoundsObservation {
    pub minimum_interval_seconds: u32,
    pub max_recurring_items: u32,
    pub max_backfill_admissions: u32,
    pub max_recent_selection: u32,
}
/// Source of effective parallelism; discovery's subscription layer is separate.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiscoveryParallelismOrigin {
    Default,
    ProfileRevision {
        #[schema(maximum = 15)]
        lineage_index: u16,
    },
    GroupOverride,
    OperationOverride,
    #[serde(other)]
    Unknown,
}
/// A position refers only to this response's selected-to-root lineage. It is
/// neither a profile identity nor a reference suitable for a later command.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiscoveryValueOrigin {
    Default,
    ProfileRevision {
        #[schema(maximum = 15)]
        lineage_index: u16,
    },
    GroupOverride,
    SubscriptionOverride,
    OperationOverride,
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryOriginsObservation {
    pub cadence: DiscoveryValueOrigin,
    pub recurring_item_limit: DiscoveryValueOrigin,
    pub initial_backfill: DiscoveryValueOrigin,
    pub order: DiscoveryValueOrigin,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryParallelismObservation {
    pub value: u16,
    pub ceiling: u16,
    pub source: DiscoveryParallelismOrigin,
}
/// Desired payload at the explicitly selected immutable revision. The storage
/// payload schema version is independent of the draft wire API major.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryProfileSnapshotObservation {
    pub schema_version: u16,
    /// Decimal string retains the exact installation-local 64-bit revision.
    pub revision: String,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub parallelism: Option<u16>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true, maximum = 15)]
    pub parent_lineage_index: Option<u16>,
    pub discovery: DiscoveryPatchObservation,
}
/// One position in the bounded selected-to-root chain. Equal revision numbers
/// of different profiles remain separate positions; private keys are omitted.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryProfileLineageEntry {
    pub revision: String,
}
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DiscoveryProfileExplanationObservation {
    pub api_major: u16,
    pub snapshot: DiscoveryProfileSnapshotObservation,
    pub parallelism: DiscoveryParallelismObservation,
    pub policy: DiscoveryPolicyObservation,
    pub bounds: DiscoveryBoundsObservation,
    pub origins: DiscoveryOriginsObservation,
    /// At most16 exact references, selected revision first. These positions have
    /// no stable identity or cross-response/restore portability promise.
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
        title = "Taviolo draft discovery-profile explanation components",
        description = "Read-only current configuration observations, not commands or execution authority. No endpoints or complete stable API guarantee."
    ),
    components(schemas(
        DiscoveryCatchUp,
        DiscoveryOrder,
        DiscoveryBackfill,
        DiscoveryCadence,
        DiscoveryPolicyObservation,
        DiscoveryPatchObservation,
        DiscoveryBoundsObservation,
        DiscoveryParallelismOrigin,
        DiscoveryValueOrigin,
        DiscoveryOriginsObservation,
        DiscoveryParallelismObservation,
        DiscoveryProfileSnapshotObservation,
        DiscoveryProfileLineageEntry,
        DiscoveryProfileExplanationObservation
    ))
)]
struct DiscoveryProfileComponents;

/// Exports the separate draft explanation components without changing existing
/// default components or browser-service documents and without defining routes.
#[must_use]
pub fn components_schema() -> utoipa::openapi::OpenApi {
    let mut schema = <DiscoveryProfileComponents as utoipa::OpenApi>::openapi();
    schema.info.license = None;
    schema
}
