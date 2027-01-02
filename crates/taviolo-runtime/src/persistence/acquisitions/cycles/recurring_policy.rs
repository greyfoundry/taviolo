//! Immutable discovery-family policy observations for an explicitly supplied cycle.
//! This is preparation for compound pending/admission, not a timer or full job plan.
mod codec;
mod preferences;
use super::{
    AcquisitionError, AcquisitionOperation, AcquisitionOutcome, CycleOperation, CycleOutcome,
    DiscoveryCycleId, DiscoveryCycleSourceInput, DiscoveryCycleSourceRecord,
    DiscoverySourceAliasRef, Scope, sources,
};
use crate::persistence::{
    local_profiles::DiscoveryProfileExplanation,
    recurring_interests::{
        self, InterestOperation, InterestOutcome, RecurringInterestContext, RecurringInterestError,
        RecurringInterestId, RecurringInterestSnapshot,
    },
    store::{RequestError, StoreClient},
};
pub use preferences::{
    RecurringCyclePreferenceInput, RecurringCyclePreferenceSaved, RecurringCyclePreferenceSnapshot,
};
use sqlx::SqliteConnection;
use std::num::NonZeroU32;
use taviolo_core::{
    policy::discovery::InitialBackfill,
    security::{LibraryId, PrincipalId},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecurringCyclePurpose {
    Recurring,
    InitialBackfill,
}
impl RecurringCyclePurpose {
    fn stored(self) -> i64 {
        match self {
            Self::Recurring => 0,
            Self::InitialBackfill => 1,
        }
    }
    fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            0 => Ok(Self::Recurring),
            1 => Ok(Self::InitialBackfill),
            _ => Err(AcquisitionError::Integrity),
        }
    }
    fn budget(self, e: &DiscoveryProfileExplanation) -> Result<NonZeroU32, AcquisitionError> {
        match self {
            Self::Recurring => Ok(e.policy.recurring_item_limit),
            Self::InitialBackfill => match e.policy.initial_backfill {
                InitialBackfill::Disabled => Err(AcquisitionError::InvalidRecurringPolicy),
                InitialBackfill::AllDiscovered { admission_limit }
                | InitialBackfill::MostRecentObserved {
                    admission_limit, ..
                } => Ok(admission_limit),
            },
        }
    }
}
/// Complete requested binding/context. Purpose selects a budget, not a due-time proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringCyclePolicyInput {
    pub cycle: DiscoveryCycleId,
    pub interest: RecurringInterestId,
    pub revision: u64,
    pub purpose: RecurringCyclePurpose,
    pub alias: Option<DiscoverySourceAliasRef>,
    pub context: RecurringInterestContext,
}
/// Recorded desired revision, actual context and explanation; never a future grant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringCyclePolicySnapshot {
    pub cycle: DiscoveryCycleId,
    pub interest: RecurringInterestSnapshot,
    pub binding: DiscoveryCycleSourceRecord,
    pub purpose: RecurringCyclePurpose,
    pub context: RecurringInterestContext,
    pub explanation: DiscoveryProfileExplanation,
    pub recorded_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringCyclePolicySaved {
    pub snapshot: RecurringCyclePolicySnapshot,
    pub replayed: bool,
}
pub(in crate::persistence) enum RecurringOperation {
    Preferences(preferences::PreferenceOperation),
    Bind {
        scope: Scope,
        input: Box<RecurringCyclePolicyInput>,
    },
    Inspect {
        scope: Scope,
        cycle: DiscoveryCycleId,
    },
}
impl RecurringOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Preferences(op) => op.scope(),
            Self::Bind { scope, .. } | Self::Inspect { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum RecurringOutcome {
    Preferences(preferences::PreferenceOutcome),
    Saved(Box<RecurringCyclePolicySaved>),
    Record(Option<Box<RecurringCyclePolicySnapshot>>),
}
impl StoreClient {
    async fn recurring_cycle_policy(
        &self,
        op: RecurringOperation,
    ) -> Result<RecurringOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Recurring(op)))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Recurring(value)) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Atomically pins actual discovery preferences and source to an empty open cycle.
    /// # Errors
    /// Requires current enabled exact interest, matching budget/scope and full bounds.
    /// Identical old receipt recovery remains metadata after later heads or closure.
    pub async fn bind_recurring_cycle_policy(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringCyclePolicyInput,
    ) -> Result<RecurringCyclePolicySaved, RequestError<AcquisitionError>> {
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
            .recurring_cycle_policy(RecurringOperation::Bind {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            RecurringOutcome::Saved(value) => Ok(*value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the original immutable policy observation without following newer heads.
    /// # Errors
    /// Requires current scope/grants and bounded compatible stored context.
    pub async fn inspect_recurring_cycle_policy(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        cycle: DiscoveryCycleId,
    ) -> Result<Option<RecurringCyclePolicySnapshot>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .recurring_cycle_policy(RecurringOperation::Inspect { scope, cycle })
            .await?
        {
            RecurringOutcome::Record(value) => Ok(value.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) fn interest_error(error: RecurringInterestError) -> AcquisitionError {
    match error {
        RecurringInterestError::Denied => AcquisitionError::Denied,
        RecurringInterestError::NotFound => AcquisitionError::RecurringPolicyNotFound,
        RecurringInterestError::Storage => AcquisitionError::Storage,
        RecurringInterestError::Integrity => AcquisitionError::Integrity,
        RecurringInterestError::OutcomeUnknown => AcquisitionError::OutcomeUnknown,
        _ => AcquisitionError::InvalidRecurringPolicy,
    }
}
async fn interest_operation(
    c: &mut SqliteConnection,
    op: Result<InterestOperation, RecurringInterestError>,
) -> Result<InterestOutcome, AcquisitionError> {
    recurring_interests::apply_on_connection(c, op.map_err(interest_error)?)
        .await
        .map_err(interest_error)
}
type Stored = (i64, i64, i64, i64, i64, i64, Option<Vec<u8>>);
pub(super) async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<RecurringCyclePolicySnapshot>, AcquisitionError> {
    let row:Option<Stored>=sqlx::query_as("SELECT p.interest_id,p.interest_revision,p.purpose,p.item_limit,p.recorded_at,p.schema_version,CASE WHEN length(p.payload) BETWEEN 1 AND 8192 THEN p.payload END FROM recurring_cycle_policies p JOIN discovery_cycles c ON c.id=p.cycle_id WHERE p.cycle_id=? AND c.principal_id=? AND c.library_id=?").bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let Some((id, revision, purpose, limit, time, schema, bytes)) = row else {
        return Ok(None);
    };
    if id <= 0 || revision <= 0 || time < 0 || schema != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let purpose = RecurringCyclePurpose::load(purpose)?;
    let (context, explanation) = codec::decode(&bytes.ok_or(AcquisitionError::Integrity)?)?;
    let id = RecurringInterestId::from_u64(id as u64).map_err(|_| AcquisitionError::Integrity)?;
    let interest = match interest_operation(
        c,
        InterestOperation::inspect(
            scope.principal,
            scope.library,
            scope.permits,
            id,
            revision as u64,
        ),
    )
    .await?
    {
        InterestOutcome::Snapshot(Some(snapshot)) => snapshot,
        _ => return Err(AcquisitionError::Integrity),
    };
    if explanation.snapshot.revision != interest.profile.revision
        || explanation.lineage.first() != Some(&interest.profile)
        || purpose
            .budget(&explanation)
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
    let current = super::read(c, scope, cycle)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if binding.source != interest.interest.source || current.item_limit.get() as i64 != limit {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(RecurringCyclePolicySnapshot {
        cycle,
        interest,
        binding,
        purpose,
        context,
        explanation,
        recorded_at: time,
    }))
}
/// Existing manual interfaces cannot create a partial history in a reserved cycle.
pub(super) async fn require_manual_cycle(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    let bound:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_cycle_policies p JOIN discovery_cycles c ON c.id=p.cycle_id WHERE p.cycle_id=? AND c.principal_id=? AND c.library_id=?)").bind(cycle.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_one(c).await?;
    if bound {
        Err(AcquisitionError::RecurringCycleInterface)
    } else {
        Ok(())
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    op: RecurringOperation,
) -> Result<RecurringOutcome, AcquisitionError> {
    match op {
        RecurringOperation::Preferences(op) => preferences::apply(c, op)
            .await
            .map(RecurringOutcome::Preferences),
        RecurringOperation::Inspect { scope, cycle } => read(c, scope, cycle)
            .await
            .map(|r| RecurringOutcome::Record(r.map(Box::new))),
        RecurringOperation::Bind { scope, input } => {
            if let Some(snapshot) = read(c, scope, input.cycle).await? {
                return if snapshot.interest.interest.id == input.interest
                    && snapshot.interest.revision == input.revision
                    && snapshot.purpose == input.purpose
                    && snapshot.binding.alias == input.alias
                    && snapshot.context == input.context
                {
                    Ok(RecurringOutcome::Saved(Box::new(
                        RecurringCyclePolicySaved {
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
                InterestOperation::current(
                    scope.principal,
                    scope.library,
                    scope.permits,
                    input.interest,
                ),
            )
            .await?
            {
                InterestOutcome::Snapshot(Some(snapshot)) => snapshot,
                _ => return Err(AcquisitionError::RecurringPolicyNotFound),
            };
            if current.revision != input.revision {
                return Err(AcquisitionError::RecurringPolicyConflict);
            }
            if !current.enabled {
                return Err(AcquisitionError::RecurringInterestDisabled);
            }
            let cycle = super::read(c, scope, input.cycle)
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
                InterestOperation::explain(
                    scope.principal,
                    scope.library,
                    scope.permits,
                    input.interest,
                    input.revision,
                    input.context,
                ),
            )
            .await?
            {
                InterestOutcome::Explanation(e) => {
                    if e.snapshot != current {
                        return Err(AcquisitionError::Integrity);
                    }
                    e.profile
                }
                _ => return Err(AcquisitionError::Integrity),
            };
            let limit = input.purpose.budget(&explanation)?;
            if cycle.item_limit != limit {
                return Err(AcquisitionError::InvalidRecurringPolicy);
            }
            let bytes = codec::encode(input.context, &explanation)?;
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
            let inserted=sqlx::query("INSERT INTO recurring_cycle_policies(cycle_id,interest_id,interest_revision,purpose,item_limit,payload,recorded_at) VALUES(?,?,?,?,?,?,?)").bind(input.cycle.get() as i64).bind(input.interest.get() as i64).bind(input.revision as i64).bind(input.purpose.stored()).bind(i64::from(limit.get())).bind(bytes).bind(now).execute(&mut *c).await?;
            if inserted.rows_affected() != 1 {
                return Err(AcquisitionError::Integrity);
            }
            let stored = read(c, scope, input.cycle)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            let expected = RecurringCyclePolicySnapshot {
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
            Ok(RecurringOutcome::Saved(Box::new(
                RecurringCyclePolicySaved {
                    snapshot: stored,
                    replayed: false,
                },
            )))
        }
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
        recurring_interests::{RecurringInterestInput, RecurringInterestKey},
        store::StoreOwner,
    };
    use sqlx::{ConnectOptions, Connection};
    use std::num::NonZeroU16;
    use taviolo_core::{
        policy::discovery::{
            CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        },
        security::Action,
        subscriptions::intervals::IntervalCatchUp,
    };
    #[test]
    fn cycle_policy_and_source_pin_use_the_callers_held_transaction_and_both_disappear_on_outer_rollback()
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
                .revise_recurring_interest(
                    owner_scope.principal,
                    owner_scope.library,
                    true,
                    &RecurringInterestKey::parse("held-cycle-interest").unwrap(),
                    0,
                    &RecurringInterestInput {
                        source,
                        profile,
                        enabled: true,
                        discovery: DiscoveryPatch {
                            recurring_item_limit: NonZeroU32::new(3),
                            ..DiscoveryPatch::default()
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
            RecurringCyclePolicyInput {
                cycle: cycle.id,
                interest: interest.interest.id,
                revision: 1,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: RecurringInterestContext {
                    parallelism: ProfileResolutionContext {
                        default_parallelism: 2,
                        group_parallelism: None,
                        operation_parallelism: None,
                        operator_ceiling: 8,
                    },
                    default_discovery: DiscoveryPolicy {
                        cadence: DiscoveryCadence {
                            interval_seconds: NonZeroU32::new(300).unwrap(),
                            catch_up: IntervalCatchUp::All,
                        },
                        recurring_item_limit: NonZeroU32::new(8).unwrap(),
                        initial_backfill: InitialBackfill::Disabled,
                        order: CandidateOrder::OldestObserved,
                    },
                    group_discovery: DiscoveryPatch::default(),
                    operation_discovery: DiscoveryPatch::default(),
                    discovery_bounds: DiscoveryBounds {
                        minimum_interval_seconds: NonZeroU32::new(30).unwrap(),
                        max_recurring_items: 16,
                        max_backfill_admissions: 4,
                        max_recent_selection: 64,
                    },
                },
            }
        });
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        rt.block_on(async {
 let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();let scope=Scope::new(owner_scope.principal,owner_scope.library,true).unwrap();let saved=match apply(&mut tx,RecurringOperation::Bind{scope,input:Box::new(input)}).await.unwrap(){RecurringOutcome::Saved(v)=>*v,_=>panic!("unexpected held policy outcome")};let copied=match apply(&mut tx,RecurringOperation::Inspect{scope,cycle:input.cycle}).await.unwrap(){RecurringOutcome::Record(Some(v))=>*v,_=>panic!("missing uncommitted policy")};assert_eq!(copied,saved.snapshot);assert_eq!(copied.explanation.snapshot.schema_version,1);let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_cycle_policies),(SELECT count(*) FROM discovery_cycle_sources)").fetch_one(&mut *tx).await.unwrap();assert_eq!(counts,(1,1));assert!(StateAuthority::try_acquire(root.path()).is_err());tx.rollback().await.unwrap();c.close().await.unwrap();});
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        rt.block_on(async {
            let c = owner.client();
            assert_eq!(
                c.inspect_recurring_cycle_policy(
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
