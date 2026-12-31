//! Versioned queue response through the existing acknowledged native reader.
use super::{NativeContentError, inspect_http, list_http_jobs};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            AcquisitionId, AcquisitionQueueEntry, AcquisitionQueuePage, AcquisitionRecord,
        },
        local_authority::ProvisionedScope,
    },
};
use std::num::NonZeroU8;
use taviolo_api::v1::queue::{HttpJobObservation, HttpJobState, HttpQueueEntry, HttpQueuePage};
use taviolo_core::jobs::JobState;

/// Reads one bounded live page and serializes the draft v1 queue response.
/// The existing native reader checks current scope/grants and acknowledges
/// owner closure before this function returns any response to its caller.
/// The response contains no source URL/key, internal attempt identity or
/// principal inventory.
///
/// # Errors
/// Preserves native state/permission/closure errors; serialization failures use
/// the existing value-free output category. No partial response is returned.
pub fn list_http_jobs_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    after: Option<AcquisitionId>,
    limit: NonZeroU8,
) -> Result<String, NativeContentError> {
    let page = list_http_jobs(config, scope, after, limit)?;
    serde_json::to_string(&wire_page(page)).map_err(|_| NativeContentError::Output)
}

/// Reads one scoped job and serializes the draft v1 safe observation only after
/// the existing native reader acknowledges owner closure. A missing own record
/// remains `None`; no source material is opened and no state is changed.
///
/// # Errors
/// Preserves native permission/state/closure errors. Serialization returns the
/// fixed output category and never a partial response.
pub fn inspect_http_job_json_v1(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    job: AcquisitionId,
) -> Result<Option<String>, NativeContentError> {
    inspect_http(config, scope, job)?
        .map(|record| serde_json::to_string(&wire_observation(record)))
        .transpose()
        .map_err(|_| NativeContentError::Output)
}

pub(crate) fn wire_observation(record: AcquisitionRecord) -> HttpJobObservation {
    HttpJobObservation {
        api_major: 1,
        entry: wire_record(record),
    }
}

pub(crate) fn wire_page(page: AcquisitionQueuePage) -> HttpQueuePage {
    HttpQueuePage {
        api_major: 1,
        entries: page
            .entries
            .into_iter()
            .map(|entry| match entry {
                AcquisitionQueueEntry::Blocked(id) => HttpQueueEntry::Blocked {
                    id: id.get().to_string(),
                },
                AcquisitionQueueEntry::Record(record) => wire_record(record),
            })
            .collect(),
        next_after: page.next_after.map(|id| id.get().to_string()),
    }
}
fn wire_record(record: AcquisitionRecord) -> HttpQueueEntry {
    HttpQueueEntry::Job {
        id: record.id.get().to_string(),
        max_bytes: record.max_bytes.to_string(),
        attempts: record.snapshot.attempts,
        max_attempts: record.snapshot.max_attempts.get(),
        created_at_unix_seconds: record.created_at.to_string(),
        state: wire_state(record.snapshot.state),
    }
}
fn wire_state(state: JobState) -> HttpJobState {
    match state {
        JobState::Ready { not_before } => HttpJobState::Ready {
            not_before_unix_seconds: not_before.to_string(),
        },
        JobState::Running => HttpJobState::Running,
        JobState::Cancelling => HttpJobState::Cancelling,
        JobState::Reconciling { cancel_requested } => {
            HttpJobState::Reconciling { cancel_requested }
        }
        JobState::Completed => HttpJobState::Completed,
        JobState::Cancelled => HttpJobState::Cancelled,
        JobState::Failed => HttpJobState::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        credentials::PrincipalId,
        persistence::{acquisitions::AcquisitionRecord, local_profiles::LibraryId},
    };
    use serde_json::json;
    use std::num::{NonZeroU32, NonZeroU128};
    use taviolo_core::jobs::JobSnapshot;

    // Each literal phase/field catches an incorrect wire mapping or leaked internal identity.
    #[test]
    fn queue_wire_preserves_every_existing_lifecycle_and_large_values() {
        for (state, expected) in [
            (
                JobState::Ready {
                    not_before: i64::MAX,
                },
                json!({"state":"ready","not_before_unix_seconds":"9223372036854775807"}),
            ),
            (JobState::Running, json!({"state":"running"})),
            (JobState::Cancelling, json!({"state":"cancelling"})),
            (
                JobState::Reconciling {
                    cancel_requested: false,
                },
                json!({"state":"reconciling","cancel_requested":false}),
            ),
            (
                JobState::Reconciling {
                    cancel_requested: true,
                },
                json!({"state":"reconciling","cancel_requested":true}),
            ),
            (JobState::Completed, json!({"state":"completed"})),
            (JobState::Cancelled, json!({"state":"cancelled"})),
            (JobState::Failed, json!({"state":"failed"})),
        ] {
            let page = AcquisitionQueuePage {
                entries: vec![AcquisitionQueueEntry::Record(AcquisitionRecord {
                    id: AcquisitionId::from_u64(i64::MAX as u64).unwrap(),
                    principal: PrincipalId(23),
                    library: LibraryId(27),
                    max_bytes: u64::MAX,
                    snapshot: JobSnapshot {
                        id: NonZeroU128::MAX,
                        incarnation: NonZeroU128::MAX,
                        attempts: 2,
                        max_attempts: NonZeroU32::MAX,
                        state,
                    },
                    created_at: i64::MAX,
                })],
                next_after: None,
            };
            assert_eq!(
                serde_json::to_value(wire_page(page)).unwrap(),
                json!({
                    "api_major":1,"entries":[{"kind":"job","id":"9223372036854775807",
                    "max_bytes":"18446744073709551615","attempts":2,"max_attempts":4294967295u32,
                    "created_at_unix_seconds":"9223372036854775807","state":expected}],"next_after":null
                })
            );
        }
    }

    #[test]
    fn blocked_queue_entry_retains_its_exact_position_without_invented_job_metadata() {
        let id = AcquisitionId::from_u64(9007199254740993).unwrap();
        let page = AcquisitionQueuePage {
            entries: vec![AcquisitionQueueEntry::Blocked(id)],
            next_after: Some(id),
        };
        assert_eq!(
            serde_json::to_value(wire_page(page)).unwrap(),
            json!({
                "api_major":1,"entries":[{"kind":"blocked","id":"9007199254740993"}],
                "next_after":"9007199254740993"
            })
        );
    }
}
