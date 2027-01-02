//! Exclusive local state ownership and bounded SQLite database preparation.

pub mod acquisitions;
mod authority;
pub mod catalogue;
pub mod local_authority;
mod local_credentials;
pub mod local_profiles;
mod local_sessions;
mod migrations;
pub mod recurring_interests;
mod sqlite;
pub mod store;

pub use authority::{OwnershipError, StateAuthority};
pub use sqlite::{DatabaseError, DatabaseReport, prepare_database};

#[cfg(test)]
mod native38_fixture;

#[cfg(test)]
mod native39_fixture;

#[cfg(test)]
mod native40_fixture;

#[cfg(test)]
mod native41_fixture;

#[cfg(test)]
mod native42_fixture;

#[cfg(test)]
mod native43_fixture;

#[cfg(test)]
mod migration_calendar_tests;

#[cfg(test)]
mod native44_profile_fixture;

#[cfg(test)]
mod migration_profile_preferences_tests;

#[cfg(test)]
mod native45_interest_fixture;

#[cfg(test)]
mod migration_interest_preferences_tests;

#[cfg(test)]
mod native46_cycle_fixture;

#[cfg(test)]
mod migration_cycle_preferences_tests;

#[cfg(test)]
mod migration_calendar_source_tests;
#[cfg(test)]
mod native47_calendar_source_fixture;
