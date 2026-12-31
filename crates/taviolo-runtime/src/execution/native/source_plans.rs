//! Explicit schedule association and original occurrence planning; no source effects.
use super::{
    NativeContentError,
    discovery_preferences::{Patch, Policy},
    owned,
};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            DiscoverySourceAliasId, DiscoverySourceAliasRef, DiscoverySourceId, FeedRunAdapter,
            FeedSourceConfigurationRef, IntervalScheduleId, IntervalSchedulePosition,
            IntervalScheduleRef, Opds2RunAdapter, Opds2SourceConfigurationRef, Opds12RunAdapter,
            Opds12SourceConfigurationRef, RecurringFeedRunInput, RecurringFeedRunPlanned,
            RecurringFeedScheduleBinding, RecurringFeedScheduleBound, RecurringOpds2RunInput,
            RecurringOpds2RunPlanned, RecurringOpds2ScheduleBinding, RecurringOpds2ScheduleBound,
            RecurringOpds12RunInput, RecurringOpds12RunPlanned, RecurringOpds12ScheduleBinding,
            RecurringOpds12ScheduleBound,
        },
        local_authority::ProvisionedScope,
        local_profiles::ProfileResolutionContext,
        recurring_interests::{RecurringInterestContext, RecurringInterestId},
    },
};
use std::{
    io::Read,
    num::{NonZeroI64, NonZeroU16, NonZeroU32, NonZeroU64},
};
use taviolo_core::policy::discovery::{DiscoveryBounds, DiscoveryPatch, DiscoveryPolicy};
/// Explicit immutable adoption kind; a retry cannot reinterpret an existing occurrence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceRunMode {
    Observe,
    PendingDrain,
}
#[derive(Debug)]
struct Preferences {
    default_parallelism: NonZeroU16,
    group_parallelism: Option<NonZeroU16>,
    operation_parallelism: Option<NonZeroU16>,
    default_discovery: DiscoveryPolicy,
    group_discovery: DiscoveryPatch,
    operation_discovery: DiscoveryPatch,
    bounds: DiscoveryBounds,
}
/// One complete original planning recipe. No address, request, lease or worker is created.
#[derive(Debug)]
pub struct SourceRunPlanInput {
    schedule: IntervalScheduleRef,
    previous: Option<IntervalSchedulePosition>,
    observed_at: i64,
    interest_revision: u64,
    configuration_source: DiscoverySourceId,
    configuration_revision: NonZeroU64,
    alias: Option<DiscoverySourceAliasRef>,
    max_attempts: NonZeroU32,
    preferences: Preferences,
}
fn invalid() -> NativeContentError {
    NativeContentError::InvalidInput
}
fn revision(value: NonZeroU64) -> Result<NonZeroU64, NativeContentError> {
    if value.get() > i64::MAX as u64 {
        return Err(invalid());
    }
    Ok(value)
}
impl SourceRunPlanInput {
    /// Reads one strict JSON recipe bounded to8192 raw bytes, including whitespace.
    /// First/after and none/exact alias choices, all defaults and bounds are explicit.
    /// Group/operation patches retain the existing optional-inheritance grammar.
    /// # Errors
    /// Refuses malformed, duplicate, unknown, missing or out-of-domain values privately.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Schedule {
            id: NonZeroI64,
            revision: NonZeroU64,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Configuration {
            source: NonZeroI64,
            revision: NonZeroU64,
        }
        #[derive(serde::Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Previous {
            First {},
            After { tick: u64 },
        }
        #[derive(serde::Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Alias {
            None {},
            Exact {
                id: NonZeroI64,
                revision: NonZeroU64,
            },
        }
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
            operation_discovery: Patch,
            bounds: Bounds,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            schedule: Schedule,
            previous: Previous,
            observed_at: i64,
            interest_revision: NonZeroU64,
            configuration: Configuration,
            alias: Alias,
            max_attempts: NonZeroU32,
            context: Context,
        }
        let d: Document = super::read_operator_document(reader)?;
        if d.observed_at < 0 {
            return Err(invalid());
        }
        let schedule = IntervalScheduleRef {
            schedule: IntervalScheduleId::from_u64(d.schedule.id.get() as u64)
                .map_err(|_| invalid())?,
            revision: revision(d.schedule.revision)?,
        };
        let previous = match d.previous {
            Previous::First {} => None,
            Previous::After { tick } => {
                if tick > i64::MAX as u64 {
                    return Err(invalid());
                }
                Some(IntervalSchedulePosition {
                    reference: schedule,
                    tick,
                })
            }
        };
        let alias = match d.alias {
            Alias::None {} => None,
            Alias::Exact {
                id,
                revision: value,
            } => Some(DiscoverySourceAliasRef {
                alias: DiscoverySourceAliasId::from_u64(id.get() as u64).map_err(|_| invalid())?,
                revision: revision(value)?,
            }),
        };
        let c = d.context;
        Ok(Self {
            schedule,
            previous,
            observed_at: d.observed_at,
            interest_revision: revision(d.interest_revision)?.get(),
            configuration_source: DiscoverySourceId::from_u64(d.configuration.source.get() as u64)
                .map_err(|_| invalid())?,
            configuration_revision: revision(d.configuration.revision)?,
            alias,
            max_attempts: d.max_attempts,
            preferences: Preferences {
                default_parallelism: c.default_parallelism,
                group_parallelism: c.group_parallelism,
                operation_parallelism: c.operation_parallelism,
                default_discovery: c.default_discovery.into_sdk(),
                group_discovery: c.group_discovery.into_sdk(),
                operation_discovery: c.operation_discovery.into_sdk(),
                bounds: DiscoveryBounds {
                    minimum_interval_seconds: c.bounds.minimum_interval_seconds,
                    max_recurring_items: c.bounds.max_recurring_items,
                    max_backfill_admissions: c.bounds.max_backfill_admissions,
                    max_recent_selection: c.bounds.max_recent_selection,
                },
            },
        })
    }
    fn current_context(&self, config: &BootstrapConfig) -> RecurringInterestContext {
        let p = &self.preferences;
        RecurringInterestContext {
            parallelism: ProfileResolutionContext {
                default_parallelism: p.default_parallelism.get(),
                group_parallelism: p.group_parallelism.map(NonZeroU16::get),
                operation_parallelism: p.operation_parallelism.map(NonZeroU16::get),
                operator_ceiling: config.max_parallelism().get(),
            },
            default_discovery: p.default_discovery,
            group_discovery: p.group_discovery,
            operation_discovery: p.operation_discovery,
            discovery_bounds: p.bounds,
        }
    }
}
/// Binds one unused feed schedule to its stable scoped interest; starts no work.
/// # Errors
/// Requires current grants and an exact compatible association. Success follows acknowledged close.
pub fn bind_recurring_feed_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
    schedule: IntervalScheduleId,
) -> Result<RecurringFeedScheduleBound, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().bind_recurring_feed_schedule(
                scope.principal,
                scope.library,
                true,
                interest,
                schedule,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies the original feed association without planning, private material or a timer.
/// # Errors
/// Requires current scoped grants and acknowledged native owner closure.
pub fn inspect_recurring_feed_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
) -> Result<Option<RecurringFeedScheduleBinding>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_feed_schedule(
                scope.principal,
                scope.library,
                true,
                interest,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Commits/replays at most one exact due feed occurrence through its original SDK.
/// No due result advances no position; planning starts no source or media request.
/// # Errors
/// Requires current scoped grants and original complete recipe/mode/bootstrap context.
/// New plans validate enabled current intent/configuration and matching policy; no latest adoption.
/// Original retries recover their original occurrence before later desired heads. Success follows close.
pub fn plan_next_recurring_feed_run(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    mode: SourceRunMode,
    desired: &SourceRunPlanInput,
) -> Result<Option<RecurringFeedRunPlanned>, NativeContentError> {
    let input = RecurringFeedRunInput {
        schedule: desired.schedule,
        previous: desired.previous,
        observed_at: desired.observed_at,
        interest_revision: desired.interest_revision,
        configuration: FeedSourceConfigurationRef {
            source: desired.configuration_source,
            revision: desired.configuration_revision,
        },
        alias: desired.alias,
        context: desired.current_context(config),
        adapter: FeedRunAdapter::RssAtomV1,
        max_attempts: desired.max_attempts,
    };
    owned(config, |owner, runtime| match mode {
        SourceRunMode::Observe => runtime
            .block_on(owner.client().plan_next_recurring_feed_run(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request),
        SourceRunMode::PendingDrain => runtime
            .block_on(owner.client().plan_next_recurring_feed_pending_drain(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request),
    })
}

/// Binds one unused opds2 schedule to its stable scoped interest; starts no work.
/// # Errors
/// Requires current grants and an exact compatible association. Success follows acknowledged close.
pub fn bind_recurring_opds2_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
    schedule: IntervalScheduleId,
) -> Result<RecurringOpds2ScheduleBound, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().bind_recurring_opds2_schedule(
                scope.principal,
                scope.library,
                true,
                interest,
                schedule,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies the original opds2 association without planning, private material or a timer.
/// # Errors
/// Requires current scoped grants and acknowledged native owner closure.
pub fn inspect_recurring_opds2_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
) -> Result<Option<RecurringOpds2ScheduleBinding>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_opds2_schedule(
                scope.principal,
                scope.library,
                true,
                interest,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Commits/replays at most one exact due opds2 occurrence through its original SDK.
/// No due result advances no position; planning starts no source or media request.
/// # Errors
/// Requires current scoped grants and original complete recipe/mode/bootstrap context.
/// New plans validate enabled current intent/configuration and matching policy; no latest adoption.
/// Original retries recover their original occurrence before later desired heads. Success follows close.
pub fn plan_next_recurring_opds2_run(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    mode: SourceRunMode,
    desired: &SourceRunPlanInput,
) -> Result<Option<RecurringOpds2RunPlanned>, NativeContentError> {
    let input = RecurringOpds2RunInput {
        schedule: desired.schedule,
        previous: desired.previous,
        observed_at: desired.observed_at,
        interest_revision: desired.interest_revision,
        configuration: Opds2SourceConfigurationRef {
            source: desired.configuration_source,
            revision: desired.configuration_revision,
        },
        alias: desired.alias,
        context: desired.current_context(config),
        adapter: Opds2RunAdapter::Opds2V1,
        max_attempts: desired.max_attempts,
    };
    owned(config, |owner, runtime| match mode {
        SourceRunMode::Observe => runtime
            .block_on(owner.client().plan_next_recurring_opds2_run(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request),
        SourceRunMode::PendingDrain => runtime
            .block_on(owner.client().plan_next_recurring_opds2_pending_drain(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request),
    })
}

/// Binds one unused opds12 schedule to its stable scoped interest; starts no work.
/// # Errors
/// Requires current grants and an exact compatible association. Success follows acknowledged close.
pub fn bind_recurring_opds12_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
    schedule: IntervalScheduleId,
) -> Result<RecurringOpds12ScheduleBound, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().bind_recurring_opds12_schedule(
                scope.principal,
                scope.library,
                true,
                interest,
                schedule,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Copies the original opds12 association without planning, private material or a timer.
/// # Errors
/// Requires current scoped grants and acknowledged native owner closure.
pub fn inspect_recurring_opds12_schedule(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
) -> Result<Option<RecurringOpds12ScheduleBinding>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_opds12_schedule(
                scope.principal,
                scope.library,
                true,
                interest,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Commits/replays at most one exact due opds12 occurrence through its original SDK.
/// No due result advances no position; planning starts no source or media request.
/// # Errors
/// Requires current scoped grants and original complete recipe/mode/bootstrap context.
/// New plans validate enabled current intent/configuration and matching policy; no latest adoption.
/// Original retries recover their original occurrence before later desired heads. Success follows close.
pub fn plan_next_recurring_opds12_run(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    mode: SourceRunMode,
    desired: &SourceRunPlanInput,
) -> Result<Option<RecurringOpds12RunPlanned>, NativeContentError> {
    let input = RecurringOpds12RunInput {
        schedule: desired.schedule,
        previous: desired.previous,
        observed_at: desired.observed_at,
        interest_revision: desired.interest_revision,
        configuration: Opds12SourceConfigurationRef {
            source: desired.configuration_source,
            revision: desired.configuration_revision,
        },
        alias: desired.alias,
        context: desired.current_context(config),
        adapter: Opds12RunAdapter::Opds12V1,
        max_attempts: desired.max_attempts,
    };
    owned(config, |owner, runtime| match mode {
        SourceRunMode::Observe => runtime
            .block_on(owner.client().plan_next_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request),
        SourceRunMode::PendingDrain => runtime
            .block_on(owner.client().plan_next_recurring_opds12_pending_drain(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use taviolo_core::policy::discovery::CandidateOrder;
    const RECIPE: &str = r#"{"schedule":{"id":5,"revision":6},"previous":{"kind":"after","tick":7},"observed_at":580,"interest_revision":8,"configuration":{"source":3,"revision":4},"alias":{"kind":"exact","id":9,"revision":10},"max_attempts":2,"context":{"default_parallelism":2,"group_parallelism":3,"operation_parallelism":4,"default_discovery":{"cadence":{"interval_seconds":60,"catch_up":"latest"},"recurring_item_limit":4,"initial_backfill":{"kind":"disabled"},"order":"oldest_observed"},"group_discovery":{"recurring_item_limit":6},"operation_discovery":{"order":"newest_observed"},"bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}}}"#;
    fn config(maximum: u16) -> (tempfile::TempDir, BootstrapConfig) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("operator.json");
        std::fs::write(&path, serde_json::to_vec(&serde_json::json!({"schema_version":1,"state_root":directory.path(),"max_parallelism":maximum})).unwrap()).unwrap();
        let config = BootstrapConfig::from_file(&path).unwrap();
        (directory, config)
    }
    #[test]
    fn complete_source_recipe_retains_original_references_predecessor_alias_and_preferences() {
        let input = SourceRunPlanInput::from_reader(RECIPE.as_bytes()).unwrap();
        assert_eq!(input.schedule.schedule.get(), 5);
        assert_eq!(input.schedule.revision.get(), 6);
        assert_eq!(input.previous.unwrap().reference, input.schedule);
        assert_eq!(input.previous.unwrap().tick, 7);
        assert_eq!(input.observed_at, 580);
        assert_eq!(input.interest_revision, 8);
        assert_eq!(input.configuration_source.get(), 3);
        assert_eq!(input.configuration_revision.get(), 4);
        assert_eq!(input.alias.unwrap().alias.get(), 9);
        assert_eq!(input.alias.unwrap().revision.get(), 10);
        assert_eq!(input.max_attempts.get(), 2);
        let (_root, config) = config(8);
        let c = input.current_context(&config);
        assert_eq!(c.parallelism.default_parallelism, 2);
        assert_eq!(c.parallelism.group_parallelism, Some(3));
        assert_eq!(c.parallelism.operation_parallelism, Some(4));
        assert_eq!(c.parallelism.operator_ceiling, 8);
        assert_eq!(c.default_discovery.cadence.interval_seconds.get(), 60);
        assert_eq!(c.group_discovery.recurring_item_limit.unwrap().get(), 6);
        assert_eq!(
            c.operation_discovery.order,
            Some(CandidateOrder::NewestObserved)
        );
        assert_eq!(c.discovery_bounds.minimum_interval_seconds.get(), 30);
        assert_eq!(c.discovery_bounds.max_recurring_items, 16);
        assert_eq!(c.discovery_bounds.max_backfill_admissions, 4);
        assert_eq!(c.discovery_bounds.max_recent_selection, 64);
    }
    #[test]
    fn first_position_and_unaliased_source_are_explicit_and_bootstrap_ceiling_is_authoritative() {
        let mut body: serde_json::Value = serde_json::from_str(RECIPE).unwrap();
        body["previous"] = serde_json::json!({"kind":"first"});
        body["alias"] = serde_json::json!({"kind":"none"});
        body["context"]
            .as_object_mut()
            .unwrap()
            .remove("group_discovery");
        body["context"]
            .as_object_mut()
            .unwrap()
            .remove("operation_discovery");
        let input = SourceRunPlanInput::from_reader(body.to_string().as_bytes()).unwrap();
        assert!(input.previous.is_none() && input.alias.is_none());
        let (_root, config) = config(1);
        let c = input.current_context(&config);
        assert_eq!(c.parallelism.operator_ceiling, 1);
        assert_eq!(
            c.parallelism.operation_parallelism,
            Some(4),
            "reader must not silently clamp caller preferences"
        );
        assert_eq!(c.group_discovery, Default::default());
        assert_eq!(c.operation_discovery, Default::default());
        body["context"]["operator_ceiling"] = 99.into();
        assert!(SourceRunPlanInput::from_reader(body.to_string().as_bytes()).is_err());
    }
    #[test]
    fn source_recipe_refuses_missing_duplicate_unknown_and_out_of_domain_inputs_privately() {
        let base: serde_json::Value = serde_json::from_str(RECIPE).unwrap();
        let mut cases = vec![RECIPE.replacen('{', "{\"observed_at\":9,", 1)];
        for field in [
            "previous",
            "alias",
            "schedule",
            "configuration",
            "context",
            "max_attempts",
        ] {
            let mut b = base.clone();
            b.as_object_mut().unwrap().remove(field);
            cases.push(b.to_string());
        }
        for (path, value) in [
            (vec!["schedule", "id"], serde_json::json!(0)),
            (
                vec!["schedule", "revision"],
                serde_json::json!(9223372036854775808_u64),
            ),
            (vec!["configuration", "revision"], serde_json::json!(0)),
            (
                vec!["previous", "tick"],
                serde_json::json!(9223372036854775808_u64),
            ),
            (vec!["alias", "id"], serde_json::json!(0)),
            (
                vec!["alias", "revision"],
                serde_json::json!(9223372036854775808_u64),
            ),
            (vec!["observed_at"], serde_json::json!(-1)),
            (vec!["interest_revision"], serde_json::json!(0)),
            (vec!["max_attempts"], serde_json::json!(0)),
            (vec!["context", "default_parallelism"], serde_json::json!(0)),
            (
                vec![
                    "context",
                    "default_discovery",
                    "cadence",
                    "interval_seconds",
                ],
                serde_json::json!(0),
            ),
            (
                vec!["context", "bounds", "minimum_interval_seconds"],
                serde_json::json!(0),
            ),
            (
                vec!["private-source-input"],
                serde_json::json!("private-address-and-key"),
            ),
        ] {
            let mut b = base.clone();
            let mut target = &mut b;
            for key in &path[..path.len() - 1] {
                target = &mut target[*key];
            }
            target[*path.last().unwrap()] = value;
            cases.push(b.to_string());
        }
        for value in cases {
            let error = SourceRunPlanInput::from_reader(value.as_bytes()).unwrap_err();
            assert_eq!(error, NativeContentError::InvalidInput);
            assert!(!error.to_string().contains("private-address-and-key"));
        }
    }
    #[test]
    fn source_recipe_bounds_all_raw_bytes_and_read_errors_without_echoing_input() {
        let exact = format!("{}{}", " ".repeat(8192 - RECIPE.len()), RECIPE);
        assert!(SourceRunPlanInput::from_reader(exact.as_bytes()).is_ok());
        assert_eq!(
            SourceRunPlanInput::from_reader(format!("{exact} ").as_bytes()).unwrap_err(),
            NativeContentError::InvalidInput
        );
        struct Failed;
        impl io::Read for Failed {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("private-reader-detail"))
            }
        }
        let error = SourceRunPlanInput::from_reader(Failed).unwrap_err();
        assert_eq!(error, NativeContentError::InvalidInput);
        assert!(!error.to_string().contains("private-reader-detail"));
    }
}
