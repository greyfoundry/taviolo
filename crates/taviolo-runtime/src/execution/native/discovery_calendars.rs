use super::{NativeContentError, owned, read_operator_document};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            CalendarDecisionInput, CalendarDecisionReceipt, CalendarPolicy, CalendarScheduleKey,
            CalendarScheduleRecord, CalendarScheduleRef, CalendarScheduleSaved,
        },
        local_authority::ProvisionedScope,
    },
};
use std::io::Read;

/// Exact private local schedule key, distinct from a stable source or alias.
#[derive(Debug)]
pub struct CalendarScheduleNameInput {
    key: CalendarScheduleKey,
}
impl CalendarScheduleNameInput {
    /// Reads one strict key document bounded to 8192 raw bytes.
    ///
    /// # Errors
    /// Refuses IO/shape/bounds and invalid exact SDK keys without echoing values.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            key: String,
        }
        let document: Document = read_operator_document(reader)?;
        Ok(Self {
            key: CalendarScheduleKey::parse(&document.key)
                .map_err(|_| NativeContentError::InvalidInput)?,
        })
    }
}
/// Saves/replays an exact retained civil policy through the existing immutable SDK.
///
/// # Errors
/// Requires valid current scope/grants, exact revision rules and acknowledged close.
pub fn revise_calendar_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    name: &CalendarScheduleNameInput,
    expected: u64,
    policy: CalendarPolicy,
) -> Result<CalendarScheduleSaved, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().revise_calendar_schedule(
                scope.principal,
                scope.library,
                true,
                &name.key,
                expected,
                policy,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Reads an exact policy revision and its actual committed planning position.
///
/// # Errors
/// Requires current scope/grants, consistent metadata and acknowledged close.
pub fn inspect_calendar_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: CalendarScheduleRef,
) -> Result<Option<CalendarScheduleRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_calendar_schedule(
                scope.principal,
                scope.library,
                true,
                reference,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Commits/replays a bounded decision and at most one empty discovery cycle.
/// Empty decisions preserve search progress; no source or transfer is started.
/// # Errors
/// Requires current scope/grants, exact retry input and acknowledged owner closure.
pub fn plan_next_calendar_cycle(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    input: CalendarDecisionInput,
) -> Result<CalendarDecisionReceipt, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().plan_next_calendar_cycle(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request)
    })
}
