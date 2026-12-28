use super::{NativeContentError, owned, read_operator_document};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            IntervalCycleReceipt, IntervalPolicy, IntervalScheduleKey, IntervalSchedulePosition,
            IntervalScheduleRecord, IntervalScheduleRef, IntervalScheduleSaved,
        },
        local_authority::ProvisionedScope,
    },
};
use std::io::Read;

/// Exact private local schedule key, distinct from a stable source or alias.
#[derive(Debug)]
pub struct IntervalScheduleNameInput {
    key: IntervalScheduleKey,
}
impl IntervalScheduleNameInput {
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
            key: IntervalScheduleKey::parse(&document.key)
                .map_err(|_| NativeContentError::InvalidInput)?,
        })
    }
}
/// Saves/replays an exact anchored policy through the existing immutable SDK.
///
/// # Errors
/// Requires valid current scope/grants, exact revision rules and acknowledged close.
pub fn revise_interval_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    name: &IntervalScheduleNameInput,
    expected: u64,
    policy: IntervalPolicy,
) -> Result<IntervalScheduleSaved, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().revise_interval_schedule(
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
pub fn inspect_interval_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: IntervalScheduleRef,
) -> Result<Option<IntervalScheduleRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_interval_schedule(
                scope.principal,
                scope.library,
                true,
                reference,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Commits/replays at most one existing core-selected occurrence and empty cycle.
/// No due result creates no progress; no timer, source or transfer is started.
///
/// # Errors
/// Requires current scope/grants, exact reference/previous/cutoff and acknowledged close.
pub fn plan_next_interval_cycle(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    reference: IntervalScheduleRef,
    previous: Option<IntervalSchedulePosition>,
    observed_at: i64,
) -> Result<Option<IntervalCycleReceipt>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().plan_next_interval_cycle(
                scope.principal,
                scope.library,
                true,
                reference,
                previous,
                observed_at,
            ))
            .map_err(NativeContentError::Request)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interval_key_document_is_complete_strict_and_keeps_the_full_8192_byte_bound() {
        for bytes in [
            b"".as_slice(),
            b"\xff",
            br#"[]"#,
            br#"{}"#,
            br#"{"key":null}"#,
            br#"{"key":"one","key":"two"}"#,
            br#"{"key":"one","extra":0}"#,
            br#"{"key":"one"} {}"#,
        ] {
            assert_eq!(
                IntervalScheduleNameInput::from_reader(bytes).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
        let mut complete = br#"{"key":"one"}"#.to_vec();
        complete.resize(8192, b' ');
        IntervalScheduleNameInput::from_reader(complete.as_slice()).unwrap();
        complete.push(b' ');
        assert_eq!(
            IntervalScheduleNameInput::from_reader(complete.as_slice()).unwrap_err(),
            NativeContentError::InvalidInput
        );
    }
    #[test]
    fn interval_name_uses_exact_sdk_bounds_and_debug_omits_the_private_key() {
        for key in ["", " surrounding ", "é", "control\nkey"] {
            let document = serde_json::to_vec(&serde_json::json!({"key":key})).unwrap();
            assert_eq!(
                IntervalScheduleNameInput::from_reader(document.as_slice()).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
        let too_long = serde_json::to_vec(&serde_json::json!({"key":"x".repeat(65)})).unwrap();
        assert_eq!(
            IntervalScheduleNameInput::from_reader(too_long.as_slice()).unwrap_err(),
            NativeContentError::InvalidInput
        );
        let key = "p".repeat(64);
        let document = serde_json::to_vec(&serde_json::json!({"key":key})).unwrap();
        let parsed = IntervalScheduleNameInput::from_reader(document.as_slice()).unwrap();
        assert!(!format!("{parsed:?}").contains(&key));
    }
}
