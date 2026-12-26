//! Runtime infrastructure: bootstrap validation, state ownership and preparation.
//!
//! Native state/sessions and browser HTTP mapping are available; TLS/listener
//! composition, device/API credentials and acquisition remain separate work.

#![forbid(unsafe_code)]

pub mod configuration;
pub mod credentials;
pub mod http;
pub mod persistence;
