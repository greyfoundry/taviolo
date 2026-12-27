//! Framework-independent rules for grants, bounded profiles and job attempts.
//!
//! This library does not authenticate callers or implement a runtime.

#![forbid(unsafe_code)]

pub mod jobs;
pub mod policy;
pub mod security;
pub mod subscriptions;
