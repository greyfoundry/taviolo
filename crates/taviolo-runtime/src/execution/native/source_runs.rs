//! Read-only original configured-source plans and complete bounded observations.
use super::{NativeContentError, owned};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            FeedRunObserved, Opds2RunObserved, Opds12RunObserved, RecurringFeedRunId,
            RecurringFeedRunRecord, RecurringOpds2RunId, RecurringOpds2RunRecord,
            RecurringOpds12RunId, RecurringOpds12RunRecord,
        },
        local_authority::ProvisionedScope,
    },
};
/// Reads original feed plan and current lifecycle metadata through the existing SDK.
/// Reading starts no request or claim and grants no permission to execute work.
/// # Errors
/// Requires current scoped grants and compatible state. Success follows acknowledged owner close.
pub fn inspect_recurring_feed_run(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    run: RecurringFeedRunId,
) -> Result<Option<RecurringFeedRunRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_feed_run(
                scope.principal,
                scope.library,
                true,
                run,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Reads original feed completed observation metadata through the existing SDK.
/// Reading starts no request or claim and grants no permission to execute work.
/// # Errors
/// Requires current scoped grants and compatible state. Success follows acknowledged owner close.
pub fn inspect_recurring_feed_run_observation(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    run: RecurringFeedRunId,
) -> Result<Option<FeedRunObserved>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_feed_run_observation(
                scope.principal,
                scope.library,
                true,
                run,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Reads original opds2 plan and current lifecycle metadata through the existing SDK.
/// Reading starts no request or claim and grants no permission to execute work.
/// # Errors
/// Requires current scoped grants and compatible state. Success follows acknowledged owner close.
pub fn inspect_recurring_opds2_run(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    run: RecurringOpds2RunId,
) -> Result<Option<RecurringOpds2RunRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_opds2_run(
                scope.principal,
                scope.library,
                true,
                run,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Reads original opds2 completed observation metadata through the existing SDK.
/// Reading starts no request or claim and grants no permission to execute work.
/// # Errors
/// Requires current scoped grants and compatible state. Success follows acknowledged owner close.
pub fn inspect_recurring_opds2_run_observation(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    run: RecurringOpds2RunId,
) -> Result<Option<Opds2RunObserved>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_opds2_run_observation(
                scope.principal,
                scope.library,
                true,
                run,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Reads original opds12 plan and current lifecycle metadata through the existing SDK.
/// Reading starts no request or claim and grants no permission to execute work.
/// # Errors
/// Requires current scoped grants and compatible state. Success follows acknowledged owner close.
pub fn inspect_recurring_opds12_run(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    run: RecurringOpds12RunId,
) -> Result<Option<RecurringOpds12RunRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_opds12_run(
                scope.principal,
                scope.library,
                true,
                run,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Reads original opds12 completed observation metadata through the existing SDK.
/// Reading starts no request or claim and grants no permission to execute work.
/// # Errors
/// Requires current scoped grants and compatible state. Success follows acknowledged owner close.
pub fn inspect_recurring_opds12_run_observation(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    run: RecurringOpds12RunId,
) -> Result<Option<Opds12RunObserved>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_recurring_opds12_run_observation(
                scope.principal,
                scope.library,
                true,
                run,
            ))
            .map_err(NativeContentError::Request)
    })
}
