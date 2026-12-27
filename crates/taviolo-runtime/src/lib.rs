//! Runtime infrastructure: bootstrap validation, state ownership and preparation.
//!
//! Native state/sessions, browser HTTP mapping and a bounded TLS listener are
//! available, alongside durable acquisition and supplied-byte native storage.
//! HTTP acquisition transport, CLI server composition and device/API access remain.

#![forbid(unsafe_code)]

pub mod configuration;
pub mod content;
pub mod credentials;
pub mod http;
pub mod persistence;
pub mod sources;
