//! Frozen, bounded storage schema1; never a public wire DTO or diagnostic payload.
use super::*;
use crate::persistence::local_profiles::{
    BehaviorProfileValueSource, DiscoveryParallelismExplanation, DiscoveryProfileOrigins,
    DiscoveryProfileSnapshot, DiscoveryProfileValueSource, ProfileKey, ProfileParent,
    ProfileResolutionContext, discovery,
};
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::policy::discovery::{
    self as core_policy, DiscoveryBounds, DiscoveryPatch, DiscoveryPolicy,
};
pub(super) const MAX_BYTES: usize = 8192;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    version: u16,
    context: Context,
    explanation: Explanation,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    parallelism: [Option<u16>; 4],
    default_discovery: [Option<i64>; 7],
    group: [Option<i64>; 7],
    operation: [Option<i64>; 7],
    bounds: [u32; 4],
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    key: String,
    revision: u64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Origin {
    kind: u8,
    profile: Vec<Reference>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    schema: u16,
    revision: u64,
    parallelism: [Option<u16>; 1],
    parent: Vec<Reference>,
    discovery: [Option<i64>; 7],
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Parallelism {
    value: u16,
    ceiling: u16,
    origin: Origin,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Explanation {
    profile: Profile,
    parallelism: Parallelism,
    policy: [Option<i64>; 7],
    bounds: [u32; 4],
    origins: [Origin; 4],
    lineage: Vec<Reference>,
}
fn integrity() -> AcquisitionError {
    AcquisitionError::Integrity
}
fn fields(patch: DiscoveryPatch) -> [Option<i64>; 7] {
    let (a, b, c, d, e, f, g) = discovery::encode_patch(patch);
    [a, b, c, d, e, f, g]
}
fn patch(fields: [Option<i64>; 7]) -> Result<DiscoveryPatch, AcquisitionError> {
    let [a, b, c, d, e, f, g] = fields;
    discovery::decode_patch((a, b, c, d, e, f, g)).map_err(|_| integrity())
}
fn policy_fields(policy: DiscoveryPolicy) -> [Option<i64>; 7] {
    fields(DiscoveryPatch {
        cadence: Some(policy.cadence),
        recurring_item_limit: Some(policy.recurring_item_limit),
        initial_backfill: Some(policy.initial_backfill),
        order: Some(policy.order),
    })
}
fn policy(value: [Option<i64>; 7]) -> Result<DiscoveryPolicy, AcquisitionError> {
    let p = patch(value)?;
    Ok(DiscoveryPolicy {
        cadence: p.cadence.ok_or_else(integrity)?,
        recurring_item_limit: p.recurring_item_limit.ok_or_else(integrity)?,
        initial_backfill: p.initial_backfill.ok_or_else(integrity)?,
        order: p.order.ok_or_else(integrity)?,
    })
}
fn bound_fields(b: DiscoveryBounds) -> [u32; 4] {
    [
        b.minimum_interval_seconds.get(),
        b.max_recurring_items,
        b.max_backfill_admissions,
        b.max_recent_selection,
    ]
}
fn bounds(v: [u32; 4]) -> Result<DiscoveryBounds, AcquisitionError> {
    Ok(DiscoveryBounds {
        minimum_interval_seconds: NonZeroU32::new(v[0]).ok_or_else(integrity)?,
        max_recurring_items: v[1],
        max_backfill_admissions: v[2],
        max_recent_selection: v[3],
    })
}
fn reference(r: &ProfileParent) -> Reference {
    Reference {
        key: r.key.storage_name().to_owned(),
        revision: r.revision,
    }
}
fn decode_reference(r: Reference) -> Result<ProfileParent, AcquisitionError> {
    if r.revision == 0 || r.revision > i64::MAX as u64 {
        return Err(integrity());
    }
    Ok(ProfileParent {
        key: ProfileKey::parse(&r.key).map_err(|_| integrity())?,
        revision: r.revision,
    })
}
fn origin(kind: u8, profile: Option<&ProfileParent>) -> Origin {
    Origin {
        kind,
        profile: profile.into_iter().map(reference).collect(),
    }
}
fn discovery_origin(value: &DiscoveryProfileValueSource) -> Origin {
    match value {
        DiscoveryProfileValueSource::Default => origin(0, None),
        DiscoveryProfileValueSource::ProfileRevision(r) => origin(1, Some(r)),
        DiscoveryProfileValueSource::GroupOverride => origin(2, None),
        DiscoveryProfileValueSource::SubscriptionOverride => origin(3, None),
        DiscoveryProfileValueSource::OperationOverride => origin(4, None),
    }
}
fn scalar_origin(value: &BehaviorProfileValueSource) -> Origin {
    match value {
        BehaviorProfileValueSource::Default => origin(0, None),
        BehaviorProfileValueSource::ProfileRevision(r) => origin(1, Some(r)),
        BehaviorProfileValueSource::GroupOverride => origin(2, None),
        BehaviorProfileValueSource::OperationOverride => origin(4, None),
    }
}
fn decode_origin(
    value: Origin,
    lineage: &[ProfileParent],
) -> Result<DiscoveryProfileValueSource, AcquisitionError> {
    if value.kind == 1 {
        if value.profile.len() != 1 {
            return Err(integrity());
        }
        let r = decode_reference(value.profile.into_iter().next().ok_or_else(integrity)?)?;
        if !lineage.contains(&r) {
            return Err(integrity());
        }
        return Ok(DiscoveryProfileValueSource::ProfileRevision(r));
    }
    if !value.profile.is_empty() {
        return Err(integrity());
    }
    match value.kind {
        0 => Ok(DiscoveryProfileValueSource::Default),
        2 => Ok(DiscoveryProfileValueSource::GroupOverride),
        3 => Ok(DiscoveryProfileValueSource::SubscriptionOverride),
        4 => Ok(DiscoveryProfileValueSource::OperationOverride),
        _ => Err(integrity()),
    }
}
fn decode_scalar_origin(
    value: Origin,
    lineage: &[ProfileParent],
) -> Result<BehaviorProfileValueSource, AcquisitionError> {
    match decode_origin(value, lineage)? {
        DiscoveryProfileValueSource::Default => Ok(BehaviorProfileValueSource::Default),
        DiscoveryProfileValueSource::ProfileRevision(r) => {
            Ok(BehaviorProfileValueSource::ProfileRevision(r))
        }
        DiscoveryProfileValueSource::GroupOverride => Ok(BehaviorProfileValueSource::GroupOverride),
        DiscoveryProfileValueSource::OperationOverride => {
            Ok(BehaviorProfileValueSource::OperationOverride)
        }
        DiscoveryProfileValueSource::SubscriptionOverride => Err(integrity()),
    }
}
fn body(context: RecurringInterestContext, e: &DiscoveryProfileExplanation) -> Body {
    Body {
        version: 1,
        context: Context {
            parallelism: [
                Some(context.parallelism.default_parallelism),
                context.parallelism.group_parallelism,
                context.parallelism.operation_parallelism,
                Some(context.parallelism.operator_ceiling),
            ],
            default_discovery: policy_fields(context.default_discovery),
            group: fields(context.group_discovery),
            operation: fields(context.operation_discovery),
            bounds: bound_fields(context.discovery_bounds),
        },
        explanation: Explanation {
            profile: Profile {
                schema: e.snapshot.schema_version,
                revision: e.snapshot.revision,
                parallelism: [e.snapshot.parallelism.map(NonZeroU16::get)],
                parent: e
                    .snapshot
                    .parent
                    .as_ref()
                    .into_iter()
                    .map(reference)
                    .collect(),
                discovery: fields(e.snapshot.discovery),
            },
            parallelism: Parallelism {
                value: e.parallelism.value.get(),
                ceiling: e.parallelism.ceiling.get(),
                origin: scalar_origin(&e.parallelism.source),
            },
            policy: policy_fields(e.policy),
            bounds: bound_fields(e.bounds),
            origins: [
                discovery_origin(&e.origins.cadence),
                discovery_origin(&e.origins.recurring_item_limit),
                discovery_origin(&e.origins.initial_backfill),
                discovery_origin(&e.origins.order),
            ],
            lineage: e.lineage.iter().map(reference).collect(),
        },
    }
}
pub(super) fn encode(
    context: RecurringInterestContext,
    e: &DiscoveryProfileExplanation,
) -> Result<Vec<u8>, AcquisitionError> {
    let bytes = serde_json::to_vec(&body(context, e)).map_err(|_| integrity())?;
    if bytes.len() > MAX_BYTES {
        return Err(integrity());
    }
    let decoded = decode(&bytes)?;
    if decoded != (context, e.clone()) {
        return Err(integrity());
    }
    Ok(bytes)
}
pub(super) fn decode(
    bytes: &[u8],
) -> Result<(RecurringInterestContext, DiscoveryProfileExplanation), AcquisitionError> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(integrity());
    }
    let b: Body = serde_json::from_slice(bytes).map_err(|_| integrity())?;
    // Fixed schema1 uses the writer's complete canonical object representation.
    if b.version != 1 || serde_json::to_vec(&b).map_err(|_| integrity())? != bytes {
        return Err(integrity());
    }
    let scalar = b.context.parallelism;
    let context = RecurringInterestContext {
        parallelism: ProfileResolutionContext {
            default_parallelism: scalar[0].ok_or_else(integrity)?,
            group_parallelism: scalar[1],
            operation_parallelism: scalar[2],
            operator_ceiling: scalar[3].ok_or_else(integrity)?,
        },
        default_discovery: policy(b.context.default_discovery)?,
        group_discovery: patch(b.context.group)?,
        operation_discovery: patch(b.context.operation)?,
        discovery_bounds: bounds(b.context.bounds)?,
    };
    let e = b.explanation;
    if e.lineage.is_empty() || e.lineage.len() > taviolo_core::policy::profiles::MAX_PROFILE_DEPTH {
        return Err(integrity());
    }
    let lineage = e
        .lineage
        .into_iter()
        .map(decode_reference)
        .collect::<Result<Vec<_>, _>>()?;
    for (index, r) in lineage.iter().enumerate() {
        if lineage[..index].contains(r) {
            return Err(integrity());
        }
    }
    let p = e.profile;
    if !(1..=3).contains(&p.schema)
        || p.revision == 0
        || p.revision > i64::MAX as u64
        || p.parent.len() > 1
    {
        return Err(integrity());
    }
    let parent = p
        .parent
        .into_iter()
        .map(decode_reference)
        .next()
        .transpose()?;
    let selected_discovery = patch(p.discovery)?;
    let selected_parallelism = p.parallelism[0]
        .map(|n| NonZeroU16::new(n).ok_or_else(integrity))
        .transpose()?;
    if lineage[0].revision != p.revision || parent.as_ref() != lineage.get(1) {
        return Err(integrity());
    }
    if p.schema < 3 && selected_discovery != DiscoveryPatch::default() {
        return Err(integrity());
    }
    if p.schema == 1 && (parent.is_some() || selected_parallelism.is_none()) {
        return Err(integrity());
    }
    let output_policy = policy(e.policy)?;
    let output_bounds = bounds(e.bounds)?;
    if output_bounds != context.discovery_bounds {
        return Err(integrity());
    }
    core_policy::resolve_discovery_policy::<u8>(
        output_policy,
        &[],
        None,
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        output_bounds,
    )
    .map_err(|_| integrity())?;
    let value = NonZeroU16::new(e.parallelism.value).ok_or_else(integrity)?;
    let ceiling = NonZeroU16::new(e.parallelism.ceiling).ok_or_else(integrity)?;
    if value > ceiling || ceiling.get() != context.parallelism.operator_ceiling {
        return Err(integrity());
    }
    let source = decode_scalar_origin(e.parallelism.origin, &lineage)?;
    match &source {
        BehaviorProfileValueSource::Default
            if value.get() != context.parallelism.default_parallelism =>
        {
            return Err(integrity());
        }
        BehaviorProfileValueSource::GroupOverride
            if Some(value.get()) != context.parallelism.group_parallelism =>
        {
            return Err(integrity());
        }
        BehaviorProfileValueSource::OperationOverride
            if Some(value.get()) != context.parallelism.operation_parallelism =>
        {
            return Err(integrity());
        }
        _ => {}
    }
    let [cadence, recurring, backfill, order] = e.origins;
    let origins = DiscoveryProfileOrigins {
        cadence: decode_origin(cadence, &lineage)?,
        recurring_item_limit: decode_origin(recurring, &lineage)?,
        initial_backfill: decode_origin(backfill, &lineage)?,
        order: decode_origin(order, &lineage)?,
    };
    Ok((
        context,
        DiscoveryProfileExplanation {
            snapshot: DiscoveryProfileSnapshot {
                schema_version: p.schema,
                revision: p.revision,
                parallelism: selected_parallelism,
                parent,
                discovery: selected_discovery,
            },
            parallelism: DiscoveryParallelismExplanation {
                value,
                ceiling,
                source,
            },
            policy: output_policy,
            bounds: output_bounds,
            origins,
            lineage,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use taviolo_core::{
        policy::discovery::{CandidateOrder, DiscoveryCadence, InitialBackfill},
        subscriptions::intervals::IntervalCatchUp,
    };
    fn n(v: u32) -> NonZeroU32 {
        NonZeroU32::new(v).unwrap()
    }
    fn fixture() -> (RecurringInterestContext, DiscoveryProfileExplanation) {
        let r = ProfileParent {
            key: ProfileKey::parse("snapshot-base").unwrap(),
            revision: 2,
        };
        let context = RecurringInterestContext {
            parallelism: ProfileResolutionContext {
                default_parallelism: 2,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
            default_discovery: DiscoveryPolicy {
                cadence: DiscoveryCadence {
                    interval_seconds: n(300),
                    catch_up: IntervalCatchUp::All,
                },
                recurring_item_limit: n(8),
                initial_backfill: InitialBackfill::Disabled,
                order: CandidateOrder::OldestObserved,
            },
            group_discovery: DiscoveryPatch {
                cadence: Some(DiscoveryCadence {
                    interval_seconds: n(90),
                    catch_up: IntervalCatchUp::All,
                }),
                ..DiscoveryPatch::default()
            },
            operation_discovery: DiscoveryPatch {
                order: Some(CandidateOrder::OldestObserved),
                ..DiscoveryPatch::default()
            },
            discovery_bounds: DiscoveryBounds {
                minimum_interval_seconds: n(30),
                max_recurring_items: 16,
                max_backfill_admissions: 4,
                max_recent_selection: 64,
            },
        };
        let explanation = DiscoveryProfileExplanation {
            snapshot: DiscoveryProfileSnapshot {
                schema_version: 3,
                revision: 2,
                parallelism: NonZeroU16::new(4),
                parent: None,
                discovery: DiscoveryPatch {
                    cadence: Some(DiscoveryCadence {
                        interval_seconds: n(120),
                        catch_up: IntervalCatchUp::Latest,
                    }),
                    recurring_item_limit: Some(n(4)),
                    initial_backfill: Some(InitialBackfill::MostRecentObserved {
                        selection_limit: n(16),
                        admission_limit: n(1),
                    }),
                    order: Some(CandidateOrder::NewestObserved),
                },
            },
            parallelism: DiscoveryParallelismExplanation {
                value: NonZeroU16::new(4).unwrap(),
                ceiling: NonZeroU16::new(8).unwrap(),
                source: BehaviorProfileValueSource::ProfileRevision(r.clone()),
            },
            policy: DiscoveryPolicy {
                cadence: context.group_discovery.cadence.unwrap(),
                recurring_item_limit: n(3),
                initial_backfill: InitialBackfill::MostRecentObserved {
                    selection_limit: n(16),
                    admission_limit: n(1),
                },
                order: CandidateOrder::OldestObserved,
            },
            bounds: context.discovery_bounds,
            origins: DiscoveryProfileOrigins {
                cadence: DiscoveryProfileValueSource::GroupOverride,
                recurring_item_limit: DiscoveryProfileValueSource::SubscriptionOverride,
                initial_backfill: DiscoveryProfileValueSource::ProfileRevision(r.clone()),
                order: DiscoveryProfileValueSource::OperationOverride,
            },
            lineage: vec![r],
        };
        (context, explanation)
    }
    #[test]
    fn snapshot_schema_one_has_exact_canonical_bytes_and_round_trips_context_actual_outputs_and_origins()
     {
        let (context, e) = fixture();
        let bytes = encode(context, &e).unwrap();
        let expected=br#"{"version":1,"context":{"parallelism":[2,null,null,8],"default_discovery":[300,0,8,0,null,null,0],"group":[90,0,null,null,null,null,null],"operation":[null,null,null,null,null,null,0],"bounds":[30,16,4,64]},"explanation":{"profile":{"schema":3,"revision":2,"parallelism":[4],"parent":[],"discovery":[120,1,4,2,1,16,1]},"parallelism":{"value":4,"ceiling":8,"origin":{"kind":1,"profile":[{"key":"snapshot-base","revision":2}]}},"policy":[90,0,3,2,1,16,0],"bounds":[30,16,4,64],"origins":[{"kind":2,"profile":[]},{"kind":3,"profile":[]},{"kind":1,"profile":[{"key":"snapshot-base","revision":2}]},{"kind":4,"profile":[]}],"lineage":[{"key":"snapshot-base","revision":2}]}}"#;
        assert_eq!(bytes, expected);
        assert_eq!(decode(&bytes).unwrap(), (context, e.clone()));
        let mut deep = e;
        deep.lineage = (0..16)
            .map(|i| ProfileParent {
                key: ProfileKey::parse(&format!("{}-{i}", "x".repeat(60))).unwrap(),
                revision: 16 - i,
            })
            .collect();
        deep.snapshot.revision = 16;
        deep.snapshot.parent = Some(deep.lineage[1].clone());
        deep.parallelism.source =
            BehaviorProfileValueSource::ProfileRevision(deep.lineage[0].clone());
        deep.origins.initial_backfill =
            DiscoveryProfileValueSource::ProfileRevision(deep.lineage[0].clone());
        let encoded = encode(context, &deep).unwrap();
        assert!(encoded.len() < MAX_BYTES);
        assert_eq!(decode(&encoded).unwrap(), (context, deep));
    }
    fn refused(change: impl FnOnce(&mut Body)) {
        let (cx, e) = fixture();
        let mut b = body(cx, &e);
        change(&mut b);
        let bytes = serde_json::to_vec(&b).unwrap();
        let error = decode(&bytes).unwrap_err();
        assert_eq!(error, AcquisitionError::Integrity);
        assert!(std::error::Error::source(&error).is_none());
        assert!(!format!("{error:?} {error}").contains("snapshot-base"));
    }
    #[test]
    fn snapshot_schema_one_refuses_unknown_missing_partial_out_of_bounds_and_incompatible_native_payloads()
     {
        refused(|b| b.version = 2);
        refused(|b| b.context.parallelism[0] = None);
        refused(|b| b.context.parallelism[3] = None);
        refused(|b| b.context.bounds[0] = 0);
        refused(|b| b.context.default_discovery[0] = None);
        refused(|b| b.context.group[2] = Some(0));
        refused(|b| b.explanation.profile.schema = 4);
        refused(|b| b.explanation.profile.schema = 1);
        refused(|b| b.explanation.profile.schema = 2);
        refused(|b| b.explanation.profile.revision = 0);
        refused(|b| b.explanation.profile.revision = u64::MAX);
        refused(|b| b.explanation.profile.parallelism[0] = Some(0));
        refused(|b| {
            b.explanation.profile.parent.push(Reference {
                key: "missing-parent".to_owned(),
                revision: 1,
            })
        });
        refused(|b| b.explanation.policy[4] = None);
        refused(|b| b.explanation.policy[5] = Some(0));
        refused(|b| b.explanation.bounds[1] = 2);
        refused(|b| {
            b.context.bounds[1] = 2;
            b.explanation.bounds[1] = 2
        });
        refused(|b| b.explanation.parallelism.value = 0);
        refused(|b| b.explanation.parallelism.value = 9);
        refused(|b| b.explanation.parallelism.ceiling = 3);
        refused(|b| {
            b.explanation.parallelism.origin.kind = 3;
            b.explanation.parallelism.origin.profile.clear()
        });
        refused(|b| b.explanation.origins[0].kind = 9);
        refused(|b| {
            b.explanation.origins[0].profile.push(Reference {
                key: "snapshot-base".to_owned(),
                revision: 2,
            })
        });
        refused(|b| b.explanation.origins[2].profile[0].key = "unknown-reference".to_owned());
        refused(|b| b.explanation.origins[2].profile[0].key = "x".repeat(65));
        refused(|b| b.explanation.origins[2].profile[0].revision = 0);
        refused(|b| b.explanation.lineage.clear());
        refused(|b| {
            b.explanation.lineage.push(Reference {
                key: "snapshot-base".to_owned(),
                revision: 2,
            })
        });
        refused(|b| b.explanation.lineage[0].revision = 3);
        refused(|b| {
            b.explanation.lineage = (0..17)
                .map(|i| Reference {
                    key: format!("depth-{i}"),
                    revision: 1,
                })
                .collect()
        });
        refused(|b| {
            b.explanation.lineage = (0..17)
                .map(|i| Reference {
                    key: format!("depth-{i}"),
                    revision: 17 - i,
                })
                .collect();
            b.explanation.profile.revision = 17;
            b.explanation.profile.parent = vec![Reference {
                key: "depth-1".to_owned(),
                revision: 16,
            }];
            b.explanation.parallelism.origin.profile = vec![Reference {
                key: "depth-0".to_owned(),
                revision: 17,
            }];
            b.explanation.origins[2].profile = vec![Reference {
                key: "depth-0".to_owned(),
                revision: 17,
            }];
        });
        refused(|b| {
            b.explanation.lineage = vec![
                Reference {
                    key: "snapshot-base".to_owned(),
                    revision: 2,
                },
                Reference {
                    key: "ancestor".to_owned(),
                    revision: 1,
                },
                Reference {
                    key: "ancestor".to_owned(),
                    revision: 1,
                },
            ];
            b.explanation.profile.parent = vec![Reference {
                key: "ancestor".to_owned(),
                revision: 1,
            }];
        });
        let (cx, e) = fixture();
        let valid = encode(cx, &e).unwrap();
        let mut whitespace = valid.clone();
        whitespace.push(b' ');
        let mut truncated = valid.clone();
        truncated.pop();
        let text = String::from_utf8(valid.clone()).unwrap();
        let duplicate = text
            .replacen("\"version\":1,", "\"version\":1,\"version\":1,", 1)
            .into_bytes();
        let unknown = text
            .replacen("\"version\":1,", "\"version\":1,\"unknown\":1,", 1)
            .into_bytes();
        let wrongtype = text
            .replacen("\"version\":1", "\"version\":\"1\"", 1)
            .into_bytes();
        let float = text
            .replacen("\"version\":1", "\"version\":1.0", 1)
            .into_bytes();
        let b = body(cx, &e);
        let sequence = serde_json::to_vec(&(b.version, b.context, b.explanation)).unwrap();
        for bytes in [
            Vec::new(),
            vec![b' '; MAX_BYTES + 1],
            vec![0xff],
            whitespace,
            truncated,
            duplicate,
            unknown,
            wrongtype,
            float,
            sequence,
        ] {
            assert_eq!(decode(&bytes), Err(AcquisitionError::Integrity));
        }
    }
}
