//! Bounded draft HTTP intent input and safe durable-admission receipt.
//! These values neither authorize a source nor start a transfer or worker.
use super::queue::HttpQueueEntry;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, Visitor},
};
use std::fmt;
use utoipa::ToSchema;
use zeroize::Zeroizing;

/// Owned source input with no serializable or debug projection.
/// Parser and transport copies are not covered by its allocation cleanup.
///
/// ```compile_fail
/// use taviolo_api::v1::job_admission::HttpSourceInput;
/// fn serialize(source: &HttpSourceInput) { let _ = serde_json::to_string(source); }
/// ```
pub struct HttpSourceInput(Zeroizing<String>);
impl HttpSourceInput {
    /// Transfers the allocation to the existing checked native source boundary.
    pub fn into_secret_string(mut self) -> String {
        std::mem::take(&mut *self.0)
    }
}
impl fmt::Debug for HttpSourceInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpSourceInput([REDACTED])")
    }
}
impl<'de> Deserialize<'de> for HttpSourceInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SourceVisitor;
        impl Visitor<'_> for SourceVisitor {
            type Value = HttpSourceInput;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bounded owned source string")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                self.visit_string(value.to_owned())
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                let value = Zeroizing::new(value);
                if !(1..=8192).contains(&value.len()) {
                    return Err(E::custom("invalid source bounds"));
                }
                Ok(HttpSourceInput(value))
            }
        }
        deserializer.deserialize_string(SourceVisitor)
    }
}
fn request_key<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    if !(1..=64).contains(&value.len())
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return Err(de::Error::custom("invalid request key"));
    }
    Ok(value)
}
fn max_bytes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let value = String::deserialize(deserializer)?;
    if value.is_empty()
        || value.len() > 19
        || value.starts_with('0')
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(de::Error::custom("invalid byte budget"));
    }
    value
        .parse::<u64>()
        .ok()
        .filter(|value| *value <= i64::MAX as u64)
        .ok_or_else(|| de::Error::custom("invalid byte budget"))
}
fn max_attempts<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = u32::deserialize(deserializer)?;
    if !(1..=65535).contains(&value) {
        return Err(de::Error::custom("invalid attempt budget"));
    }
    Ok(value)
}

/// Exact retry input, with no defaults, principal or pending-capacity setting.
/// Runtime checks the source, current normal session and trusted host ceilings.
/// The complete JSON body remains limited to 8192 bytes independently of each
/// decoded UTF-8 field bound. An acknowledgment is durable intent, not transfer.
///
/// ```compile_fail
/// use taviolo_api::v1::job_admission::HttpJobAdmissionRequest;
/// fn serialize(request: &HttpJobAdmissionRequest) { let _ = serde_json::to_string(request); }
/// ```
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HttpJobAdmissionRequest {
    /// Exact case-sensitive retry key in the current principal/library scope.
    #[serde(deserialize_with = "request_key")]
    #[schema(min_length = 1, max_length = 64, pattern = "^[A-Za-z0-9._-]+$")]
    request_key: String,
    /// Owned 1..8192 decoded UTF-8 bytes; native HTTP(S) validation still applies.
    #[schema(value_type = String, write_only, min_length = 1, max_length = 8192)]
    source: HttpSourceInput,
    /// Canonical positive decimal in 1..9223372036854775807. Host ceilings apply.
    #[serde(deserialize_with = "max_bytes")]
    #[schema(value_type = String, min_length = 1, max_length = 19, pattern = "^[1-9][0-9]{0,18}$")]
    max_bytes: u64,
    /// Finite native attempt budget, also bounded by trusted host configuration.
    #[serde(deserialize_with = "max_attempts")]
    #[schema(minimum = 1, maximum = 65535)]
    max_attempts: u32,
}
impl HttpJobAdmissionRequest {
    /// Moves checked wire values into the existing native admission boundary.
    pub fn into_parts(self) -> (String, HttpSourceInput, u64, u32) {
        (
            self.request_key,
            self.source,
            self.max_bytes,
            self.max_attempts,
        )
    }
}
impl fmt::Debug for HttpJobAdmissionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpJobAdmissionRequest([REDACTED])")
    }
}

/// Safe native intent observation. Replayed means the same complete input was
/// already admitted; neither value certifies worker start or physical completion.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct HttpJobAdmissionReceipt {
    #[schema(maximum = 65535)]
    pub api_major: u16,
    pub entry: HttpQueueEntry,
    pub replayed: bool,
}
