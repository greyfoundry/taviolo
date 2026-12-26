//! Exclusive local state ownership and bounded SQLite database preparation.

mod authority;
mod migrations;
mod sqlite;

pub use authority::{OwnershipError, StateAuthority};
pub use sqlite::{DatabaseError, DatabaseReport, prepare_database};
