//! Exclusive local state ownership and bounded SQLite database preparation.

mod authority;
pub mod local_authority;
mod migrations;
mod sqlite;

pub use authority::{OwnershipError, StateAuthority};
pub use sqlite::{DatabaseError, DatabaseReport, prepare_database};
