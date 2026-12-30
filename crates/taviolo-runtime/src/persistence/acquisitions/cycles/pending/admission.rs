//! Fixed candidate windows and the existing HTTP/cycle admission authority.
use super::*;
use taviolo_core::policy::discovery::{
    self as core_policy, CandidateOrder, DiscoveryPatch, InitialBackfill,
};
type StoredCharge = (i64, i64, i64, i64, i64, String);
pub(super) async fn read_charge(
    c: &mut SqliteConnection,
    scope: Scope,
    interest: RecurringInterestId,
    item: ContentItemId,
) -> Result<Option<RecurringItemCharge>, AcquisitionError> {
    let row:Option<StoredCharge>=sqlx::query_as("SELECT cycle_id,identity_id,observation_id,ordinal,job_id,item_key FROM recurring_item_charges WHERE interest_id=? AND item_id=?").bind(interest.get() as i64).bind(item.get() as i64).fetch_optional(&mut *c).await?;
    let Some((cycle, identity, observation, ordinal, job, stored_key)) = row else {
        return Ok(None);
    };
    let cycle =
        DiscoveryCycleId::from_u64(cycle as u64).map_err(|_| AcquisitionError::Integrity)?;
    let policy = policy(c, scope, cycle).await?;
    if policy.interest.interest.id != interest || key(item)?.0 != stored_key {
        return Err(AcquisitionError::Integrity);
    }
    let ordinal = NonZeroU32::new(u32::try_from(ordinal).map_err(|_| AcquisitionError::Integrity)?)
        .ok_or(AcquisitionError::Integrity)?;
    let job = AcquisitionId::from_u64(job as u64).map_err(|_| AcquisitionError::Integrity)?;
    if super::super::read_item(c, cycle, &key(item)?).await? != Some((ordinal, job)) {
        return Err(AcquisitionError::Integrity);
    }
    let actual_identity: i64 =
        sqlx::query_scalar("SELECT identity_id FROM recurring_observations WHERE id=?")
            .bind(observation)
            .fetch_optional(&mut *c)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
    if identity != actual_identity {
        return Err(AcquisitionError::Integrity);
    }
    let charge = RecurringItemCharge {
        interest,
        item,
        identity: SourceItemIdentityId::from_u64(identity as u64)
            .map_err(|_| AcquisitionError::Integrity)?,
        observation: observation_ref(c, observation, interest, item).await?,
        cycle,
        ordinal,
        job,
    };
    if !opds12::check_charge(c, charge).await? && !material::check_charge(c, charge).await? {
        opds::check_charge(c, charge).await?;
    }
    Ok(Some(charge))
}
pub(super) async fn insert(
    c: &mut SqliteConnection,
    input: CanonicalChargeInput,
    cycle: DiscoveryCycleId,
    ordinal: NonZeroU32,
    job: AcquisitionId,
) -> Result<(), AcquisitionError> {
    let result=sqlx::query("INSERT INTO recurring_item_charges(interest_id,item_id,identity_id,observation_id,cycle_id,item_key,ordinal,job_id) VALUES(?,?,?,?,?,?,?,?)").bind(input.interest.get() as i64).bind(input.item.get() as i64).bind(input.identity.get() as i64).bind(input.observation).bind(cycle.get() as i64).bind(key(input.item)?.0).bind(i64::from(ordinal.get())).bind(job.get() as i64).execute(c).await?;
    if result.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(())
}
pub(in crate::persistence) async fn window(
    c: &mut SqliteConnection,
    policy: &super::super::RecurringCyclePolicySnapshot,
) -> Result<(i64, i64), AcquisitionError> {
    let cycle = policy.cycle;
    let interest = policy.interest.interest.id;
    let stored: Option<(i64, i64)> = sqlx::query_as(
        "SELECT lower_position,upper_position FROM recurring_selections WHERE cycle_id=?",
    )
    .bind(cycle.get() as i64)
    .fetch_optional(&mut *c)
    .await?;
    if let Some((lower, upper)) = stored {
        if lower < 0 || upper < lower {
            return Err(AcquisitionError::Integrity);
        }
        return Ok((lower, upper));
    }
    let upper: i64 = sqlx::query_scalar(
        "SELECT coalesce(max(id),0) FROM recurring_candidates WHERE interest_id=?",
    )
    .bind(interest.get() as i64)
    .fetch_one(&mut *c)
    .await?;
    let lower = if policy.purpose == super::super::RecurringCyclePurpose::InitialBackfill {
        match policy.explanation.policy.initial_backfill{
            InitialBackfill::MostRecentObserved{selection_limit,..}=>sqlx::query_scalar("SELECT coalesce(min(id),0) FROM (SELECT id FROM recurring_candidates WHERE interest_id=? AND id<=? ORDER BY id DESC LIMIT ?)").bind(interest.get() as i64).bind(upper).bind(i64::from(selection_limit.get())).fetch_one(&mut *c).await?,
            InitialBackfill::AllDiscovered{..}=>0,
            InitialBackfill::Disabled=>return Err(AcquisitionError::Integrity),
        }
    } else {
        0
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let inserted=sqlx::query("INSERT INTO recurring_selections(cycle_id,lower_position,upper_position,recorded_at) VALUES(?,?,?,?)").bind(cycle.get() as i64).bind(lower).bind(upper).bind(now).execute(&mut *c).await?;
    let read:Option<(i64,i64,i64)>=sqlx::query_as("SELECT lower_position,upper_position,recorded_at FROM recurring_selections WHERE cycle_id=?").bind(cycle.get() as i64).fetch_optional(c).await?;
    if inserted.rows_affected() != 1 || read != Some((lower, upper, now)) {
        return Err(AcquisitionError::Integrity);
    }
    Ok((lower, upper))
}
pub(super) async fn admit(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringHttpItem,
    limits: RecurringAdmissionLimits,
) -> Result<RecurringItemAdmission, AcquisitionError> {
    admit_with_source(c, runtime, scope, input, limits, None).await
}
pub(super) async fn admit_with_source(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringHttpItem,
    limits: RecurringAdmissionLimits,
    source: Option<CanonicalSource>,
) -> Result<RecurringItemAdmission, AcquisitionError> {
    let policy = policy(c, scope, input.cycle).await?;
    let id = policy.interest.interest.id;
    if let Some(charge) = read_charge(c, scope, id, input.item).await? {
        if charge.cycle != input.cycle || charge.identity != input.identity {
            return Err(AcquisitionError::CycleConflict);
        }
        let saved = super::super::admit_owned_item(
            c,
            runtime,
            scope,
            super::super::DiscoveryHttpItem {
                cycle: input.cycle,
                item_key: key(input.item)?,
                request_key: input.request_key,
                request: input.request,
            },
            limits.max_pending,
            None,
        )
        .await?;
        if !saved.replayed || saved.record.id != charge.job || saved.ordinal != charge.ordinal {
            return Err(AcquisitionError::Integrity);
        }
        return Ok(RecurringItemAdmission {
            charge,
            record: saved.record,
            replayed: true,
        });
    }
    let current = interest(c, scope, id).await?;
    if !current.enabled {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    let cycle = super::super::read(c, scope, input.cycle)
        .await?
        .ok_or(AcquisitionError::CycleNotFound)?;
    if cycle.closed {
        return Err(AcquisitionError::CycleClosed);
    }
    if cycle.admitted >= cycle.item_limit.get() {
        return Err(AcquisitionError::CycleBudgetExhausted);
    }
    core_policy::resolve_discovery_policy::<u8>(
        policy.explanation.policy,
        &[],
        None,
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        DiscoveryPatch::default(),
        limits.discovery_bounds,
    )
    .map_err(|_| AcquisitionError::InvalidRecurringPolicy)?;
    if policy.explanation.parallelism.value > limits.parallelism_ceiling {
        return Err(AcquisitionError::InvalidRecurringPolicy);
    }
    let (lower, upper) = window(c, &policy).await?;
    let query = match policy.explanation.policy.order {
        CandidateOrder::OldestObserved => {
            "SELECT k.item_id FROM recurring_candidates k WHERE k.interest_id=? AND k.eligibility=1 AND k.id>=? AND k.id<=? AND NOT EXISTS(SELECT 1 FROM recurring_item_charges a WHERE a.interest_id=k.interest_id AND a.item_id=k.item_id) ORDER BY k.id LIMIT 1"
        }
        CandidateOrder::NewestObserved => {
            "SELECT k.item_id FROM recurring_candidates k WHERE k.interest_id=? AND k.eligibility=1 AND k.id>=? AND k.id<=? AND NOT EXISTS(SELECT 1 FROM recurring_item_charges a WHERE a.interest_id=k.interest_id AND a.item_id=k.item_id) ORDER BY k.id DESC LIMIT 1"
        }
    };
    let selected: Option<i64> = sqlx::query_scalar(query)
        .bind(id.get() as i64)
        .bind(lower)
        .bind(upper)
        .fetch_optional(&mut *c)
        .await?;
    match selected {
        None => return Err(AcquisitionError::RecurringCandidateUnavailable),
        Some(item) if item != input.item.get() as i64 => {
            return Err(AcquisitionError::RecurringPolicyConflict);
        }
        _ => {}
    }
    let observation:Option<i64>=sqlx::query_scalar("SELECT h.observation_id FROM recurring_identity_heads h JOIN recurring_observations o ON o.id=h.observation_id WHERE h.interest_id=? AND h.item_id=? AND h.identity_id=? AND o.eligibility=1").bind(id.get() as i64).bind(input.item.get() as i64).bind(input.identity.get() as i64).fetch_optional(&mut *c).await?;
    let observation = observation.ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    let canonical = CanonicalChargeInput {
        interest: id,
        item: input.item,
        identity: input.identity,
        observation,
        source,
    };
    let saved = super::super::admit_owned_item(
        c,
        runtime,
        scope,
        super::super::DiscoveryHttpItem {
            cycle: input.cycle,
            item_key: key(input.item)?,
            request_key: input.request_key,
            request: input.request,
        },
        limits.max_pending,
        Some(canonical),
    )
    .await?;
    let charge = read_charge(c, scope, id, input.item)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if saved.replayed
        || charge.cycle != input.cycle
        || charge.job != saved.record.id
        || charge.ordinal != saved.ordinal
        || charge.identity != input.identity
        || charge.observation != observation_ref(c, observation, id, input.item).await?
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(RecurringItemAdmission {
        charge,
        record: saved.record,
        replayed: false,
    })
}

/// Native pending completion is derived from the same immutable candidate window as admission.
pub(in crate::persistence) async fn drained(
    c: &mut SqliteConnection,
    policy: &super::super::RecurringCyclePolicySnapshot,
) -> Result<bool, AcquisitionError> {
    let (lower, upper) = window(c, policy).await?;
    let remaining: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_candidates k WHERE k.interest_id=? AND k.eligibility=1 AND k.id>=? AND k.id<=? AND NOT EXISTS(SELECT 1 FROM recurring_item_charges a WHERE a.interest_id=k.interest_id AND a.item_id=k.item_id))")
        .bind(policy.interest.interest.id.get() as i64).bind(lower).bind(upper).fetch_one(c).await?;
    Ok(!remaining)
}
