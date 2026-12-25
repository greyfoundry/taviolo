//! Pure grant matching on trusted, already-resolved internal identities.
//!
//! Authentication, grant persistence, revocation and resource lookup are not
//! implemented here. Never treat a caller-supplied principal as authenticated.

/// Internal principal handle, not an identifier generator or wire format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrincipalId(pub u128);

/// Internal library scope, not a persisted identifier format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibraryId(pub u128);

/// Actions covered by the initial pure matching rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ReadCatalogue,
    CreateJob,
}

/// A grant for exactly one principal, library and action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub action: Action,
}

/// Permits only a complete grant match that the operator also permits.
///
/// The caller must resolve trusted grants and the operator decision. This is not
/// a complete authorisation boundary; unrelated grants never combine.
///
/// ```
/// use taviolo_core::security::{Action, Grant, LibraryId, PrincipalId, is_allowed};
///
/// let grant = Grant {
///     principal: PrincipalId(1),
///     library: LibraryId(10),
///     action: Action::ReadCatalogue,
/// };
/// assert!(is_allowed(&[grant], grant.principal, grant.library, grant.action, true));
/// assert!(!is_allowed(&[grant], grant.principal, grant.library, grant.action, false));
/// ```
#[must_use]
pub fn is_allowed(
    grants: &[Grant],
    principal: PrincipalId,
    library: LibraryId,
    action: Action,
    operator_permits: bool,
) -> bool {
    operator_permits
        && grants.iter().any(|grant| {
            grant.principal == principal && grant.library == library && grant.action == action
        })
}
