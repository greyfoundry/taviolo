//! Read-only queue response components. IDs and 64-bit scalars use decimal
//! strings so clients do not lose precision. These observations confer no
//! authority and define neither an HTTP route nor a stable API contract.
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One job observed under the caller's current scope. Absence and unavailable
/// state are transport errors, never fabricated job lifecycle states.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct HttpJobObservation {
    #[schema(maximum = 65535)]
    pub api_major: u16,
    pub entry: HttpQueueEntry,
}

/// One bounded live page; refresh visible entries to observe state changes.
/// Pagination is not a cross-request snapshot or a change-event stream.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct HttpQueuePage {
    #[schema(maximum = 65535)]
    pub api_major: u16,
    pub entries: Vec<HttpQueueEntry>,
    /// Last returned position only when another entry existed during this read.
    /// Null is the end observed now, not a promise that future jobs cannot arrive.
    #[serde(deserialize_with = "continuation")]
    #[schema(required = true)]
    pub next_after: Option<String>,
}

/// Safe metadata only. A blocked record occupies its position in the page;
/// it is not a successful, failed or empty job observation.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HttpQueueEntry {
    Job {
        /// Installation-local position, not an authenticated resource claim.
        id: String,
        /// Admission ceiling, not bytes transferred or a progress denominator.
        max_bytes: String,
        #[schema(maximum = 4294967295u32)]
        attempts: u32,
        #[schema(maximum = 4294967295u32)]
        max_attempts: u32,
        created_at_unix_seconds: String,
        state: HttpJobState,
    },
    Blocked {
        id: String,
    },
    /// An additive future kind; clients must not invent job semantics for it.
    #[serde(other)]
    Unknown,
}

/// Existing operation lifecycle, separate from physical worker/progress state.
/// There is no inferred paused state or permission to retry/cancel a job here.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HttpJobState {
    Ready {
        not_before_unix_seconds: String,
    },
    Running,
    Cancelling,
    Reconciling {
        cancel_requested: bool,
    },
    Completed,
    Cancelled,
    Failed,
    /// An additive future state, never treated as runnable or completed.
    #[serde(other)]
    Unknown,
}

// Explicitly require the field while allowing its observed-end null value.
fn continuation<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer)
}
