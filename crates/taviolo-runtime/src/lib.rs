//! Runtime infrastructure: bootstrap validation, state ownership and preparation.
//!
//! Native state/sessions, browser HTTP mapping and a bounded TLS listener are
//! available, alongside durable acquisition, native storage and joined HTTP execution.
//! CLI server composition and device/API access remain separate work.

#![forbid(unsafe_code)]

pub mod adapters;
pub mod configuration;
pub mod content;
pub mod credentials;
pub mod execution;
pub mod http;
pub mod persistence;
pub mod sources;
