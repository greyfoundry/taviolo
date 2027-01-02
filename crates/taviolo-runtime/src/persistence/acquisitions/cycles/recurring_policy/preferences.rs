//! Immutable discovery-family policy observations for an explicitly supplied cycle.
//! This is preparation for compound pending/admission, not a timer or full job plan.
mod codec;
use super::{
    AcquisitionError, DiscoveryCycleId, DiscoveryCycleSourceInput, DiscoveryCycleSourceRecord,
    DiscoverySourceAliasRef, Scope, sources,
};
use super::{RecurringCyclePurpose, RecurringOperation, RecurringOutcome, interest_operation};
use crate::persistence::{
    local_profiles::DiscoveryPreferenceProfileExplanation,
    recurring_interests::{
        InterestOperation, InterestOutcome, PreferenceOutcome as InterestPreferenceOutcome,
        RecurringInterestId, RecurringInterestPreferenceContext,
        RecurringInterestPreferenceSnapshot,
    },
    store::{RequestError, StoreClient},
};
use sqlx::SqliteConnection;
use std::num::NonZeroU32;
use taviolo_core::{
    policy::discovery::{
        DiscoveryCadencePreference, DiscoveryPreferenceBounds, DiscoveryPreferencePatch,
        DiscoveryPreferencePolicy, InitialBackfill,
    },
    security::{LibraryId, PrincipalId},
};
/// Complete requested binding/context. Purpose selects a budget, not a due-time proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringCyclePreferenceInput {
    pub cycle: DiscoveryCycleId,
    pub interest: RecurringInterestId,
    pub revision: u64,
    pub purpose: RecurringCyclePurpose,
    pub alias: Option<DiscoverySourceAliasRef>,
    pub context: RecurringInterestPreferenceContext,
}
/// Recorded desired revision, actual context and explanation; never a future grant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringCyclePreferenceSnapshot {
    pub schema_version: u16,
    pub cycle: DiscoveryCycleId,
    pub interest: RecurringInterestPreferenceSnapshot,
    pub binding: DiscoveryCycleSourceRecord,
    pub purpose: RecurringCyclePurpose,
    pub context: RecurringInterestPreferenceContext,
    pub explanation: DiscoveryPreferenceProfileExplanation,
    pub recorded_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringCyclePreferenceSaved {
    pub snapshot: RecurringCyclePreferenceSnapshot,
    pub replayed: bool,
}
pub(in crate::persistence) enum PreferenceOperation {
    Bind {
        scope: Scope,
        input: Box<RecurringCyclePreferenceInput>,
    },
    Inspect {
        scope: Scope,
        cycle: DiscoveryCycleId,
    },
}
impl PreferenceOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Bind { scope, .. } | Self::Inspect { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum PreferenceOutcome {
    Saved(Box<RecurringCyclePreferenceSaved>),
    Record(Option<Box<RecurringCyclePreferenceSnapshot>>),
}
impl StoreClient {
    async fn recurring_cycle_preferences(
        &self,
        op: PreferenceOperation,
    ) -> Result<PreferenceOutcome, RequestError<AcquisitionError>> {
        match self
            .recurring_cycle_policy(RecurringOperation::Preferences(op))
            .await?
        {
            RecurringOutcome::Preferences(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Atomically pins actual discovery preferences and source to an empty open cycle.
    /// # Errors
    /// Requires current enabled exact interest, matching budget/scope and full bounds.
    /// Identical old receipt recovery remains metadata after later heads or closure.
    pub async fn bind_recurring_cycle_preferences(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringCyclePreferenceInput,
    ) -> Result<RecurringCyclePreferenceSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if input.revision == 0
            || input.revision > i64::MAX as u64
            || input
                .alias
                .is_some_and(|r| r.revision.get() > i64::MAX as u64)
        {
            return Err(RequestError::Operation(AcquisitionError::InvalidId));
        }
        match self
            .recurring_cycle_preferences(PreferenceOperation::Bind {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            PreferenceOutcome::Saved(value) => Ok(*value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the original immutable policy observation without following newer heads.
    /// # Errors
    /// Requires current scope/grants and bounded compatible stored context.
    pub async fn inspect_recurring_cycle_preferences(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        cycle: DiscoveryCycleId,
    ) -> Result<Option<RecurringCyclePreferenceSnapshot>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .recurring_cycle_preferences(PreferenceOperation::Inspect { scope, cycle })
            .await?
        {
            PreferenceOutcome::Record(value) => Ok(value.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
type Stored = (i64, i64, i64, i64, i64, i64, Option<Vec<u8>>);
pub(super) async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<RecurringCyclePreferenceSnapshot>, AcquisitionError> {
    let row:Option<Stored>=sqlx::query_as("SELECT p.interest_id,p.interest_revision,p.purpose,p.item_limit,p.recorded_at,p.schema_version,CASE WHEN length(p.payload) BETWEEN 1 AND 8192 THEN p.payload END FROM recurring_cycle_policies p JOIN discovery_cycles c ON c.id=p.cycle_id WHERE p.cycle_id=? AND c.principal_id=? AND c.library_id=?").bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let Some((id, revision, purpose, limit, time, schema, bytes)) = row else {
        return Ok(None);
    };
    if schema == 1 {
        return super::read(c, scope, cycle)
            .await
            .map(|v| v.map(lift_snapshot));
    }
    if id <= 0 || revision <= 0 || time < 0 || schema != 2 {
        return Err(AcquisitionError::Integrity);
    }
    let purpose = RecurringCyclePurpose::load(purpose)?;
    let (context, explanation) = codec::decode(&bytes.ok_or(AcquisitionError::Integrity)?)?;
    let id = RecurringInterestId::from_u64(id as u64).map_err(|_| AcquisitionError::Integrity)?;
    let interest = match interest_operation(
        c,
        InterestOperation::inspect_preferences(
            scope.principal,
            scope.library,
            scope.permits,
            id,
            revision as u64,
        ),
    )
    .await?
    {
        InterestOutcome::Preferences(InterestPreferenceOutcome::Snapshot(Some(snapshot))) => {
            snapshot
        }
        _ => return Err(AcquisitionError::Integrity),
    };
    if explanation.snapshot.revision != interest.profile.revision
        || explanation.lineage.first() != Some(&interest.profile)
        || budget(purpose, &explanation)
            .map_err(|_| AcquisitionError::Integrity)?
            .get() as i64
            != limit
    {
        return Err(AcquisitionError::Integrity);
    }
    let binding =
        match sources::apply(c, sources::SourceOperation::CycleBinding { scope, cycle }).await? {
            sources::SourceOutcome::CycleBinding(Some(binding)) => binding,
            _ => return Err(AcquisitionError::Integrity),
        };
    let current = super::super::read(c, scope, cycle)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if binding.source != interest.interest.source || current.item_limit.get() as i64 != limit {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(RecurringCyclePreferenceSnapshot {
        schema_version: 2,
        cycle,
        interest,
        binding,
        purpose,
        context,
        explanation,
        recorded_at: time,
    }))
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    op: PreferenceOperation,
) -> Result<PreferenceOutcome, AcquisitionError> {
    match op {
        PreferenceOperation::Inspect { scope, cycle } => read(c, scope, cycle)
            .await
            .map(|r| PreferenceOutcome::Record(r.map(Box::new))),
        PreferenceOperation::Bind { scope, input } => {
            if let Some(snapshot) = read(c, scope, input.cycle).await? {
                return if snapshot.schema_version == 2
                    && snapshot.interest.interest.id == input.interest
                    && snapshot.interest.revision == input.revision
                    && snapshot.purpose == input.purpose
                    && snapshot.binding.alias == input.alias
                    && snapshot.context == input.context
                {
                    Ok(PreferenceOutcome::Saved(Box::new(
                        RecurringCyclePreferenceSaved {
                            snapshot,
                            replayed: true,
                        },
                    )))
                } else {
                    Err(AcquisitionError::RecurringPolicyConflict)
                };
            }
            let current = match interest_operation(
                c,
                InterestOperation::current_preferences(
                    scope.principal,
                    scope.library,
                    scope.permits,
                    input.interest,
                ),
            )
            .await?
            {
                InterestOutcome::Preferences(InterestPreferenceOutcome::Snapshot(Some(
                    snapshot,
                ))) => snapshot,
                _ => return Err(AcquisitionError::RecurringPolicyNotFound),
            };
            if current.revision != input.revision {
                return Err(AcquisitionError::RecurringPolicyConflict);
            }
            if !current.enabled {
                return Err(AcquisitionError::RecurringInterestDisabled);
            }
            let cycle = super::super::read(c, scope, input.cycle)
                .await?
                .ok_or(AcquisitionError::CycleNotFound)?;
            if cycle.closed {
                return Err(AcquisitionError::CycleClosed);
            }
            if cycle.admitted != 0 {
                return Err(AcquisitionError::RecurringPolicyConflict);
            }
            let observed: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=?)")
                    .bind(cycle.id.get() as i64)
                    .fetch_one(&mut *c)
                    .await?;
            if observed {
                return Err(AcquisitionError::RecurringPolicyConflict);
            }
            if input.purpose == RecurringCyclePurpose::InitialBackfill {
                let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_cycle_policies WHERE interest_id=? AND purpose=1)").bind(input.interest.get() as i64).fetch_one(&mut *c).await?;
                if exists {
                    return Err(AcquisitionError::RecurringPolicyConflict);
                }
            }
            let explanation = match interest_operation(
                c,
                InterestOperation::explain_preferences(
                    scope.principal,
                    scope.library,
                    scope.permits,
                    input.interest,
                    input.revision,
                    input.context.clone(),
                ),
            )
            .await?
            {
                InterestOutcome::Preferences(InterestPreferenceOutcome::Explanation(e)) => {
                    if e.snapshot != current {
                        return Err(AcquisitionError::Integrity);
                    }
                    e.profile
                }
                _ => return Err(AcquisitionError::Integrity),
            };
            let limit = budget(input.purpose, &explanation)?;
            if cycle.item_limit != limit {
                return Err(AcquisitionError::InvalidRecurringPolicy);
            }
            let bytes = codec::encode(&input.context, &explanation)?;
            let binding = match sources::apply(
                c,
                sources::SourceOperation::BindCycle {
                    scope,
                    input: DiscoveryCycleSourceInput {
                        cycle: input.cycle,
                        source: current.interest.source,
                        alias: input.alias,
                    },
                },
            )
            .await?
            {
                sources::SourceOutcome::CycleBound(saved) => saved.binding,
                _ => return Err(AcquisitionError::Integrity),
            };
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            if now < 0 {
                return Err(AcquisitionError::Clock);
            }
            let inserted=sqlx::query("INSERT INTO recurring_cycle_policies(cycle_id,interest_id,interest_revision,purpose,item_limit,schema_version,payload,recorded_at) VALUES(?,?,?,?,?,2,?,?)").bind(input.cycle.get() as i64).bind(input.interest.get() as i64).bind(input.revision as i64).bind(input.purpose.stored()).bind(i64::from(limit.get())).bind(bytes).bind(now).execute(&mut *c).await?;
            if inserted.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
            let stored = read(c, scope, input.cycle)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            let expected = RecurringCyclePreferenceSnapshot {
                schema_version: 2,
                cycle: input.cycle,
                interest: current,
                binding,
                purpose: input.purpose,
                context: input.context,
                explanation,
                recorded_at: now,
            };
            if stored != expected {
                return Err(AcquisitionError::Integrity);
            }
            Ok(PreferenceOutcome::Saved(Box::new(
                RecurringCyclePreferenceSaved {
                    snapshot: stored,
                    replayed: false,
                },
            )))
        }
    }
}

fn budget(
    purpose: RecurringCyclePurpose,
    e: &DiscoveryPreferenceProfileExplanation,
) -> Result<NonZeroU32, AcquisitionError> {
    match purpose {
        RecurringCyclePurpose::Recurring => Ok(e.policy.recurring_item_limit),
        RecurringCyclePurpose::InitialBackfill => match e.policy.initial_backfill {
            InitialBackfill::Disabled => Err(AcquisitionError::InvalidRecurringPolicy),
            InitialBackfill::AllDiscovered { admission_limit }
            | InitialBackfill::MostRecentObserved {
                admission_limit, ..
            } => Ok(admission_limit),
        },
    }
}
fn lift_patch(p: taviolo_core::policy::discovery::DiscoveryPatch) -> DiscoveryPreferencePatch {
    DiscoveryPreferencePatch {
        cadence: p.cadence.map(DiscoveryCadencePreference::Interval),
        recurring_item_limit: p.recurring_item_limit,
        initial_backfill: p.initial_backfill,
        order: p.order,
    }
}
fn lift_policy(p: taviolo_core::policy::discovery::DiscoveryPolicy) -> DiscoveryPreferencePolicy {
    DiscoveryPreferencePolicy {
        cadence: DiscoveryCadencePreference::Interval(p.cadence),
        recurring_item_limit: p.recurring_item_limit,
        initial_backfill: p.initial_backfill,
        order: p.order,
    }
}
fn lift_snapshot(v: super::RecurringCyclePolicySnapshot) -> RecurringCyclePreferenceSnapshot {
    RecurringCyclePreferenceSnapshot {
        schema_version: 1,
        cycle: v.cycle,
        interest: v.interest.into(),
        binding: v.binding,
        purpose: v.purpose,
        recorded_at: v.recorded_at,
        context: RecurringInterestPreferenceContext {
            parallelism: v.context.parallelism,
            default_discovery: lift_policy(v.context.default_discovery),
            group_discovery: lift_patch(v.context.group_discovery),
            operation_discovery: lift_patch(v.context.operation_discovery),
            discovery_bounds: DiscoveryPreferenceBounds {
                discovery: v.context.discovery_bounds,
                calendar_allowed: false,
            },
        },
        explanation: DiscoveryPreferenceProfileExplanation {
            snapshot: v.explanation.snapshot.into(),
            parallelism: v.explanation.parallelism,
            policy: lift_policy(v.explanation.policy),
            bounds: DiscoveryPreferenceBounds {
                discovery: v.explanation.bounds,
                calendar_allowed: false,
            },
            origins: v.explanation.origins,
            lineage: v.explanation.lineage,
        },
    }
}

#[cfg(test)]
mod transaction_tests {
    use super::*;
    use crate::persistence::{
        StateAuthority,
        acquisitions::{DiscoveryCycleKey, DiscoverySourceIdentifier, DiscoverySourceNamespace},
        local_authority::{ProvisioningKey, provision_local_scope},
        local_profiles::{ProfileKey, ProfileParent, ProfileResolutionContext},
        recurring_interests::{RecurringInterestKey, RecurringInterestPreferenceInput},
        store::StoreOwner,
    };
    use sqlx::{ConnectOptions, Connection};
    use std::num::NonZeroU16;
    use taviolo_core::{
        policy::discovery::{
            CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryCadencePreference,
            DiscoveryPreferenceBounds, DiscoveryPreferencePatch, DiscoveryPreferencePolicy,
        },
        security::Action,
        subscriptions::intervals::IntervalCatchUp,
    };
    #[test]
    fn whole_cadence_policy_source_pin_and_all_rows_share_the_held_transaction_and_rollback_together()
     {
        let root = tempfile::tempdir().unwrap();
        let owner_scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("held-cycle-policy").unwrap(),
        )
        .unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let input = rt.block_on(async {
            let c = owner.client();
            c.grant_local_action(
                owner_scope.principal,
                owner_scope.library,
                Action::CreateJob,
            )
            .await
            .unwrap();
            let profile = ProfileParent {
                key: ProfileKey::parse("held-cycle-profile").unwrap(),
                revision: 1,
            };
            c.revise_local_profile(owner_scope.library, &profile.key, 0, 4)
                .await
                .unwrap();
            let source = c
                .register_discovery_source(
                    owner_scope.principal,
                    owner_scope.library,
                    true,
                    &DiscoverySourceNamespace::parse("held-cycle-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("held-cycle-source").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            let interest = c
                .revise_recurring_interest_preferences(
                    owner_scope.principal,
                    owner_scope.library,
                    true,
                    &RecurringInterestKey::parse("held-cycle-interest").unwrap(),
                    0,
                    &RecurringInterestPreferenceInput {
                        source,
                        profile,
                        enabled: true,
                        discovery: DiscoveryPreferencePatch {
                            cadence: Some(DiscoveryCadencePreference::Calendar(
                                taviolo_core::subscriptions::calendars::CalendarDefinition {
                                    anchor: taviolo_core::subscriptions::calendars::CalendarDate::new(2027,2,28).unwrap(),
                                    time: taviolo_core::subscriptions::calendars::CalendarTime::new(1,30,0).unwrap(),
                                    cadence: taviolo_core::subscriptions::calendars::CalendarCadence::Daily { every:NonZeroU16::new(2).unwrap() },
                                    zone: taviolo_core::subscriptions::calendars::CalendarZoneRef::new("Owned/Held",[17;32]).unwrap(),
                                    catch_up:taviolo_core::subscriptions::calendars::CalendarCatchUp::All,
                                    gap:taviolo_core::subscriptions::calendars::CalendarGap::Reject,
                                    fold:taviolo_core::subscriptions::calendars::CalendarFold::Both,
                                }
                            )),
                            recurring_item_limit: NonZeroU32::new(3),
                            ..DiscoveryPreferencePatch::default()
                        },
                    },
                )
                .await
                .unwrap()
                .snapshot;
            let cycle = c
                .open_discovery_cycle(
                    owner_scope.principal,
                    owner_scope.library,
                    true,
                    &DiscoveryCycleKey::parse("held-policy-cycle").unwrap(),
                    NonZeroU32::new(3).unwrap(),
                )
                .await
                .unwrap()
                .cycle;
            owner.shutdown().await.unwrap();
            RecurringCyclePreferenceInput {
                cycle: cycle.id,
                interest: interest.interest.id,
                revision: 1,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: RecurringInterestPreferenceContext {
                    parallelism: ProfileResolutionContext {
                        default_parallelism: 2,
                        group_parallelism: None,
                        operation_parallelism: None,
                        operator_ceiling: 8,
                    },
                    default_discovery: DiscoveryPreferencePolicy {
                        cadence: DiscoveryCadencePreference::Interval(DiscoveryCadence {
                            interval_seconds: NonZeroU32::new(300).unwrap(),
                            catch_up: IntervalCatchUp::All,
                        }),
                        recurring_item_limit: NonZeroU32::new(8).unwrap(),
                        initial_backfill: InitialBackfill::Disabled,
                        order: CandidateOrder::OldestObserved,
                    },
                    group_discovery: DiscoveryPreferencePatch::default(),
                    operation_discovery: DiscoveryPreferencePatch::default(),
                    discovery_bounds: DiscoveryPreferenceBounds {
                        calendar_allowed: true,
                        discovery: DiscoveryBounds {
                            minimum_interval_seconds: NonZeroU32::new(30).unwrap(),
                            max_recurring_items: 16,
                            max_backfill_admissions: 4,
                            max_recent_selection: 64,
                        },
                    },
                },
            }
        });
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        rt.block_on(async {
 let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();let before=crate::persistence::native46_cycle_fixture::rows(&mut c).await;let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();let scope=Scope::new(owner_scope.principal,owner_scope.library,true).unwrap();let saved=match apply(&mut tx,PreferenceOperation::Bind{scope,input:Box::new(input.clone())}).await.unwrap(){PreferenceOutcome::Saved(v)=>*v,_=>panic!("unexpected held policy outcome")};let copied=match apply(&mut tx,PreferenceOperation::Inspect{scope,cycle:input.cycle}).await.unwrap(){PreferenceOutcome::Record(Some(v))=>*v,_=>panic!("missing uncommitted policy")};assert_eq!(copied,saved.snapshot);assert_eq!(copied.schema_version,2);assert!(matches!(copied.explanation.policy.cadence,DiscoveryCadencePreference::Calendar(_)));assert_eq!(copied.explanation.snapshot.schema_version,1);let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_cycle_policies),(SELECT count(*) FROM discovery_cycle_sources)").fetch_one(&mut *tx).await.unwrap();assert_eq!(counts,(1,1));assert!(StateAuthority::try_acquire(root.path()).is_err());tx.rollback().await.unwrap();assert_eq!(crate::persistence::native46_cycle_fixture::rows(&mut c).await,before);c.close().await.unwrap();});
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        rt.block_on(async {
            let c = owner.client();
            assert_eq!(
                c.inspect_recurring_cycle_preferences(
                    owner_scope.principal,
                    owner_scope.library,
                    true,
                    input.cycle
                )
                .await
                .unwrap(),
                None
            );
            assert_eq!(
                c.inspect_discovery_cycle_source(
                    owner_scope.principal,
                    owner_scope.library,
                    true,
                    input.cycle
                )
                .await
                .unwrap(),
                None
            );
            assert_eq!(
                c.inspect_discovery_cycle(
                    owner_scope.principal,
                    owner_scope.library,
                    true,
                    input.cycle
                )
                .await
                .unwrap()
                .unwrap()
                .admitted,
                0
            );
            owner.shutdown().await.unwrap();
        });
        assert!(!root.path().join("acquisition.key").exists());
    }
}
