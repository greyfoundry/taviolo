//! One strict private discovery document grammar for native consumers.
use std::num::NonZeroU32;
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy, InitialBackfill,
    },
    subscriptions::intervals::IntervalCatchUp,
};

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Patch {
    cadence: Option<Cadence>,
    recurring_item_limit: Option<NonZeroU32>,
    initial_backfill: Option<Backfill>,
    order: Option<Order>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Cadence {
    interval_seconds: NonZeroU32,
    catch_up: CatchUp,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum CatchUp {
    All,
    Latest,
}
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Backfill {
    Disabled {},
    AllDiscovered {
        admission_limit: NonZeroU32,
    },
    MostRecentObserved {
        selection_limit: NonZeroU32,
        admission_limit: NonZeroU32,
    },
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Order {
    OldestObserved,
    NewestObserved,
}
impl Patch {
    pub(super) fn into_sdk(self) -> DiscoveryPatch {
        DiscoveryPatch {
            cadence: self.cadence.map(|c| DiscoveryCadence {
                interval_seconds: c.interval_seconds,
                catch_up: match c.catch_up {
                    CatchUp::All => IntervalCatchUp::All,
                    CatchUp::Latest => IntervalCatchUp::Latest,
                },
            }),
            recurring_item_limit: self.recurring_item_limit,
            initial_backfill: self.initial_backfill.map(|b| match b {
                Backfill::Disabled {} => InitialBackfill::Disabled,
                Backfill::AllDiscovered { admission_limit } => {
                    InitialBackfill::AllDiscovered { admission_limit }
                }
                Backfill::MostRecentObserved {
                    selection_limit,
                    admission_limit,
                } => InitialBackfill::MostRecentObserved {
                    selection_limit,
                    admission_limit,
                },
            }),
            order: self.order.map(|o| match o {
                Order::OldestObserved => CandidateOrder::OldestObserved,
                Order::NewestObserved => CandidateOrder::NewestObserved,
            }),
        }
    }
}

/// All defaults are explicit in an explanation document.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    cadence: Cadence,
    recurring_item_limit: NonZeroU32,
    initial_backfill: Backfill,
    order: Order,
}
impl Policy {
    pub(super) fn into_sdk(self) -> DiscoveryPolicy {
        DiscoveryPolicy {
            cadence: DiscoveryCadence {
                interval_seconds: self.cadence.interval_seconds,
                catch_up: match self.cadence.catch_up {
                    CatchUp::All => IntervalCatchUp::All,
                    CatchUp::Latest => IntervalCatchUp::Latest,
                },
            },
            recurring_item_limit: self.recurring_item_limit,
            initial_backfill: match self.initial_backfill {
                Backfill::Disabled {} => InitialBackfill::Disabled,
                Backfill::AllDiscovered { admission_limit } => {
                    InitialBackfill::AllDiscovered { admission_limit }
                }
                Backfill::MostRecentObserved {
                    selection_limit,
                    admission_limit,
                } => InitialBackfill::MostRecentObserved {
                    selection_limit,
                    admission_limit,
                },
            },
            order: match self.order {
                Order::OldestObserved => CandidateOrder::OldestObserved,
                Order::NewestObserved => CandidateOrder::NewestObserved,
            },
        }
    }
}
