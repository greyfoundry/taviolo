//! Immutable source-family reservations on the existing acquisition transaction.
use super::{
    AcquisitionError, AcquisitionOperation, AcquisitionOutcome, CalendarScheduleId, CycleOperation,
    CycleOutcome, DiscoverySourceId, Scope, recurring_policy,
};
use crate::persistence::{
    recurring_interests::{
        self, InterestOperation, InterestOutcome, PreferenceOutcome as InterestPreferenceOutcome,
        RecurringInterestId,
    },
    store::{RequestError, StoreClient},
};
use sqlx::SqliteConnection;
use taviolo_core::security::{LibraryId, PrincipalId};
/// Selected configured source family, not an adapter permission or wire protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecurringCalendarSourceFamily {
    Feed,
    Opds2,
    Opds12,
}
impl RecurringCalendarSourceFamily {
    fn stored(self) -> i64 {
        match self {
            Self::Feed => 1,
            Self::Opds2 => 2,
            Self::Opds12 => 3,
        }
    }
    fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            1 => Ok(Self::Feed),
            2 => Ok(Self::Opds2),
            3 => Ok(Self::Opds12),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}
/// Original immutable ownership; policy/configuration adoption and due work are separate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringCalendarSourceBinding {
    pub interest: RecurringInterestId,
    pub schedule: CalendarScheduleId,
    pub source: DiscoverySourceId,
    pub family: RecurringCalendarSourceFamily,
    pub recorded_at: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringCalendarSourceBound {
    pub binding: RecurringCalendarSourceBinding,
    pub replayed: bool,
}
pub(in crate::persistence) enum CalendarSourceOperation {
    Bind {
        scope: Scope,
        interest: RecurringInterestId,
        schedule: CalendarScheduleId,
        family: RecurringCalendarSourceFamily,
    },
    Inspect {
        scope: Scope,
        interest: RecurringInterestId,
    },
}
impl CalendarSourceOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Bind { scope, .. } | Self::Inspect { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum CalendarSourceOutcome {
    Bound(RecurringCalendarSourceBound),
    Binding(Option<RecurringCalendarSourceBinding>),
}
impl StoreClient {
    async fn calendar_source(
        &self,
        operation: CalendarSourceOperation,
    ) -> Result<CalendarSourceOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::CalendarSource(
                operation,
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::CalendarSource(value)) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reserves one unused calendar identity for an existing interest and source family.
    /// This selects no configuration revision, creates no cycle and starts no source.
    /// # Errors
    /// Requires current scope/grants and exclusive ownership across all source families.
    /// A used manual calendar or a different reservation conflicts. Exact old retry is metadata.
    pub async fn bind_recurring_calendar_source_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
        schedule: CalendarScheduleId,
        family: RecurringCalendarSourceFamily,
    ) -> Result<RecurringCalendarSourceBound, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .calendar_source(CalendarSourceOperation::Bind {
                scope,
                interest,
                schedule,
                family,
            })
            .await?
        {
            CalendarSourceOutcome::Bound(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Observes the original source-family reservation without following desired heads.
    /// # Errors
    /// Requires current scope, CreateJob grant and the caller's operator permission.
    pub async fn inspect_recurring_calendar_source_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
    ) -> Result<Option<RecurringCalendarSourceBinding>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .calendar_source(CalendarSourceOperation::Inspect { scope, interest })
            .await?
        {
            CalendarSourceOutcome::Binding(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    interest: RecurringInterestId,
) -> Result<Option<RecurringCalendarSourceBinding>, AcquisitionError> {
    let row:Option<(i64,i64,i64,i64,i64)>=sqlx::query_as("SELECT b.schedule_id,b.source_id,b.family,b.recorded_at,i.source_id FROM recurring_calendar_source_bindings b JOIN recurring_interests i ON i.id=b.interest_id JOIN calendar_schedules s ON s.id=b.schedule_id AND s.principal_id=i.principal_id AND s.library_id=i.library_id WHERE i.id=? AND i.principal_id=? AND i.library_id=?").bind(interest.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    row.map(|(schedule, source, family, recorded_at, original)| {
        if schedule <= 0 || source <= 0 || source != original || recorded_at < 0 {
            return Err(AcquisitionError::Integrity);
        }
        Ok(RecurringCalendarSourceBinding {
            interest,
            schedule: CalendarScheduleId::from_u64(schedule as u64)?,
            source: DiscoverySourceId::from_u64(source as u64)?,
            family: RecurringCalendarSourceFamily::load(family)?,
            recorded_at,
        })
    })
    .transpose()
}
pub(super) async fn interest_used(
    c: &mut SqliteConnection,
    interest: RecurringInterestId,
) -> Result<bool, AcquisitionError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM recurring_calendar_source_bindings WHERE interest_id=?)",
    )
    .bind(interest.get() as i64)
    .fetch_one(c)
    .await?)
}
pub(super) async fn schedule_used(
    c: &mut SqliteConnection,
    schedule: CalendarScheduleId,
) -> Result<bool, AcquisitionError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM recurring_calendar_source_bindings WHERE schedule_id=?)",
    )
    .bind(schedule.get() as i64)
    .fetch_one(c)
    .await?)
}
async fn bind(
    c: &mut SqliteConnection,
    scope: Scope,
    interest: RecurringInterestId,
    schedule: CalendarScheduleId,
    family: RecurringCalendarSourceFamily,
) -> Result<RecurringCalendarSourceBound, AcquisitionError> {
    if let Some(binding) = read(c, scope, interest).await? {
        if binding.schedule != schedule || binding.family != family {
            return Err(AcquisitionError::CalendarConflict);
        }
        return Ok(RecurringCalendarSourceBound {
            binding,
            replayed: true,
        });
    }
    let op = InterestOperation::current_preferences(
        scope.principal,
        scope.library,
        scope.permits,
        interest,
    )
    .map_err(recurring_policy::interest_error)?;
    let current = match recurring_interests::apply_on_connection(c, op)
        .await
        .map_err(recurring_policy::interest_error)?
    {
        InterestOutcome::Preferences(InterestPreferenceOutcome::Snapshot(Some(value))) => value,
        _ => return Err(AcquisitionError::CalendarNotFound),
    };
    let head:Option<i64>=sqlx::query_scalar("SELECT head_revision FROM calendar_schedules WHERE id=? AND principal_id=? AND library_id=?").bind(schedule.get() as i64).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(&mut *c).await?;
    if head.is_none_or(|v| v <= 0) {
        return Err(AcquisitionError::CalendarNotFound);
    }
    let used:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_calendar_source_bindings WHERE schedule_id=?) OR EXISTS(SELECT 1 FROM calendar_decisions WHERE schedule_id=?) OR EXISTS(SELECT 1 FROM recurring_feed_schedule_bindings WHERE interest_id=?) OR EXISTS(SELECT 1 FROM recurring_opds2_schedule_bindings WHERE interest_id=?) OR EXISTS(SELECT 1 FROM recurring_opds12_schedule_bindings WHERE interest_id=?)").bind(schedule.get() as i64).bind(schedule.get() as i64).bind(interest.get() as i64).bind(interest.get() as i64).bind(interest.get() as i64).fetch_one(&mut *c).await?;
    if used {
        return Err(AcquisitionError::CalendarConflict);
    }
    let recorded_at = time::OffsetDateTime::now_utc().unix_timestamp();
    if recorded_at < 0 {
        return Err(AcquisitionError::Clock);
    }
    let result=sqlx::query("INSERT INTO recurring_calendar_source_bindings(interest_id,schedule_id,source_id,family,recorded_at) VALUES(?,?,?,?,?)").bind(interest.get() as i64).bind(schedule.get() as i64).bind(current.interest.source.get() as i64).bind(family.stored()).bind(recorded_at).execute(&mut *c).await?;
    let binding = read(c, scope, interest)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if result.rows_affected() != 1
        || binding.schedule != schedule
        || binding.source != current.interest.source
        || binding.family != family
        || binding.recorded_at != recorded_at
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(RecurringCalendarSourceBound {
        binding,
        replayed: false,
    })
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    operation: CalendarSourceOperation,
) -> Result<CalendarSourceOutcome, AcquisitionError> {
    match operation {
        CalendarSourceOperation::Bind {
            scope,
            interest,
            schedule,
            family,
        } => bind(c, scope, interest, schedule, family)
            .await
            .map(CalendarSourceOutcome::Bound),
        CalendarSourceOperation::Inspect { scope, interest } => read(c, scope, interest)
            .await
            .map(CalendarSourceOutcome::Binding),
    }
}
