//! Runtime infrastructure: bootstrap validation, state ownership and preparation.
//!
//! No live database sessions, server or acquisition behaviour are implemented.

#![forbid(unsafe_code)]

pub mod configuration;
pub mod persistence;
