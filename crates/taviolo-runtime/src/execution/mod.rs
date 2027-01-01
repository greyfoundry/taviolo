//! Joined execution of durable intent through the existing native capabilities.

pub mod calendar;
pub mod http;
mod interrupt;
pub mod native;

pub mod recurring;
pub mod source_observations;

pub mod opds12_pending;
pub mod opds_pending;
