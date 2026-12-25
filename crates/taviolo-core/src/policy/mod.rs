//! Pure validation of a parallelism value against an operator ceiling.
//!
//! This is not a full profile resolver, grant check or runtime concurrency limit.

use std::num::NonZeroU16;

/// Why a selected parallelism value cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    /// The selected value is zero.
    Zero,
    /// The operator ceiling itself is zero.
    InvalidCeiling,
    /// The selected value exceeds the operator ceiling.
    ExceedsCeiling { requested: u16, ceiling: u16 },
}

/// Selects the explicit value or inherited value, without silently clamping it.
///
/// An invalid operator ceiling is reported before validating the selected value.
/// An explicit override replaces the inherited value, even if that inherited
/// value would be invalid on its own.
///
/// ```
/// use taviolo_core::policy::{ProfileError, resolve_parallelism};
///
/// assert_eq!(resolve_parallelism(2, Some(6), 8).unwrap().get(), 6);
/// assert_eq!(resolve_parallelism(2, Some(0), 8), Err(ProfileError::Zero));
/// assert_eq!(
///     resolve_parallelism(2, Some(9), 8),
///     Err(ProfileError::ExceedsCeiling { requested: 9, ceiling: 8 }),
/// );
/// ```
pub fn resolve_parallelism(
    inherited: u16,
    explicit: Option<u16>,
    ceiling: u16,
) -> Result<NonZeroU16, ProfileError> {
    if ceiling == 0 {
        return Err(ProfileError::InvalidCeiling);
    }
    let requested = explicit.unwrap_or(inherited);
    let value = NonZeroU16::new(requested).ok_or(ProfileError::Zero)?;
    if requested > ceiling {
        return Err(ProfileError::ExceedsCeiling { requested, ceiling });
    }
    Ok(value)
}
