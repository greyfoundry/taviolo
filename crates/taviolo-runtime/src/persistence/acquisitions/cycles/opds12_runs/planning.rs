//! Direct typed composition on the caller-held acquisition connection.
use super::super::{intervals, recurring_policy, sources::opds12_configuration as configuration};
use super::*;
use crate::persistence::recurring_interests::{
    self, InterestOperation, InterestOutcome, RecurringInterestSnapshot,
};

pub(super) async fn current(
    c: &mut SqliteConnection,
    scope: Scope,
    id: RecurringInterestId,
) -> Result<RecurringInterestSnapshot, AcquisitionError> {
    let op = InterestOperation::current(scope.principal, scope.library, scope.permits, id)
        .map_err(recurring_policy::interest_error)?;
    match recurring_interests::apply_on_connection(c, op)
        .await
        .map_err(recurring_policy::interest_error)?
    {
        InterestOutcome::Snapshot(Some(v)) => Ok(v),
        _ => Err(AcquisitionError::Opds12RunNotFound),
    }
}
pub(super) async fn binding(
    c: &mut SqliteConnection,
    scope: Scope,
    id: RecurringInterestId,
) -> Result<Option<RecurringOpds12ScheduleBinding>, AcquisitionError> {
    let row: Option<(i64,i64,i64)> = sqlx::query_as("SELECT b.schedule_id,b.source_id,b.recorded_at FROM recurring_opds12_schedule_bindings b JOIN recurring_interests i ON i.id=b.interest_id WHERE i.id=? AND i.principal_id=? AND i.library_id=?")
        .bind(id.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    row.map(|(schedule, source, recorded_at)| {
        if recorded_at < 0 {
            return Err(AcquisitionError::Integrity);
        }
        Ok(RecurringOpds12ScheduleBinding {
            interest: id,
            schedule: IntervalScheduleId::from_u64(schedule as u64)?,
            source: DiscoverySourceId::from_u64(source as u64)?,
            recorded_at,
        })
    })
    .transpose()
}
pub(super) async fn bind(
    c: &mut SqliteConnection,
    scope: Scope,
    id: RecurringInterestId,
    schedule: IntervalScheduleId,
) -> Result<RecurringOpds12ScheduleBound, AcquisitionError> {
    if let Some(binding) = binding(c, scope, id).await? {
        if binding.schedule != schedule {
            return Err(AcquisitionError::Opds12RunConflict);
        }
        return Ok(RecurringOpds12ScheduleBound {
            binding,
            replayed: true,
        });
    }
    if super::super::calendar_sources::interest_used(c, id).await? {
        return Err(AcquisitionError::Opds12RunConflict);
    }
    let interest = current(c, scope, id).await?;
    let head: Option<i64> = sqlx::query_scalar("SELECT head_revision FROM interval_schedules WHERE id=? AND principal_id=? AND library_id=?")
        .bind(schedule.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    if head.is_none_or(|v| v <= 0) {
        return Err(AcquisitionError::Opds12RunNotFound);
    }
    let used:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM interval_occurrences WHERE schedule_id=?) OR EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings WHERE schedule_id=?) OR EXISTS(SELECT 1 FROM recurring_feed_schedule_bindings WHERE schedule_id=? OR interest_id=?) OR EXISTS(SELECT 1 FROM recurring_opds2_schedule_bindings WHERE schedule_id=? OR interest_id=?)").bind(schedule.get() as i64).bind(schedule.get() as i64).bind(schedule.get() as i64).bind(id.get() as i64).bind(schedule.get() as i64).bind(id.get() as i64).fetch_one(&mut *c).await?;
    if used {
        return Err(AcquisitionError::Opds12RunConflict);
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let inserted = sqlx::query("INSERT INTO recurring_opds12_schedule_bindings(interest_id,schedule_id,source_id,recorded_at) VALUES(?,?,?,?)")
        .bind(id.get() as i64).bind(schedule.get() as i64).bind(interest.interest.source.get() as i64).bind(now).execute(&mut *c).await?;
    let binding = binding(c, scope, id)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if inserted.rows_affected() != 1
        || binding.schedule != schedule
        || binding.source != interest.interest.source
        || binding.recorded_at != now
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(RecurringOpds12ScheduleBound {
        binding,
        replayed: false,
    })
}
async fn config(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    reference: Opds12SourceConfigurationRef,
) -> Result<Opds12SourceConfigurationRecord, AcquisitionError> {
    match configuration::apply(
        c,
        runtime,
        configuration::Opds12Operation::Inspect { scope, reference },
    )
    .await?
    {
        configuration::Opds12Outcome::Record(Some(v)) => Ok(v),
        _ => Err(AcquisitionError::Opds12RunNotFound),
    }
}
type Row = (
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    bool,
);
pub(super) async fn read(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds12RunId,
) -> Result<Option<RecurringOpds12RunRecord>, AcquisitionError> {
    let row: Option<Row> = sqlx::query_as("SELECT r.cycle_id,r.schedule_id,r.schedule_revision,r.previous_tick,r.observed_at,r.source_id,r.configuration_revision,r.adapter,r.max_attempts,r.attempts,r.not_before,r.recorded_at,r.phase,r.cancel_requested FROM recurring_opds12_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.id=? AND d.principal_id=? AND d.library_id=?")
        .bind(id.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let Some((
        cycle,
        schedule,
        revision,
        previous,
        observed,
        source,
        config_revision,
        adapter,
        max_attempts,
        attempts,
        not_before,
        recorded_at,
        phase,
        cancel_requested,
    )) = row
    else {
        return Ok(None);
    };
    let nz = |v: i64| {
        u64::try_from(v)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(AcquisitionError::Integrity)
    };
    let reference = IntervalScheduleRef {
        schedule: IntervalScheduleId::from_u64(schedule as u64)?,
        revision: nz(revision)?,
    };
    let previous = if previous == -1 {
        None
    } else {
        Some(IntervalSchedulePosition {
            reference,
            tick: u64::try_from(previous).map_err(|_| AcquisitionError::Integrity)?,
        })
    };
    let schedule = intervals::read(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let trigger = intervals::receipt(c, scope, schedule, previous, observed)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if trigger.cycle.id.get() != cycle as u64 || recorded_at < 0 {
        return Err(AcquisitionError::Integrity);
    }
    let policy = recurring_policy::read(c, scope, trigger.cycle.id)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let configuration = config(
        c,
        runtime,
        scope,
        Opds12SourceConfigurationRef {
            source: DiscoverySourceId::from_u64(source as u64)?,
            revision: nz(config_revision)?,
        },
    )
    .await?;
    if policy.binding.source != configuration.reference.source {
        return Err(AcquisitionError::Integrity);
    }
    let max_attempts = u32::try_from(max_attempts)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(AcquisitionError::Integrity)?;
    let record = RecurringOpds12RunRecord {
        mode: run_mode(c, id).await?,
        id,
        trigger,
        policy,
        configuration,
        adapter: Opds12RunAdapter::load(adapter)?,
        max_attempts,
        attempts: u32::try_from(attempts).map_err(|_| AcquisitionError::Integrity)?,
        state: leases::state(phase, cancel_requested, not_before)?,
        recorded_at,
    };
    leases::job(&record, leases::incarnation(c).await?)?;

    Ok(Some(record))
}
fn same(record: &RecurringOpds12RunRecord, input: RecurringOpds12RunInput) -> bool {
    record.trigger.occurrence.reference == input.schedule
        && record.trigger.previous == input.previous
        && record.trigger.observed_at == input.observed_at
        && record.policy.interest.revision == input.interest_revision
        && record.policy.binding.alias == input.alias
        && record.policy.context == input.context
        && record.configuration.reference == input.configuration
        && record.adapter == input.adapter
        && record.max_attempts == input.max_attempts
}
pub(super) async fn plan(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringOpds12RunInput,
) -> Result<Option<RecurringOpds12RunPlanned>, AcquisitionError> {
    plan_mode(c, runtime, scope, input, Opds12RunMode::Observe).await
}
pub(super) async fn installed_pending(c: &mut SqliteConnection) -> Result<bool, AcquisitionError> {
    let version: i64 = sqlx::query_scalar("SELECT coalesce(max(version),0) FROM _sqlx_migrations")
        .fetch_one(c)
        .await?;
    Ok(version >= 42)
}
pub(super) async fn run_mode(
    c: &mut SqliteConnection,
    id: RecurringOpds12RunId,
) -> Result<Opds12RunMode, AcquisitionError> {
    if !installed_pending(c).await? {
        return Ok(Opds12RunMode::Observe);
    }
    let mode: i64 = sqlx::query_scalar("SELECT mode FROM recurring_opds12_runs WHERE id=?")
        .bind(id.0)
        .fetch_one(c)
        .await?;
    Opds12RunMode::load(mode)
}
pub(super) async fn plan_mode(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: RecurringOpds12RunInput,
    mode: Opds12RunMode,
) -> Result<Option<RecurringOpds12RunPlanned>, AcquisitionError> {
    validate(input)?;
    let installed = installed_pending(c).await?;
    if !installed && mode != Opds12RunMode::Observe {
        return Err(AcquisitionError::Opds12RunInterface);
    }
    let original: Option<i64> = sqlx::query_scalar("SELECT r.id FROM recurring_opds12_runs r JOIN discovery_cycles d ON d.id=r.cycle_id WHERE r.schedule_id=? AND r.schedule_revision=? AND r.previous_tick=? AND d.principal_id=? AND d.library_id=?")
        .bind(input.schedule.schedule.get() as i64).bind(input.schedule.revision.get() as i64).bind(input.previous.map_or(-1,|v|v.tick as i64)).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    if let Some(id) = original {
        let record = read(c, runtime, scope, RecurringOpds12RunId(id))
            .await?
            .ok_or(AcquisitionError::Integrity)?;
        if !same(&record, input) || record.mode != mode {
            return Err(AcquisitionError::Opds12RunConflict);
        }
        return Ok(Some(RecurringOpds12RunPlanned {
            record,
            replayed: true,
        }));
    }
    let interest_id: Option<i64> = sqlx::query_scalar("SELECT b.interest_id FROM recurring_opds12_schedule_bindings b JOIN recurring_interests i ON i.id=b.interest_id WHERE b.schedule_id=? AND i.principal_id=? AND i.library_id=?")
        .bind(input.schedule.schedule.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    let interest_id = RecurringInterestId::from_u64(
        interest_id.ok_or(AcquisitionError::Opds12RunNotFound)? as u64,
    )
    .map_err(|_| AcquisitionError::Integrity)?;
    let interest = current(c, scope, interest_id).await?;
    if interest.revision != input.interest_revision {
        return Err(AcquisitionError::Opds12RunConflict);
    }
    if !interest.enabled {
        return Err(AcquisitionError::RecurringInterestDisabled);
    }
    let configuration = config(c, runtime, scope, input.configuration).await?;
    if !configuration.current || configuration.reference.source != interest.interest.source {
        return Err(AcquisitionError::Opds12RunConflict);
    }
    let op = InterestOperation::explain(
        scope.principal,
        scope.library,
        scope.permits,
        interest_id,
        input.interest_revision,
        input.context,
    )
    .map_err(recurring_policy::interest_error)?;
    let explanation = match recurring_interests::apply_on_connection(c, op)
        .await
        .map_err(recurring_policy::interest_error)?
    {
        InterestOutcome::Explanation(v) => v,
        _ => return Err(AcquisitionError::Integrity),
    };
    let schedule = intervals::read(c, scope, input.schedule)
        .await?
        .ok_or(AcquisitionError::Opds12RunNotFound)?;
    let policy = explanation.profile.policy;
    if !schedule.current
        || schedule.last != input.previous
        || schedule.policy.seconds() != policy.cadence.interval_seconds
        || schedule.policy.catch_up() != policy.cadence.catch_up
        || schedule.policy.item_limit() != policy.recurring_item_limit
    {
        return Err(AcquisitionError::Opds12RunConflict);
    }
    let Some(trigger) =
        intervals::next_for_opds12(c, scope, input.schedule, input.previous, input.observed_at)
            .await?
    else {
        return Ok(None);
    };
    if trigger.replayed {
        return Err(AcquisitionError::Opds12RunConflict);
    }
    let op = recurring_policy::RecurringOperation::Bind {
        scope,
        input: Box::new(RecurringCyclePolicyInput {
            cycle: trigger.cycle.id,
            interest: interest_id,
            revision: input.interest_revision,
            purpose: RecurringCyclePurpose::Recurring,
            alias: input.alias,
            context: input.context,
        }),
    };
    match recurring_policy::apply(c, op).await? {
        recurring_policy::RecurringOutcome::Saved(_) => {}
        _ => return Err(AcquisitionError::Integrity),
    }
    let recorded_at = time::OffsetDateTime::now_utc().unix_timestamp();
    if recorded_at < 0 {
        return Err(AcquisitionError::Clock);
    }
    let query = if installed {
        sqlx::query_scalar("INSERT INTO recurring_opds12_runs(cycle_id,schedule_id,schedule_revision,previous_tick,observed_at,source_id,configuration_revision,adapter,max_attempts,not_before,recorded_at,mode) VALUES(?,?,?,?,?,?,?,?,?,?,?,?) RETURNING id")
    } else {
        sqlx::query_scalar("INSERT INTO recurring_opds12_runs(cycle_id,schedule_id,schedule_revision,previous_tick,observed_at,source_id,configuration_revision,adapter,max_attempts,not_before,recorded_at) VALUES(?,?,?,?,?,?,?,?,?,?,?) RETURNING id")
    }.bind(trigger.cycle.id.get() as i64).bind(input.schedule.schedule.get() as i64).bind(input.schedule.revision.get() as i64).bind(input.previous.map_or(-1,|v|v.tick as i64)).bind(input.observed_at).bind(input.configuration.source.get() as i64).bind(input.configuration.revision.get() as i64).bind(input.adapter.stored()).bind(i64::from(input.max_attempts.get())).bind(trigger.occurrence.scheduled_for).bind(recorded_at);
    let query = if installed {
        query.bind(mode.stored())
    } else {
        query
    };
    let id: i64 = query.fetch_one(&mut *c).await?;
    let record = read(c, runtime, scope, RecurringOpds12RunId(id))
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if !same(&record, input) || record.mode != mode || record.recorded_at != recorded_at {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(RecurringOpds12RunPlanned {
        record,
        replayed: false,
    }))
}
