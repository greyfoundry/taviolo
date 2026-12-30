//! Desired recurring intent through the existing store owner; no source effect.
use super::NativeContentError;
use crate::{
    configuration::BootstrapConfig,
    persistence::{
        acquisitions::DiscoverySourceId,
        local_authority::ProvisionedScope,
        local_profiles::{ProfileKey, ProfileParent},
        recurring_interests::{
            RecurringInterestError, RecurringInterestId, RecurringInterestInput,
            RecurringInterestKey, RecurringInterestRevised, RecurringInterestSnapshot,
        },
        store::{RequestError, StoreOwner},
    },
};
use std::{
    fmt,
    io::Read,
    num::{NonZeroI64, NonZeroU32, NonZeroU64},
};
pub use taviolo_core::policy::discovery::{CandidateOrder, InitialBackfill};
use taviolo_core::{
    policy::discovery::{DiscoveryCadence, DiscoveryPatch},
    subscriptions::intervals::IntervalCatchUp,
};

/// Keeps the original SDK error separate from native startup/close failures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeRecurringInterestError {
    Native(NativeContentError),
    Request(RequestError<RecurringInterestError>),
}
impl fmt::Display for NativeRecurringInterestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native(error) => error.fmt(f),
            Self::Request(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for NativeRecurringInterestError {}

/// Exact private lookup key, distinct from a desired revision document.
#[derive(Debug)]
pub struct RecurringInterestNameInput {
    key: RecurringInterestKey,
}
impl RecurringInterestNameInput {
    /// Reads one strict private JSON document within the existing 8192-byte bound.
    /// # Errors
    /// Rejects malformed/duplicate/unknown fields and invalid SDK keys without echoing input.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            key: String,
        }
        let document: Document = super::read_operator_document(reader)?;
        Ok(Self {
            key: RecurringInterestKey::parse(&document.key)
                .map_err(|_| NativeContentError::InvalidInput)?,
        })
    }
}

/// Complete desired intent and exact original profile revision; not an effect permit.
#[derive(Debug)]
pub struct RecurringInterestDesiredInput {
    key: RecurringInterestKey,
    desired: RecurringInterestInput,
}
impl RecurringInterestDesiredInput {
    /// Reads one strict bounded JSON document using the original SDK grammars.
    /// Omitted discovery fields inherit; enabled and the exact profile reference are required.
    /// # Errors
    /// Refuses oversized/read-invalid input, invalid numbers and incomplete/unknown fields.
    pub fn from_reader(reader: impl Read) -> Result<Self, NativeContentError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Profile {
            key: String,
            revision: NonZeroU64,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Document {
            key: String,
            source: NonZeroI64,
            profile: Profile,
            enabled: bool,
            #[serde(default)]
            discovery: Patch,
        }
        let document: Document = super::read_operator_document(reader)?;
        if document.profile.revision.get() > i64::MAX as u64 {
            return Err(NativeContentError::InvalidInput);
        }
        Ok(Self {
            key: RecurringInterestKey::parse(&document.key)
                .map_err(|_| NativeContentError::InvalidInput)?,
            desired: RecurringInterestInput {
                source: DiscoverySourceId::from_u64(document.source.get() as u64)
                    .map_err(|_| NativeContentError::InvalidInput)?,
                profile: ProfileParent {
                    key: ProfileKey::parse(&document.profile.key)
                        .map_err(|_| NativeContentError::InvalidInput)?,
                    revision: document.profile.revision.get(),
                },
                enabled: document.enabled,
                discovery: document.discovery.into_sdk(),
            },
        })
    }
}
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    cadence: Option<Cadence>,
    recurring_item_limit: Option<NonZeroU32>,
    initial_backfill: Option<Backfill>,
    order: Option<Order>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Cadence {
    interval_seconds: NonZeroU32,
    catch_up: CatchUp,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum CatchUp {
    All,
    Latest,
}
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Backfill {
    Disabled {},
    AllDiscovered {
        admission_limit: NonZeroU32,
    },
    MostRecentObserved {
        selection_limit: NonZeroU32,
        admission_limit: NonZeroU32,
    },
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Order {
    OldestObserved,
    NewestObserved,
}
impl Patch {
    fn into_sdk(self) -> DiscoveryPatch {
        DiscoveryPatch {
            cadence: self.cadence.map(|c| DiscoveryCadence {
                interval_seconds: c.interval_seconds,
                catch_up: match c.catch_up {
                    CatchUp::All => IntervalCatchUp::All,
                    CatchUp::Latest => IntervalCatchUp::Latest,
                },
            }),
            recurring_item_limit: self.recurring_item_limit,
            initial_backfill: self.initial_backfill.map(|b| match b {
                Backfill::Disabled {} => InitialBackfill::Disabled,
                Backfill::AllDiscovered { admission_limit } => {
                    InitialBackfill::AllDiscovered { admission_limit }
                }
                Backfill::MostRecentObserved {
                    selection_limit,
                    admission_limit,
                } => InitialBackfill::MostRecentObserved {
                    selection_limit,
                    admission_limit,
                },
            }),
            order: self.order.map(|o| match o {
                Order::OldestObserved => CandidateOrder::OldestObserved,
                Order::NewestObserved => CandidateOrder::NewestObserved,
            }),
        }
    }
}
fn request<T>(
    config: &BootstrapConfig,
    operation: impl FnOnce(
        &StoreOwner,
        &tokio::runtime::Runtime,
    ) -> Result<T, RequestError<RecurringInterestError>>,
) -> Result<T, NativeRecurringInterestError> {
    // Do not flatten the SDK result until the original owned lifecycle acknowledges closure.
    // Existing NativeContentError remains Copy and retains its established public variants.
    super::owned(config, |owner, runtime| Ok(operation(owner, runtime)))
        .map_err(NativeRecurringInterestError::Native)?
        .map_err(NativeRecurringInterestError::Request)
}

/// Saves/replays one exact desired revision without planning work or opening a source key.
/// # Errors
/// Current grants, original source/profile scope and revision rules remain SDK authority.
/// A close/output failure requires the same original target and input for recovery.
pub fn revise_recurring_interest(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    expected: u64,
    input: &RecurringInterestDesiredInput,
) -> Result<RecurringInterestRevised, NativeRecurringInterestError> {
    request(config, |owner, runtime| {
        runtime.block_on(owner.client().revise_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &input.key,
            expected,
            &input.desired,
        ))
    })
}
/// Finds the current desired revision without creating an interest.
/// # Errors
/// Requires current own-scope grants and acknowledged native closure.
pub fn find_recurring_interest(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    input: &RecurringInterestNameInput,
) -> Result<Option<RecurringInterestSnapshot>, NativeRecurringInterestError> {
    request(config, |owner, runtime| {
        runtime.block_on(owner.client().find_recurring_interest(
            scope.principal,
            scope.library,
            true,
            &input.key,
        ))
    })
}
/// Reads one exact historical revision independently of later desired edits.
/// # Errors
/// Requires positive SDK handles, current grants and acknowledged native closure.
pub fn inspect_recurring_interest(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    id: RecurringInterestId,
    revision: u64,
) -> Result<Option<RecurringInterestSnapshot>, NativeRecurringInterestError> {
    request(config, |owner, runtime| {
        runtime.block_on(owner.client().inspect_recurring_interest(
            scope.principal,
            scope.library,
            true,
            id,
            revision,
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const MINIMAL: &str = r#"{"key":"private-interest","source":1,"profile":{"key":"private-profile","revision":1},"enabled":false}"#;
    #[test]
    fn desired_input_keeps_the_exact_profile_and_sparse_inheritance_without_echoing_names() {
        let input = RecurringInterestDesiredInput::from_reader(MINIMAL.as_bytes()).unwrap();
        assert_eq!(
            input.key,
            RecurringInterestKey::parse("private-interest").unwrap()
        );
        assert_eq!(
            input.desired.source,
            DiscoverySourceId::from_u64(1).unwrap()
        );
        assert_eq!(
            input.desired.profile,
            ProfileParent {
                key: ProfileKey::parse("private-profile").unwrap(),
                revision: 1
            }
        );
        assert!(!input.desired.enabled);
        assert_eq!(input.desired.discovery, DiscoveryPatch::default());
        let printed = format!("{input:?}");
        assert!(!printed.contains("private-interest") && !printed.contains("private-profile"));
    }
    #[test]
    fn all_explicit_discovery_choices_remain_typed_original_preferences() {
        for (backfill, expected) in [
            (
                serde_json::json!({"kind":"disabled"}),
                InitialBackfill::Disabled,
            ),
            (
                serde_json::json!({"kind":"all_discovered","admission_limit":3}),
                InitialBackfill::AllDiscovered {
                    admission_limit: NonZeroU32::new(3).unwrap(),
                },
            ),
            (
                serde_json::json!({"kind":"most_recent_observed","selection_limit":8,"admission_limit":3}),
                InitialBackfill::MostRecentObserved {
                    selection_limit: NonZeroU32::new(8).unwrap(),
                    admission_limit: NonZeroU32::new(3).unwrap(),
                },
            ),
        ] {
            for (order, expected_order) in [
                ("oldest_observed", CandidateOrder::OldestObserved),
                ("newest_observed", CandidateOrder::NewestObserved),
            ] {
                let mut doc: serde_json::Value = serde_json::from_str(MINIMAL).unwrap();
                doc["discovery"] = serde_json::json!({"cadence":{"interval_seconds":60,"catch_up":"latest"},"recurring_item_limit":4,"initial_backfill":backfill,"order":order});
                let input = RecurringInterestDesiredInput::from_reader(
                    serde_json::to_vec(&doc).unwrap().as_slice(),
                )
                .unwrap();
                assert_eq!(
                    input.desired.discovery,
                    DiscoveryPatch {
                        cadence: Some(DiscoveryCadence {
                            interval_seconds: NonZeroU32::new(60).unwrap(),
                            catch_up: IntervalCatchUp::Latest
                        }),
                        recurring_item_limit: NonZeroU32::new(4),
                        initial_backfill: Some(expected),
                        order: Some(expected_order),
                    }
                );
            }
        }
    }
    #[test]
    fn the_raw_document_bound_includes_trailing_whitespace_for_both_input_types() {
        for body in [MINIMAL, r#"{"key":"private-interest"}"#] {
            let mut bytes = body.as_bytes().to_vec();
            bytes.resize(8192, b' ');
            if body == MINIMAL {
                RecurringInterestDesiredInput::from_reader(bytes.as_slice()).unwrap();
            } else {
                RecurringInterestNameInput::from_reader(bytes.as_slice()).unwrap();
            }
            bytes.push(b' ');
            assert_eq!(
                if body == MINIMAL {
                    RecurringInterestDesiredInput::from_reader(bytes.as_slice()).unwrap_err()
                } else {
                    RecurringInterestNameInput::from_reader(bytes.as_slice()).unwrap_err()
                },
                NativeContentError::InvalidInput
            );
        }
    }
    #[test]
    fn incomplete_unknown_duplicate_and_invalid_sdk_values_are_refused() {
        let mut docs = vec![
            MINIMAL.replace(
                "\"key\":\"private-interest\"",
                "\"key\":\"private-interest\",\"key\":\"other\"",
            ),
            MINIMAL.replace("\"source\":1", "\"source\":0"),
            MINIMAL.replace("\"revision\":1", "\"revision\":0"),
            MINIMAL.replace("\"revision\":1", "\"revision\":9223372036854775808"),
            MINIMAL.replace("\"enabled\":false", "\"enabled\":false,\"unknown\":true"),
            MINIMAL.replace("\"private-profile\"", "\"bad profile\""),
        ];
        docs.push(r#"{"key":"private-interest"}"#.to_owned());
        for extra in [
            serde_json::json!({"cadence":{"interval_seconds":0,"catch_up":"all"}}),
            serde_json::json!({"initial_backfill":{"kind":"disabled","admission_limit":1}}),
            serde_json::json!({"order":"publication_time"}),
            serde_json::json!({"unknown":true}),
        ] {
            let mut doc: serde_json::Value = serde_json::from_str(MINIMAL).unwrap();
            doc["discovery"] = extra;
            docs.push(doc.to_string());
        }
        for body in docs {
            assert_eq!(
                RecurringInterestDesiredInput::from_reader(body.as_bytes()).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
        for body in [
            MINIMAL,
            r#"{"key":"x","unknown":1}"#,
            r#"{"key":"x","key":"y"}"#,
        ] {
            assert_eq!(
                RecurringInterestNameInput::from_reader(body.as_bytes()).unwrap_err(),
                NativeContentError::InvalidInput
            );
        }
    }
}
