//! Initial draft response models, not a published stable API major.
//!
//! Unknown response fields and capability names are tolerated for additive
//! evolution. Deserialisation checks representation, not authority or semantic
//! compatibility. Do not use these as unchecked request commands.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Capability response shape; no endpoint or capability is implemented by it.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct Capabilities {
    /// Represented API major; clients must separately decide compatibility.
    #[schema(maximum = 65535)]
    pub api_major: u16,
    /// Open vocabulary so future capability names do not break older clients.
    pub capabilities: Vec<String>,
}

/// Draft problem-details response, including diagnostic extension fields.
///
/// Runtime mapping must supply safe text and a valid HTTP status. This wire
/// shape neither authenticates a request nor validates those semantics.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct Problem {
    /// Problem type identifier, serialised as the standard `type` member.
    #[serde(rename = "type")]
    pub problem_type: String,
    pub title: String,
    #[schema(maximum = 65535)]
    pub status: u16,
    /// Machine-readable application error code.
    pub code: String,
    /// Opaque request correlation identifier, never a credential.
    pub request_id: String,
}
