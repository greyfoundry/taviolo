//! Bounded complete storage kind2. Kind1 remains in its unchanged interval codec.
use super::*;
use crate::persistence::local_profiles::{
    BehaviorProfileValueSource, DiscoveryParallelismExplanation,
    DiscoveryPreferenceProfileSnapshot, DiscoveryProfileOrigins, DiscoveryProfileValueSource,
    ProfileKey, ProfileParent, ProfileResolutionContext, discovery,
};
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::policy::discovery::{
    self as core_policy, DiscoveryBounds, DiscoveryCadencePreference, DiscoveryPatch,
    DiscoveryPreferenceBounds, DiscoveryPreferencePatch, DiscoveryPreferencePolicy,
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
    default_discovery: Preference,
    group: Preference,
    operation: Preference,
    bounds: Bounds,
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
    discovery: Preference,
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
    policy: Preference,
    bounds: Bounds,
    origins: [Origin; 4],
    lineage: Vec<Reference>,
}
fn integrity() -> AcquisitionError {
    AcquisitionError::Integrity
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preference {
    values: [Option<i64>; 7],
    calendar: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bounds {
    discovery: [u32; 4],
    calendar_allowed: bool,
}
fn fields(p: &DiscoveryPreferencePatch) -> Result<Preference, AcquisitionError> {
    let (cadence, calendar) = match &p.cadence {
        None => (None, None),
        Some(DiscoveryCadencePreference::Interval(v)) => (Some(*v), None),
        Some(DiscoveryCadencePreference::Calendar(v)) => (
            None,
            Some(crate::execution::calendar::definition_codec::encode(v).map_err(|_| integrity())?),
        ),
    };
    let (a, b, c, d, e, f, g) = discovery::encode_patch(DiscoveryPatch {
        cadence,
        recurring_item_limit: p.recurring_item_limit,
        initial_backfill: p.initial_backfill,
        order: p.order,
    });
    Ok(Preference {
        values: [a, b, c, d, e, f, g],
        calendar,
    })
}
fn patch(p: Preference) -> Result<DiscoveryPreferencePatch, AcquisitionError> {
    let [a, b, c, d, e, f, g] = p.values;
    let p0 = discovery::decode_patch((a, b, c, d, e, f, g)).map_err(|_| integrity())?;
    let cadence = match p.calendar {
        None => p0.cadence.map(DiscoveryCadencePreference::Interval),
        Some(text) => {
            if p0.cadence.is_some() {
                return Err(integrity());
            }
            let v = crate::execution::calendar::definition_codec::decode(&text)
                .map_err(|_| integrity())?;
            if crate::execution::calendar::definition_codec::encode(&v).map_err(|_| integrity())?
                != text
            {
                return Err(integrity());
            }
            Some(DiscoveryCadencePreference::Calendar(v))
        }
    };
    Ok(DiscoveryPreferencePatch {
        cadence,
        recurring_item_limit: p0.recurring_item_limit,
        initial_backfill: p0.initial_backfill,
        order: p0.order,
    })
}
fn policy_fields(p: &DiscoveryPreferencePolicy) -> Result<Preference, AcquisitionError> {
    fields(&DiscoveryPreferencePatch {
        cadence: Some(p.cadence.clone()),
        recurring_item_limit: Some(p.recurring_item_limit),
        initial_backfill: Some(p.initial_backfill),
        order: Some(p.order),
    })
}
fn policy(v: Preference) -> Result<DiscoveryPreferencePolicy, AcquisitionError> {
    let p = patch(v)?;
    Ok(DiscoveryPreferencePolicy {
        cadence: p.cadence.ok_or_else(integrity)?,
        recurring_item_limit: p.recurring_item_limit.ok_or_else(integrity)?,
        initial_backfill: p.initial_backfill.ok_or_else(integrity)?,
        order: p.order.ok_or_else(integrity)?,
    })
}
fn bound_fields(b: DiscoveryPreferenceBounds) -> Bounds {
    Bounds {
        discovery: [
            b.discovery.minimum_interval_seconds.get(),
            b.discovery.max_recurring_items,
            b.discovery.max_backfill_admissions,
            b.discovery.max_recent_selection,
        ],
        calendar_allowed: b.calendar_allowed,
    }
}
fn bounds(v: Bounds) -> Result<DiscoveryPreferenceBounds, AcquisitionError> {
    Ok(DiscoveryPreferenceBounds {
        calendar_allowed: v.calendar_allowed,
        discovery: DiscoveryBounds {
            minimum_interval_seconds: NonZeroU32::new(v.discovery[0]).ok_or_else(integrity)?,
            max_recurring_items: v.discovery[1],
            max_backfill_admissions: v.discovery[2],
            max_recent_selection: v.discovery[3],
        },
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
fn body(
    context: &RecurringInterestPreferenceContext,
    e: &DiscoveryPreferenceProfileExplanation,
) -> Result<Body, AcquisitionError> {
    Ok(Body {
        version: 2,
        context: Context {
            parallelism: [
                Some(context.parallelism.default_parallelism),
                context.parallelism.group_parallelism,
                context.parallelism.operation_parallelism,
                Some(context.parallelism.operator_ceiling),
            ],
            default_discovery: policy_fields(&context.default_discovery)?,
            group: fields(&context.group_discovery)?,
            operation: fields(&context.operation_discovery)?,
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
                discovery: fields(&e.snapshot.discovery)?,
            },
            parallelism: Parallelism {
                value: e.parallelism.value.get(),
                ceiling: e.parallelism.ceiling.get(),
                origin: scalar_origin(&e.parallelism.source),
            },
            policy: policy_fields(&e.policy)?,
            bounds: bound_fields(e.bounds),
            origins: [
                discovery_origin(&e.origins.cadence),
                discovery_origin(&e.origins.recurring_item_limit),
                discovery_origin(&e.origins.initial_backfill),
                discovery_origin(&e.origins.order),
            ],
            lineage: e.lineage.iter().map(reference).collect(),
        },
    })
}
pub(super) fn encode(
    context: &RecurringInterestPreferenceContext,
    e: &DiscoveryPreferenceProfileExplanation,
) -> Result<Vec<u8>, AcquisitionError> {
    let bytes = serde_json::to_vec(&body(context, e)?).map_err(|_| integrity())?;
    if bytes.len() > MAX_BYTES {
        return Err(integrity());
    }
    let decoded = decode(&bytes)?;
    if decoded != (context.clone(), e.clone()) {
        return Err(integrity());
    }
    Ok(bytes)
}
pub(super) fn decode(
    bytes: &[u8],
) -> Result<
    (
        RecurringInterestPreferenceContext,
        DiscoveryPreferenceProfileExplanation,
    ),
    AcquisitionError,
> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(integrity());
    }
    let b: Body = serde_json::from_slice(bytes).map_err(|_| integrity())?;
    // Storage kind2 uses the complete canonical object representation.
    if b.version != 2 || serde_json::to_vec(&b).map_err(|_| integrity())? != bytes {
        return Err(integrity());
    }
    let scalar = b.context.parallelism;
    let context = RecurringInterestPreferenceContext {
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
    if !(1..=4).contains(&p.schema)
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
    if p.schema < 3 && selected_discovery != DiscoveryPreferencePatch::default() {
        return Err(integrity());
    }
    if p.schema < 4
        && matches!(
            selected_discovery.cadence,
            Some(DiscoveryCadencePreference::Calendar(_))
        )
    {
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
    core_policy::resolve_discovery_preferences::<u8>(
        output_policy.clone(),
        &[],
        None,
        DiscoveryPreferencePatch::default(),
        DiscoveryPreferencePatch::default(),
        DiscoveryPreferencePatch::default(),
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
        DiscoveryPreferenceProfileExplanation {
            snapshot: DiscoveryPreferenceProfileSnapshot {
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
        subscriptions::{
            calendars::{
                CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
                CalendarGap, CalendarTime, CalendarZoneRef,
            },
            intervals::IntervalCatchUp,
        },
    };
    fn n(v: u32) -> NonZeroU32 {
        NonZeroU32::new(v).unwrap()
    }
    fn calendar() -> DiscoveryCadencePreference {
        DiscoveryCadencePreference::Calendar(CalendarDefinition {
            anchor: CalendarDate::new(2027, 2, 28).unwrap(),
            time: CalendarTime::new(1, 30, 0).unwrap(),
            cadence: CalendarCadence::Daily {
                every: NonZeroU16::new(2).unwrap(),
            },
            zone: CalendarZoneRef::new("Owned/Unadopted", [17; 32]).unwrap(),
            catch_up: CalendarCatchUp::All,
            gap: CalendarGap::Reject,
            fold: CalendarFold::Both,
        })
    }
    fn fixture() -> (
        RecurringInterestPreferenceContext,
        DiscoveryPreferenceProfileExplanation,
    ) {
        let r = ProfileParent {
            key: ProfileKey::parse("snapshot-base").unwrap(),
            revision: 2,
        };
        let context = RecurringInterestPreferenceContext {
            parallelism: ProfileResolutionContext {
                default_parallelism: 2,
                group_parallelism: None,
                operation_parallelism: None,
                operator_ceiling: 8,
            },
            default_discovery: DiscoveryPreferencePolicy {
                cadence: DiscoveryCadencePreference::Interval(DiscoveryCadence {
                    interval_seconds: n(300),
                    catch_up: IntervalCatchUp::All,
                }),
                recurring_item_limit: n(8),
                initial_backfill: InitialBackfill::Disabled,
                order: CandidateOrder::OldestObserved,
            },
            group_discovery: DiscoveryPreferencePatch {
                cadence: Some(calendar()),
                ..DiscoveryPreferencePatch::default()
            },
            operation_discovery: DiscoveryPreferencePatch {
                order: Some(CandidateOrder::OldestObserved),
                ..DiscoveryPreferencePatch::default()
            },
            discovery_bounds: DiscoveryPreferenceBounds {
                calendar_allowed: true,
                discovery: DiscoveryBounds {
                    minimum_interval_seconds: n(30),
                    max_recurring_items: 16,
                    max_backfill_admissions: 4,
                    max_recent_selection: 64,
                },
            },
        };
        let explanation = DiscoveryPreferenceProfileExplanation {
            snapshot: DiscoveryPreferenceProfileSnapshot {
                schema_version: 4,
                revision: 2,
                parallelism: NonZeroU16::new(4),
                parent: None,
                discovery: DiscoveryPreferencePatch {
                    cadence: Some(calendar()),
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
            policy: DiscoveryPreferencePolicy {
                cadence: context.group_discovery.cadence.clone().unwrap(),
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
    fn kind_two_round_trips_complete_calendar_interval_context_and_every_origin_without_relabeling_kind_one()
     {
        let (context, e) = fixture();
        let bytes = encode(&context, &e).unwrap();
        assert!(bytes.len() <= MAX_BYTES);
        assert_eq!(decode(&bytes).unwrap(), (context.clone(), e.clone()));
        assert_eq!(
            super::super::super::codec::decode(&bytes),
            Err(AcquisitionError::Integrity)
        );
        let body: Body = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body.version, 2);
        assert_eq!(body.explanation.profile.schema, 4);
        assert_eq!(body.context.default_discovery.values[0], Some(300));
        assert!(body.context.default_discovery.calendar.is_none());
        assert!(body.context.group.calendar.is_some());
        assert!(body.context.group.values[..2].iter().all(Option::is_none));
        assert_eq!(
            body.explanation.policy.calendar,
            body.context.group.calendar
        );
        assert_eq!(serde_json::to_vec(&body).unwrap(), bytes);
        assert_eq!(
            bytes,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/recurring-cycle-policy-kind2.json"
            ))
        );
        let mut context = context;
        let mut deep = e;
        context.default_discovery.cadence = calendar();
        context.operation_discovery.cadence = Some(calendar());
        deep.origins.cadence = DiscoveryProfileValueSource::OperationOverride;
        deep.lineage = (0..taviolo_core::policy::profiles::MAX_PROFILE_DEPTH)
            .map(|i| ProfileParent {
                key: ProfileKey::parse(&format!("{}-{i}", "x".repeat(60))).unwrap(),
                revision: (16 - i) as u64,
            })
            .collect();
        deep.snapshot.revision = 16;
        deep.snapshot.parent = Some(deep.lineage[1].clone());
        deep.parallelism.source =
            BehaviorProfileValueSource::ProfileRevision(deep.lineage[0].clone());
        deep.origins.initial_backfill =
            DiscoveryProfileValueSource::ProfileRevision(deep.lineage[0].clone());
        let bytes = encode(&context, &deep).unwrap();
        assert!(bytes.len() <= MAX_BYTES);
        assert_eq!(decode(&bytes).unwrap(), (context, deep));
    }
    #[test]
    fn kind_two_requires_supported_complete_canonical_storage_and_consistent_bounds_and_origins() {
        let (context, e) = fixture();
        let refuse = |change: fn(&mut Body)| {
            let mut b = body(&context, &e).unwrap();
            change(&mut b);
            assert_eq!(
                decode(&serde_json::to_vec(&b).unwrap()),
                Err(AcquisitionError::Integrity)
            );
        };
        refuse(|b| b.version = 1);
        refuse(|b| b.explanation.profile.schema = 3);
        refuse(|b| b.context.group.values[0] = Some(60));
        refuse(|b| b.explanation.policy.values[0] = Some(60));
        refuse(|b| b.explanation.policy.calendar = None);
        refuse(|b| b.context.group.calendar.as_mut().unwrap().push(' '));
        refuse(|b| b.context.group.calendar = Some("{}".into()));
        refuse(|b| b.context.group.calendar = Some(" ".repeat(4097)));
        refuse(|b| b.explanation.bounds.calendar_allowed = false);
        refuse(|b| {
            b.context.bounds.calendar_allowed = false;
            b.explanation.bounds.calendar_allowed = false;
        });
        refuse(|b| b.explanation.bounds.discovery[1] = 2);
        refuse(|b| b.explanation.lineage.clear());
        refuse(|b| b.explanation.origins[0].kind = 9);
        refuse(|b| b.explanation.parallelism.value = 9);
        let valid = encode(&context, &e).unwrap();
        let text = String::from_utf8(valid.clone()).unwrap();
        let mut whitespace = valid.clone();
        whitespace.push(b' ');
        let mut truncated = valid;
        truncated.pop();
        for bytes in [
            Vec::new(),
            vec![b' '; MAX_BYTES + 1],
            whitespace,
            truncated,
            text.replacen("\"version\":2,", "\"version\":2,\"version\":2,", 1)
                .into_bytes(),
            text.replacen("\"version\":2,", "\"version\":2,\"extra\":0,", 1)
                .into_bytes(),
            text.replacen("\"calendar_allowed\":true", "\"calendar_allowed\":null", 1)
                .into_bytes(),
        ] {
            assert_eq!(decode(&bytes), Err(AcquisitionError::Integrity));
        }
    }
}
