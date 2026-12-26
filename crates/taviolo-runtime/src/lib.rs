//! Runtime infrastructure: bootstrap validation, state ownership and preparation.
//!
//! Native state/sessions, browser HTTP mapping and a bounded TLS listener are
//! available. CLI server composition, device/API access and acquisition remain.

#![forbid(unsafe_code)]

pub mod configuration;
pub mod credentials;
pub mod http;
pub mod persistence;
