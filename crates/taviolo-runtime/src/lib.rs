//! Runtime infrastructure: local state ownership and SQLite preparation.
//!
//! No live database sessions, server or acquisition behaviour are implemented.

#![forbid(unsafe_code)]

pub mod configuration;
pub mod persistence;
