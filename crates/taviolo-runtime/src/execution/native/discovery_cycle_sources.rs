use super::{NativeContentError, owned};
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::{
            DiscoveryCycleId, DiscoveryCycleSourceInput, DiscoveryCycleSourceRecord,
            DiscoveryCycleSourceSaved,
        },
        local_authority::ProvisionedScope,
    },
};

/// Pins an existing source and optional exact historical alias before admission.
/// Identical retries preserve the original immutable selection after closure.
///
/// # Errors
/// Requires current grants, valid scoped provenance and acknowledged native close.
pub fn bind_discovery_cycle_source(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    input: DiscoveryCycleSourceInput,
) -> Result<DiscoveryCycleSourceSaved, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().bind_discovery_cycle_source(
                scope.principal,
                scope.library,
                true,
                input,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Observes an immutable binding without resolving a mutable alias or creating one.
/// Unknown and unbound cycles return None; no source key is opened.
///
/// # Errors
/// Requires current grants, consistent metadata and acknowledged native close.
pub fn inspect_discovery_cycle_source(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    cycle: DiscoveryCycleId,
) -> Result<Option<DiscoveryCycleSourceRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_discovery_cycle_source(
                scope.principal,
                scope.library,
                true,
                cycle,
            ))
            .map_err(NativeContentError::Request)
    })
}
