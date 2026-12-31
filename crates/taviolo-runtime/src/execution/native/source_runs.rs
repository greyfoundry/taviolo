//! Read-only original configured-source plans and complete bounded observations.
use super::{NativeContentError, owned};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            FeedRunObserved, FeedRunReadyPage, FeedRunReadyQuery, Opds2RunObserved,
            Opds2RunReadyPage, Opds2RunReadyQuery, Opds12RunObserved, Opds12RunReadyPage,
            Opds12RunReadyQuery, RecurringFeedRunId, RecurringFeedRunRecord, RecurringOpds2RunId,
            RecurringOpds2RunRecord, RecurringOpds12RunId, RecurringOpds12RunRecord,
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

/// Reads a bounded live feed ready-run page at the caller's explicit cutoff.
/// A due row is not a claim or permission to execute. The typed cursor remains
/// bound to its source, mode and cutoff; later insertions may require restarting.
/// No network request, claim, worker or timer is started.
/// # Errors
/// Requires current scoped grants and a valid query. Success follows acknowledged owner close.
pub fn list_ready_recurring_feed_runs(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    query: FeedRunReadyQuery,
) -> Result<FeedRunReadyPage, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().list_ready_recurring_feed_runs(
                scope.principal,
                scope.library,
                true,
                query,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Reads a bounded live OPDS2 ready-run page at the caller's explicit cutoff.
/// A due row is not a claim or permission to execute. The typed cursor remains
/// bound to its source, mode and cutoff; later insertions may require restarting.
/// No network request, claim, worker or timer is started.
/// # Errors
/// Requires current scoped grants and a valid query. Success follows acknowledged owner close.
pub fn list_ready_recurring_opds2_runs(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    query: Opds2RunReadyQuery,
) -> Result<Opds2RunReadyPage, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().list_ready_recurring_opds2_runs(
                scope.principal,
                scope.library,
                true,
                query,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Reads a bounded live OPDS1.2 ready-run page at the caller's explicit cutoff.
/// A due row is not a claim or permission to execute. The typed cursor remains
/// bound to its source, mode and cutoff; later insertions may require restarting.
/// No network request, claim, worker or timer is started.
/// # Errors
/// Requires current scoped grants and a valid query. Success follows acknowledged owner close.
pub fn list_ready_recurring_opds12_runs(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    query: Opds12RunReadyQuery,
) -> Result<Opds12RunReadyPage, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().list_ready_recurring_opds12_runs(
                scope.principal,
                scope.library,
                true,
                query,
            ))
            .map_err(NativeContentError::Request)
    })
}
