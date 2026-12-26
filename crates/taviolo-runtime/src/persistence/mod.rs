//! Ownership of a trusted local state directory before opening persistent stores.
//!
//! No database connections, migrations or repositories are implemented yet.

mod authority;
// Activate for normal builds when the preparation entry point is connected.
#[cfg(test)]
mod sqlite;

pub use authority::{OwnershipError, StateAuthority};
