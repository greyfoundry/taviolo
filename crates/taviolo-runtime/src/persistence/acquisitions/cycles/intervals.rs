//! Exact anchored occurrences committed through the existing cycle transaction.
use super::{
    AcquisitionError, AcquisitionKey, AcquisitionOperation, AcquisitionOutcome, CycleOperation,
    CycleOutcome, DiscoveryCycleId, DiscoveryCycleKey, DiscoveryCycleRecord, Scope,
};
use crate::persistence::store::{RequestError, StoreClient};
use sqlx::SqliteConnection;
use std::{
    fmt,
    num::{NonZeroU32, NonZeroU64},
};
pub use taviolo_core::subscriptions::intervals::IntervalCatchUp;
use taviolo_core::{
    security::{LibraryId, PrincipalId},
    subscriptions::intervals::{
        IntervalOccurrence, IntervalPosition, IntervalSchedule, ScheduleRevisionRef,
        plan_due_intervals,
    },
};

/// Bounded scoped retry key; neither a source identity nor a credential.
#[derive(Clone)]
pub struct IntervalScheduleKey(String);
impl IntervalScheduleKey {
    /// # Errors
    /// Requires the existing1..64 case-sensitive ASCII retry-key grammar.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        AcquisitionKey::parse(value).map(|key| Self(key.0))
    }
}
impl fmt::Debug for IntervalScheduleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("IntervalScheduleKey([REDACTED])")
    }
}
/// Positive database-local handle, not an authenticated wire identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalScheduleId(i64);
impl IntervalScheduleId {
    /// # Errors
    /// Rejects zero and handles outside the positive local signed domain.
    pub fn from_u64(value: u64) -> Result<Self, AcquisitionError> {
        i64::try_from(value)
            .ok()
            .filter(|v| *v > 0)
            .map(Self)
            .ok_or(AcquisitionError::InvalidId)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
pub type IntervalScheduleRef = ScheduleRevisionRef<IntervalScheduleId>;
pub type IntervalSchedulePosition = IntervalPosition<IntervalScheduleId>;
/// Frozen desired interval policy, separate from future effect permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalPolicy {
    anchor: i64,
    seconds: NonZeroU32,
    catch_up: IntervalCatchUp,
    item_limit: NonZeroU32,
}
impl IntervalPolicy {
    /// # Errors
    /// Rejects a negative anchor; all bounds are explicit and positive.
    pub fn new(
        anchor: i64,
        seconds: NonZeroU32,
        catch_up: IntervalCatchUp,
        item_limit: NonZeroU32,
    ) -> Result<Self, AcquisitionError> {
        if anchor < 0 {
            return Err(AcquisitionError::Clock);
        }
        Ok(Self {
            anchor,
            seconds,
            catch_up,
            item_limit,
        })
    }
    #[must_use]
    pub fn anchor(self) -> i64 {
        self.anchor
    }
    #[must_use]
    pub fn seconds(self) -> NonZeroU32 {
        self.seconds
    }
    #[must_use]
    pub fn catch_up(self) -> IntervalCatchUp {
        self.catch_up
    }
    #[must_use]
    pub fn item_limit(self) -> NonZeroU32 {
        self.item_limit
    }
    fn schedule(
        self,
        reference: IntervalScheduleRef,
    ) -> Result<IntervalSchedule<IntervalScheduleId>, AcquisitionError> {
        IntervalSchedule::new(reference, self.anchor, self.seconds, self.catch_up)
            .map_err(|_| AcquisitionError::Integrity)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalScheduleRecord {
    pub reference: IntervalScheduleRef,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub policy: IntervalPolicy,
    pub last: Option<IntervalSchedulePosition>,
    pub current: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalScheduleSaved {
    pub schedule: IntervalScheduleRecord,
    pub replayed: bool,
}
/// One immutable successor binding with current metadata for its original cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalCycleReceipt {
    pub occurrence: IntervalOccurrence<IntervalScheduleId>,
    pub previous: Option<IntervalSchedulePosition>,
    pub observed_at: i64,
    pub skipped_due: u64,
    pub cycle: DiscoveryCycleRecord,
    pub replayed: bool,
}
pub(in crate::persistence) enum IntervalOperation {
    Revise {
        scope: Scope,
        key: IntervalScheduleKey,
        expected: i64,
        policy: IntervalPolicy,
    },
    Inspect {
        scope: Scope,
        reference: IntervalScheduleRef,
    },
    Next {
        scope: Scope,
        reference: IntervalScheduleRef,
        previous: Option<IntervalSchedulePosition>,
        observed_at: i64,
    },
}
impl IntervalOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Revise { scope, .. } | Self::Inspect { scope, .. } | Self::Next { scope, .. } => {
                *scope
            }
        }
    }
}
pub(in crate::persistence) enum IntervalOutcome {
    Saved(IntervalScheduleSaved),
    Record(Option<IntervalScheduleRecord>),
    Next(Option<IntervalCycleReceipt>),
}
fn revision(reference: IntervalScheduleRef) -> Result<i64, AcquisitionError> {
    i64::try_from(reference.revision.get()).map_err(|_| AcquisitionError::InvalidId)
}
fn prior(previous: Option<IntervalSchedulePosition>) -> Result<i64, AcquisitionError> {
    previous.map_or(Ok(-1), |p| {
        i64::try_from(p.tick).map_err(|_| AcquisitionError::InvalidId)
    })
}
fn position(
    reference: IntervalScheduleRef,
    tick: i64,
) -> Result<Option<IntervalSchedulePosition>, AcquisitionError> {
    match tick {
        -1 => Ok(None),
        0.. => Ok(Some(IntervalPosition {
            reference,
            tick: tick as u64,
        })),
        _ => Err(AcquisitionError::Integrity),
    }
}
impl StoreClient {
    /// Appends an exact immutable revision or recovers the same historical edit.
    ///
    /// # Errors
    /// Requires current scope/grant, exact expected head and identical retry body.
    pub async fn revise_interval_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: &IntervalScheduleKey,
        expected_revision: u64,
        policy: IntervalPolicy,
    ) -> Result<IntervalScheduleSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        let expected = i64::try_from(expected_revision)
            .ok()
            .filter(|n| *n < i64::MAX)
            .ok_or(RequestError::Operation(AcquisitionError::InvalidId))?;
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Interval(
                IntervalOperation::Revise {
                    scope,
                    key: key.clone(),
                    expected,
                    policy,
                },
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Interval(IntervalOutcome::Saved(value))) => {
                Ok(value)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Observes an exact revision and its last committed occurrence, without sources.
    ///
    /// # Errors
    /// Requires current permission, representable reference and valid stored state.
    pub async fn inspect_interval_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: IntervalScheduleRef,
    ) -> Result<Option<IntervalScheduleRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        revision(reference).map_err(RequestError::Operation)?;
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Interval(
                IntervalOperation::Inspect { scope, reference },
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Interval(IntervalOutcome::Record(value))) => {
                Ok(value)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Commits at most one due core-selected occurrence, cycle and planning position.
    /// Retry the same revision/previous/cutoff to recover an unobserved commit.
    /// No due occurrence returns None without changing progress or starting effects.
    ///
    /// # Errors
    /// Current permission always applies. New planning requires current exact head
    /// and position; changed retry input conflicts, even if a past reply was lost.
    pub async fn plan_next_interval_cycle(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: IntervalScheduleRef,
        previous: Option<IntervalSchedulePosition>,
        observed_at: i64,
    ) -> Result<Option<IntervalCycleReceipt>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        revision(reference).map_err(RequestError::Operation)?;
        prior(previous).map_err(RequestError::Operation)?;
        if previous.is_some_and(|p| p.reference != reference) {
            return Err(RequestError::Operation(AcquisitionError::IntervalConflict));
        }
        if observed_at < 0 {
            return Err(RequestError::Operation(AcquisitionError::Clock));
        }
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Interval(
                IntervalOperation::Next {
                    scope,
                    reference,
                    previous,
                    observed_at,
                },
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Interval(IntervalOutcome::Next(value))) => {
                Ok(value)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
type StoredIntervalRevision = (i64, i64, i64, i64, i64, Option<i64>, bool);

pub(super) async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: IntervalScheduleRef,
) -> Result<Option<IntervalScheduleRecord>, AcquisitionError> {
    let rev = revision(reference)?;
    let raw: Option<StoredIntervalRevision>=sqlx::query_as("SELECT r.anchor,r.seconds,r.catch_up,r.item_limit,h.head_revision,p.last_tick,EXISTS(SELECT 1 FROM interval_schedule_revisions x WHERE x.schedule_id=h.id AND x.revision=h.head_revision) FROM interval_schedules h JOIN interval_schedule_revisions r ON r.schedule_id=h.id LEFT JOIN interval_positions p ON p.schedule_id=r.schedule_id AND p.revision=r.revision WHERE h.id=? AND h.principal_id=? AND h.library_id=? AND r.revision=?")
        .bind(reference.schedule.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(rev).fetch_optional(&mut *c).await?;
    let Some((anchor, seconds, catch_up, limit, head, last, head_exists)) = raw else {
        return Ok(None);
    };
    if head < rev || !head_exists {
        return Err(AcquisitionError::Integrity);
    }
    let positive = |n: i64| {
        u32::try_from(n)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or(AcquisitionError::Integrity)
    };
    let catch_up = match catch_up {
        0 => IntervalCatchUp::All,
        1 => IntervalCatchUp::Latest,
        _ => return Err(AcquisitionError::Integrity),
    };
    let policy = IntervalPolicy::new(anchor, positive(seconds)?, catch_up, positive(limit)?)
        .map_err(|_| AcquisitionError::Integrity)?;
    let last = last.ok_or(AcquisitionError::Integrity)?;
    let actual: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(tick) FROM interval_occurrences WHERE schedule_id=? AND revision=?",
    )
    .bind(reference.schedule.0)
    .bind(rev)
    .fetch_one(&mut *c)
    .await?;
    if actual.unwrap_or(-1) != last {
        return Err(AcquisitionError::Integrity);
    }
    let record = IntervalScheduleRecord {
        reference,
        principal: scope.principal,
        library: scope.library,
        policy,
        last: position(reference, last)?,
        current: head == rev,
    };
    // Validate the current position against its actual committed cycle binding.
    // This checks one indexed tip, not an unbounded traversal of prior history.
    if let Some(last) = record.last {
        let tip: Option<(i64, i64)> = sqlx::query_as(
            "SELECT previous_tick,observed_at FROM interval_occurrences WHERE schedule_id=? AND revision=? AND tick=?",
        )
        .bind(reference.schedule.0)
        .bind(rev)
        .bind(i64::try_from(last.tick).map_err(|_| AcquisitionError::Integrity)?)
        .fetch_optional(&mut *c)
        .await?;
        let (previous, observed_at) = tip.ok_or(AcquisitionError::Integrity)?;
        let bound = receipt(
            c,
            scope,
            record,
            position(reference, previous)?,
            observed_at,
        )
        .await?
        .ok_or(AcquisitionError::Integrity)?;
        if bound.occurrence.tick != last.tick {
            return Err(AcquisitionError::Integrity);
        }
    }
    Ok(Some(record))
}
fn reference(id: i64, rev: i64) -> Result<IntervalScheduleRef, AcquisitionError> {
    Ok(ScheduleRevisionRef {
        schedule: IntervalScheduleId::from_u64(
            u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?,
        )?,
        revision: u64::try_from(rev)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(AcquisitionError::Integrity)?,
    })
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    operation: IntervalOperation,
) -> Result<IntervalOutcome, AcquisitionError> {
    match operation {
        IntervalOperation::Revise {
            scope,
            key,
            expected,
            policy,
        } => revise(c, scope, &key, expected, policy)
            .await
            .map(IntervalOutcome::Saved),
        IntervalOperation::Inspect { scope, reference } => {
            read(c, scope, reference).await.map(IntervalOutcome::Record)
        }
        IntervalOperation::Next {
            scope,
            reference,
            previous,
            observed_at,
        } => {
            if super::feed_runs::bound_schedule(c, reference.schedule).await? {
                return Err(AcquisitionError::FeedRunInterface);
            }
            if super::opds_runs::bound_schedule(c, scope, reference.schedule).await? {
                return Err(AcquisitionError::Opds2RunInterface);
            }
            if super::opds12_runs::bound_schedule(c, scope, reference.schedule).await? {
                return Err(AcquisitionError::Opds12RunInterface);
            }
            next(c, scope, reference, previous, observed_at)
                .await
                .map(IntervalOutcome::Next)
        }
    }
}
async fn revise(
    c: &mut SqliteConnection,
    scope: Scope,
    key: &IntervalScheduleKey,
    expected: i64,
    policy: IntervalPolicy,
) -> Result<IntervalScheduleSaved, AcquisitionError> {
    let header:Option<(i64,i64)>=sqlx::query_as("SELECT id,head_revision FROM interval_schedules WHERE principal_id=? AND library_id=? AND schedule_key=?").bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&key.0).fetch_optional(&mut *c).await?;
    let target = expected.checked_add(1).ok_or(AcquisitionError::InvalidId)?;
    let id = if let Some((id, head)) = header {
        let reference = reference(id, target)?;
        if let Some(schedule) = read(c, scope, reference).await? {
            if schedule.policy != policy {
                return Err(AcquisitionError::IntervalConflict);
            }
            return Ok(IntervalScheduleSaved {
                schedule,
                replayed: true,
            });
        }
        if head != expected {
            return Err(AcquisitionError::IntervalConflict);
        }
        id
    } else {
        if expected != 0 {
            return Err(AcquisitionError::IntervalConflict);
        }
        let id:Option<i64>=sqlx::query_scalar("INSERT INTO interval_schedules(principal_id,library_id,schedule_key) VALUES(?,?,?) RETURNING id").bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&key.0).fetch_optional(&mut *c).await?;
        id.ok_or(AcquisitionError::Integrity)?
    };
    let catch_up = match policy.catch_up {
        IntervalCatchUp::All => 0,
        IntervalCatchUp::Latest => 1,
    };
    let inserted=sqlx::query("INSERT INTO interval_schedule_revisions(schedule_id,revision,anchor,seconds,catch_up,item_limit) VALUES(?,?,?,?,?,?)")
        .bind(id).bind(target).bind(policy.anchor).bind(i64::from(policy.seconds.get())).bind(catch_up).bind(i64::from(policy.item_limit.get())).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let schedule = read(c, scope, reference(id, target)?)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if schedule.policy != policy || !schedule.current || schedule.last.is_some() {
        return Err(AcquisitionError::Integrity);
    }
    Ok(IntervalScheduleSaved {
        schedule,
        replayed: false,
    })
}
fn cycle_key(
    reference: IntervalScheduleRef,
    tick: u64,
) -> Result<DiscoveryCycleKey, AcquisitionError> {
    DiscoveryCycleKey::parse(&format!(
        "sc.{}.{}.{}",
        reference.schedule.get(),
        reference.revision,
        tick
    ))
}
pub(super) async fn receipt(
    c: &mut SqliteConnection,
    scope: Scope,
    schedule: IntervalScheduleRecord,
    previous: Option<IntervalSchedulePosition>,
    observed_at: i64,
) -> Result<Option<IntervalCycleReceipt>, AcquisitionError> {
    let raw:Option<(i64,i64,i64,i64,i64)>=sqlx::query_as("SELECT tick,observed_at,scheduled_for,skipped_due,cycle_id FROM interval_occurrences WHERE schedule_id=? AND revision=? AND previous_tick=?")
        .bind(schedule.reference.schedule.0).bind(revision(schedule.reference)?).bind(prior(previous)?).fetch_optional(&mut *c).await?;
    let Some((tick, cutoff, scheduled_for, skipped, id)) = raw else {
        return Ok(None);
    };
    if cutoff != observed_at {
        return Err(AcquisitionError::IntervalConflict);
    }
    let plan = plan_due_intervals(
        &schedule.policy.schedule(schedule.reference)?,
        cutoff,
        previous,
        std::num::NonZeroU8::MIN,
    )
    .map_err(|_| AcquisitionError::Integrity)?;
    let occurrence = plan
        .occurrences
        .first()
        .copied()
        .ok_or(AcquisitionError::Integrity)?;
    if i64::try_from(occurrence.tick).ok() != Some(tick)
        || occurrence.scheduled_for != scheduled_for
        || i64::try_from(plan.skipped_due).ok() != Some(skipped)
    {
        return Err(AcquisitionError::Integrity);
    }
    let cycle_id =
        DiscoveryCycleId::from_u64(u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?)?;
    let cycle = super::read(c, scope, cycle_id)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let key: String = sqlx::query_scalar("SELECT cycle_key FROM discovery_cycles WHERE id=?")
        .bind(id)
        .fetch_one(c)
        .await?;
    if cycle.item_limit != schedule.policy.item_limit
        || key != cycle_key(schedule.reference, occurrence.tick)?.0
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(IntervalCycleReceipt {
        occurrence,
        previous,
        observed_at: cutoff,
        skipped_due: plan.skipped_due,
        cycle,
        replayed: true,
    }))
}
async fn next(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: IntervalScheduleRef,
    previous: Option<IntervalSchedulePosition>,
    observed_at: i64,
) -> Result<Option<IntervalCycleReceipt>, AcquisitionError> {
    let schedule = read(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::IntervalNotFound)?;
    if let Some(receipt) = receipt(c, scope, schedule, previous, observed_at).await? {
        return Ok(Some(receipt));
    }
    if !schedule.current || schedule.last != previous {
        return Err(AcquisitionError::IntervalConflict);
    }
    let plan = plan_due_intervals(
        &schedule.policy.schedule(reference)?,
        observed_at,
        previous,
        std::num::NonZeroU8::MIN,
    )
    .map_err(|_| AcquisitionError::Integrity)?;
    let Some(occurrence) = plan.occurrences.first().copied() else {
        return Ok(None);
    };
    let key = cycle_key(reference, occurrence.tick)?;
    let opened = super::open_cycle(c, scope, &key, schedule.policy.item_limit).await?;
    if opened.replayed {
        return Err(AcquisitionError::IntervalConflict);
    }
    let tick = i64::try_from(occurrence.tick).map_err(|_| AcquisitionError::Integrity)?;
    let skipped = i64::try_from(plan.skipped_due).map_err(|_| AcquisitionError::Integrity)?;
    let inserted=sqlx::query("INSERT INTO interval_occurrences(schedule_id,revision,tick,previous_tick,observed_at,scheduled_for,skipped_due,cycle_id) VALUES(?,?,?,?,?,?,?,?)")
        .bind(reference.schedule.0).bind(revision(reference)?).bind(tick).bind(prior(previous)?).bind(observed_at).bind(occurrence.scheduled_for).bind(skipped).bind(opened.cycle.id.0).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let stored = read(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if stored.last
        != Some(IntervalPosition {
            reference,
            tick: occurrence.tick,
        })
    {
        return Err(AcquisitionError::Integrity);
    }
    let mut result = receipt(c, scope, stored, previous, observed_at)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if result.cycle != opened.cycle {
        return Err(AcquisitionError::Integrity);
    }
    result.replayed = false;
    Ok(Some(result))
}

pub(super) async fn next_for_feed(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: IntervalScheduleRef,
    previous: Option<IntervalSchedulePosition>,
    observed_at: i64,
) -> Result<Option<IntervalCycleReceipt>, AcquisitionError> {
    next(c, scope, reference, previous, observed_at).await
}

pub(super) async fn next_for_opds2(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: IntervalScheduleRef,
    previous: Option<IntervalSchedulePosition>,
    observed_at: i64,
) -> Result<Option<IntervalCycleReceipt>, AcquisitionError> {
    next(c, scope, reference, previous, observed_at).await
}

pub(super) async fn next_for_opds12(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: IntervalScheduleRef,
    previous: Option<IntervalSchedulePosition>,
    observed_at: i64,
) -> Result<Option<IntervalCycleReceipt>, AcquisitionError> {
    next(c, scope, reference, previous, observed_at).await
}
