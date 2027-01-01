//! State-free export of the implemented draft browser service description.
use super::NativeContentError;

/// Serializes the explicit session-only or queue-enabled draft composition.
/// Output is deterministic pretty-printed JSON followed by one newline, matching
/// the reviewed service snapshot. This opens no configuration, state, source or
/// listener and grants no authority. The version identifies the current draft
/// wire major, not a complete stable API or supported-client guarantee.
///
/// # Errors
/// Serialization failures use the existing value-free output category.
pub fn browser_service_json_v1(http_queue: bool) -> Result<String, NativeContentError> {
    let mut document =
        serde_json::to_string_pretty(&taviolo_api::browser_service_schema(http_queue))
            .map_err(|_| NativeContentError::Output)?;
    document.push('\n');
    Ok(document)
}

/// State-free export of the explicitly selected queue control draft contract.
/// No listener, state, account, grant or worker is created.
///
/// # Errors
/// Serialization failures use the existing value-free output category.
pub fn browser_control_service_json_v1() -> Result<String, NativeContentError> {
    let mut document = serde_json::to_string_pretty(&taviolo_api::browser_control_service_schema())
        .map_err(|_| NativeContentError::Output)?;
    document.push('\n');
    Ok(document)
}

/// State-free export of the explicitly selected bounded admission contract.
/// Existing session, read-only and control exports remain unchanged.
///
/// # Errors
/// Serialization failures use the existing value-free output category.
pub fn browser_admission_service_json_v1() -> Result<String, NativeContentError> {
    let mut document =
        serde_json::to_string_pretty(&taviolo_api::browser_admission_service_schema())
            .map_err(|_| NativeContentError::Output)?;
    document.push('\n');
    Ok(document)
}
