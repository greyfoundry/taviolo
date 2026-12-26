//! Runtime infrastructure: bootstrap validation, state ownership and preparation.
//!
//! Typed installation-owned state is available; network sessions, server and
//! acquisition behaviour remain separate work.

#![forbid(unsafe_code)]

pub mod configuration;
pub mod credentials;
pub mod persistence;
