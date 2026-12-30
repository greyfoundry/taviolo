//! Strict desired profiles and current explanations through the acknowledged SDK.
use super::{
    NativeContentError,
    discovery_preferences::{Patch, Policy},
};
use crate::{
    configuration::BootstrapConfig,
    persistence::local_profiles::{
        self, DiscoveryProfileContext, DiscoveryProfileExplanation, DiscoveryProfileInput,
        DiscoveryProfileSnapshot, LibraryId, ProfileKey, ProfileParent, ProfileResolutionContext,
        ProfileStoreError,
    },
};
use std::{
    io::Read,
    num::{NonZeroU16, NonZeroU32, NonZeroU64},
};
use taviolo_core::policy::discovery::{DiscoveryBounds, DiscoveryPatch, DiscoveryPolicy};

/// One exact local desired profile revision document; not effect permission.
#[derive(Debug)]
pub struct DiscoveryProfileDesiredInput {
    key: ProfileKey,
    desired: DiscoveryProfileInput,
}
impl DiscoveryProfileDesiredInput {
    /// Reads strict private JSON bounded to 8192 raw bytes, including whitespace.
    /// # Errors
    /// Refuses malformed/duplicate/unknown fields, invalid SDK keys and scalar ranges.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Parent {
            key: String,
            revision: NonZeroU64,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            key: String,
            parallelism: Option<NonZeroU16>,
            parent: Option<Parent>,
            #[serde(default)]
            discovery: Patch,
        }
        let doc: Document = super::read_operator_document(reader)?;
        let parent = doc
            .parent
            .map(|p| {
                if p.revision.get() > i64::MAX as u64 {
                    return Err(NativeContentError::InvalidInput);
                }
                Ok(ProfileParent {
                    key: ProfileKey::parse(&p.key).map_err(|_| NativeContentError::InvalidInput)?,
                    revision: p.revision.get(),
                })
            })
            .transpose()?;
        Ok(Self {
            key: ProfileKey::parse(&doc.key).map_err(|_| NativeContentError::InvalidInput)?,
            desired: DiscoveryProfileInput {
                parallelism: doc.parallelism,
                parent,
                discovery: doc.discovery.into_sdk(),
            },
        })
    }
}
/// Exact selection plus complete current caller preferences; no implicit defaults.
#[derive(Debug)]
pub struct DiscoveryProfileExplanationInput {
    key: ProfileKey,
    default_parallelism: NonZeroU16,
    group_parallelism: Option<NonZeroU16>,
    operation_parallelism: Option<NonZeroU16>,
    default_discovery: DiscoveryPolicy,
    group_discovery: DiscoveryPatch,
    subscription_discovery: DiscoveryPatch,
    operation_discovery: DiscoveryPatch,
    bounds: DiscoveryBounds,
}
impl DiscoveryProfileExplanationInput {
    /// Reads a complete default policy and explicit current bounds in one 8 KiB document.
    /// Optional patches inherit; a caller cannot replace the bootstrap ceiling.
    /// # Errors
    /// Refuses invalid/oversized input and missing required context without echoing it.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Bounds {
            minimum_interval_seconds: NonZeroU32,
            max_recurring_items: u32,
            max_backfill_admissions: u32,
            max_recent_selection: u32,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Context {
            default_parallelism: NonZeroU16,
            group_parallelism: Option<NonZeroU16>,
            operation_parallelism: Option<NonZeroU16>,
            default_discovery: Policy,
            #[serde(default)]
            group_discovery: Patch,
            #[serde(default)]
            subscription_discovery: Patch,
            #[serde(default)]
            operation_discovery: Patch,
            bounds: Bounds,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            key: String,
            context: Context,
        }
        let doc: Document = super::read_operator_document(reader)?;
        let c = doc.context;
        Ok(Self {
            key: ProfileKey::parse(&doc.key).map_err(|_| NativeContentError::InvalidInput)?,
            default_parallelism: c.default_parallelism,
            group_parallelism: c.group_parallelism,
            operation_parallelism: c.operation_parallelism,
            default_discovery: c.default_discovery.into_sdk(),
            group_discovery: c.group_discovery.into_sdk(),
            subscription_discovery: c.subscription_discovery.into_sdk(),
            operation_discovery: c.operation_discovery.into_sdk(),
            bounds: DiscoveryBounds {
                minimum_interval_seconds: c.bounds.minimum_interval_seconds,
                max_recurring_items: c.bounds.max_recurring_items,
                max_backfill_admissions: c.bounds.max_backfill_admissions,
                max_recent_selection: c.bounds.max_recent_selection,
            },
        })
    }
    fn current_context(&self, config: &BootstrapConfig) -> DiscoveryProfileContext {
        DiscoveryProfileContext {
            parallelism: ProfileResolutionContext {
                default_parallelism: self.default_parallelism.get(),
                group_parallelism: self.group_parallelism.map(NonZeroU16::get),
                operation_parallelism: self.operation_parallelism.map(NonZeroU16::get),
                operator_ceiling: config.max_parallelism().get(),
            },
            default_discovery: self.default_discovery,
            group_discovery: self.group_discovery,
            subscription_discovery: self.subscription_discovery,
            operation_discovery: self.operation_discovery,
            discovery_bounds: self.bounds,
        }
    }
}
/// Appends/replays one desired schema 3 revision through the existing acknowledged root SDK.
/// # Errors
/// Requires prepared current state, a library and exact bounded same-library ancestry.
/// After uncertain output retry the same target and complete body; desired is not a permit.
pub fn revise_discovery_profile(
    config: &BootstrapConfig,
    library: LibraryId,
    expected: u64,
    input: &DiscoveryProfileDesiredInput,
) -> Result<DiscoveryProfileSnapshot, ProfileStoreError> {
    local_profiles::revise_discovery_profile(
        config.state_root(),
        library,
        &input.key,
        expected,
        &input.desired,
    )
}
/// Explains an exact supported revision against explicit current context and bootstrap ceiling.
/// # Errors
/// Refuses unusable preferences without clamping. The established SDK acknowledges closure.
/// The copied result grants no source, job, timer, cursor or capacity authority.
pub fn explain_discovery_profile(
    config: &BootstrapConfig,
    library: LibraryId,
    revision: u64,
    input: &DiscoveryProfileExplanationInput,
) -> Result<DiscoveryProfileExplanation, ProfileStoreError> {
    local_profiles::explain_discovery_profile(
        config.state_root(),
        library,
        &input.key,
        revision,
        input.current_context(config),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use taviolo_core::policy::discovery::{CandidateOrder, InitialBackfill};
    const DESIRED: &str = r#"{"key":"private-profile","parallelism":null,"parent":{"key":"private-parent","revision":1},"discovery":{"cadence":{"interval_seconds":60,"catch_up":"latest"},"recurring_item_limit":4,"initial_backfill":{"kind":"most_recent_observed","selection_limit":8,"admission_limit":3},"order":"newest_observed"}}"#;
    const CONTEXT: &str = r#"{"key":"private-profile","context":{"default_parallelism":1,"default_discovery":{"cadence":{"interval_seconds":300,"catch_up":"all"},"recurring_item_limit":8,"initial_backfill":{"kind":"disabled"},"order":"oldest_observed"},"group_discovery":{"recurring_item_limit":6},"subscription_discovery":{"order":"oldest_observed"},"operation_discovery":{"cadence":{"interval_seconds":120,"catch_up":"all"}},"bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}}}"#;
    #[test]
    fn desired_profile_keeps_exact_parent_and_all_sparse_preferences_without_echoing_names() {
        let input = DiscoveryProfileDesiredInput::from_reader(DESIRED.as_bytes()).unwrap();
        assert_eq!(input.key, ProfileKey::parse("private-profile").unwrap());
        assert_eq!(input.desired.parallelism, None);
        assert_eq!(
            input.desired.parent,
            Some(ProfileParent {
                key: ProfileKey::parse("private-parent").unwrap(),
                revision: 1
            })
        );
        assert_eq!(
            input.desired.discovery.recurring_item_limit.unwrap().get(),
            4
        );
        assert_eq!(
            input.desired.discovery.initial_backfill,
            Some(InitialBackfill::MostRecentObserved {
                selection_limit: NonZeroU32::new(8).unwrap(),
                admission_limit: NonZeroU32::new(3).unwrap()
            })
        );
        assert_eq!(
            input.desired.discovery.order,
            Some(CandidateOrder::NewestObserved)
        );
        let debug = format!("{input:?}");
        assert!(!debug.contains("private-profile") && !debug.contains("private-parent"));
    }
    #[test]
    fn explanation_requires_complete_current_context_and_uses_only_the_bootstrap_ceiling() {
        let input = DiscoveryProfileExplanationInput::from_reader(CONTEXT.as_bytes()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operator.json");
        std::fs::write(&path, serde_json::to_vec(&serde_json::json!({"schema_version":1,"state_root":dir.path(),"max_parallelism":7})).unwrap()).unwrap();
        let cfg = BootstrapConfig::from_file(&path).unwrap();
        let context = input.current_context(&cfg);
        assert_eq!(context.parallelism.operator_ceiling, 7);
        assert_eq!(context.parallelism.default_parallelism, 1);
        assert_eq!(
            context.default_discovery.cadence.interval_seconds.get(),
            300
        );
        assert_eq!(
            context.group_discovery.recurring_item_limit.unwrap().get(),
            6
        );
        assert_eq!(
            context.subscription_discovery.order,
            Some(CandidateOrder::OldestObserved)
        );
        assert_eq!(
            context
                .operation_discovery
                .cadence
                .unwrap()
                .interval_seconds
                .get(),
            120
        );
        let mut zero: serde_json::Value = serde_json::from_str(CONTEXT).unwrap();
        zero["context"]["bounds"]["max_backfill_admissions"] = 0.into();
        zero["context"]["bounds"]["max_recent_selection"] = 0.into();
        let zero =
            DiscoveryProfileExplanationInput::from_reader(zero.to_string().as_bytes()).unwrap();
        assert_eq!(
            zero.current_context(&cfg)
                .discovery_bounds
                .max_backfill_admissions,
            0
        );
        assert!(!format!("{input:?}").contains("private-profile"));
    }
    #[test]
    fn desired_and_explanation_documents_share_the_raw_eight_kibibyte_bound() {
        for (body, explain) in [(DESIRED, false), (CONTEXT, true)] {
            let mut bytes = body.as_bytes().to_vec();
            bytes.resize(8192, b' ');
            if explain {
                DiscoveryProfileExplanationInput::from_reader(bytes.as_slice()).unwrap();
            } else {
                DiscoveryProfileDesiredInput::from_reader(bytes.as_slice()).unwrap();
            }
            bytes.push(b' ');
            let error = if explain {
                DiscoveryProfileExplanationInput::from_reader(bytes.as_slice()).unwrap_err()
            } else {
                DiscoveryProfileDesiredInput::from_reader(bytes.as_slice()).unwrap_err()
            };
            assert_eq!(error, NativeContentError::InvalidInput);
        }
    }
    #[test]
    fn duplicate_unknown_incomplete_and_invalid_values_are_refused_before_any_store_effect() {
        for body in [
            DESIRED.replace("\"parallelism\":null", "\"parallelism\":0"),
            DESIRED.replace("\"revision\":1", "\"revision\":0"),
            DESIRED.replace("\"revision\":1", "\"revision\":9223372036854775808"),
            DESIRED.replace("\"private-parent\"", "\"bad parent\""),
            DESIRED.replace(
                "\"key\":\"private-profile\"",
                "\"key\":\"private-profile\",\"key\":\"duplicate\"",
            ),
            DESIRED.replace(
                "\"parallelism\":null",
                "\"parallelism\":null,\"enabled\":true",
            ),
        ] {
            assert_eq!(
                DiscoveryProfileDesiredInput::from_reader(body.as_bytes()).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
        for body in [
            "{\"key\":\"private-profile\"}".to_owned(),
            CONTEXT.replace("\"default_parallelism\":1", "\"default_parallelism\":0"),
            CONTEXT.replace(
                "\"default_parallelism\":1",
                "\"default_parallelism\":1,\"operator_ceiling\":999",
            ),
            CONTEXT.replace(
                "\"minimum_interval_seconds\":30",
                "\"minimum_interval_seconds\":0",
            ),
            CONTEXT.replace(
                "\"initial_backfill\":{\"kind\":\"disabled\"}",
                "\"initial_backfill\":{\"kind\":\"disabled\",\"admission_limit\":1}",
            ),
            CONTEXT.replace("\"default_discovery\":", "\"unknown_policy\":"),
        ] {
            assert_eq!(
                DiscoveryProfileExplanationInput::from_reader(body.as_bytes()).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
    }
}
