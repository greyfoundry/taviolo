//! Ownership of a trusted local state directory before opening persistent stores.
//!
//! No database connections, migrations or repositories are implemented yet.

mod authority;

pub use authority::{OwnershipError, StateAuthority};
