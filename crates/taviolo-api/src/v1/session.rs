//! Browser session wire values. Runtime separately enforces authentication.
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, Visitor},
};
use std::fmt;
use utoipa::ToSchema;
use zeroize::Zeroizing;

/// Owned bounded password input. Explicit transfer is the only byte accessor.
///
/// ```compile_fail
/// use taviolo_api::v1::session::PasswordInput;
/// fn serialize(secret: &PasswordInput) { let _ = serde_json::to_string(secret); }
/// ```
pub struct PasswordInput(Zeroizing<String>);
impl PasswordInput {
    /// Transfers the allocation to a recipient responsible for secret cleanup.
    pub fn into_secret_bytes(mut self) -> Vec<u8> {
        std::mem::take(&mut *self.0).into_bytes()
    }
}
impl fmt::Debug for PasswordInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasswordInput([REDACTED])")
    }
}
impl<'de> Deserialize<'de> for PasswordInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PasswordVisitor;
        impl Visitor<'_> for PasswordVisitor {
            type Value = PasswordInput;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bounded password string")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                self.visit_string(value.to_owned())
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                let value = Zeroizing::new(value);
                if !(1..=1024).contains(&value.len()) {
                    return Err(E::custom("invalid password bounds"));
                }
                Ok(PasswordInput(value))
            }
        }
        deserializer.deserialize_string(PasswordVisitor)
    }
}
fn login_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    if !(1..=64).contains(&value.len()) {
        return Err(de::Error::custom("invalid login bounds"));
    }
    Ok(value)
}

/// Strict bounded login request. Bounds use UTF-8 bytes; syntax is checked by runtime.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionLogin {
    #[serde(deserialize_with = "login_name")]
    #[schema(min_length = 1, max_length = 64)]
    login_name: String,
    /// The runtime accepts at most1024 UTF-8 bytes, including decoded escapes.
    #[schema(value_type=String,format=Password,write_only,min_length=1,max_length=1024)]
    password: PasswordInput,
}
impl SessionLogin {
    /// Moves owned values into the runtime's checked credential boundary.
    pub fn into_parts(self) -> (String, PasswordInput) {
        (self.login_name, self.password)
    }
}
impl fmt::Debug for SessionLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionLogin([REDACTED])")
    }
}

/// Browser session observation, containing no bearer or principal inventory.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct SessionStatus {
    pub authenticated: bool,
    /// Fixed server UTC expiration in Unix seconds, present only when authenticated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 0, maximum = 253402300799i64)]
    pub expires_at: Option<i64>,
}
