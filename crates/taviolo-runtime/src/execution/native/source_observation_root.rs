//! Acknowledged native ownership for a caller-selected source observation sequence.
use super::{NativeContentError, owned};
use crate::{
    configuration::BootstrapConfig,
    execution::source_observations::{SourceObservationContext, SourceObservationError},
    persistence::local_authority::ProvisionedScope,
    sources::http::HttpSourceOwner,
};

/// Runs caller-selected source operations through one native store and runtime.
///
/// The caller transfers an existing HTTP owner and chooses every finite operation,
/// original run, limit and feed eligibility rule. This function creates no source
/// worker, recurring timer, plan or media admission. The callback may reuse the
/// same borrowed observation context for multiple operations.
///
/// The HTTP owner joins before acknowledged store closure on ordinary return,
/// including a typed callback error. A shutdown failure takes precedence over the
/// callback outcome: inspect original durable records before retrying. Callback
/// unwind has no success acknowledgement; existing owner Drops retain shutdown
/// responsibilities. Process signals and in-flight cancellation are not installed.
///
/// A borrowed context cannot escape its owned root:
/// ```compile_fail
/// use taviolo_runtime::{
///     configuration::BootstrapConfig,
///     execution::native::with_source_observations,
///     persistence::local_authority::ProvisionedScope,
///     sources::http::HttpSourceOwner,
/// };
/// fn escape(config: &BootstrapConfig, scope: ProvisionedScope, source: HttpSourceOwner) {
///     let _escaped = with_source_observations(config, scope, source, |context| Ok(context));
/// }
/// ```
///
/// # Errors
/// Requires a prepared root, current scope and a blocking context. Startup, source
/// shutdown, callback and store closure failures remain explicit.
pub fn with_source_observations<T>(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: HttpSourceOwner,
    operation: impl FnOnce(&mut SourceObservationContext<'_>) -> Result<T, SourceObservationError>,
) -> Result<T, NativeContentError> {
    owned(config, move |owner, runtime| {
        let result = SourceObservationContext::new(
            owner,
            &source,
            runtime,
            scope.principal,
            scope.library,
            true,
        )
        .and_then(|mut context| operation(&mut context));
        source.shutdown().map_err(NativeContentError::Source)?;
        result.map_err(NativeContentError::Observation)
    })
}
