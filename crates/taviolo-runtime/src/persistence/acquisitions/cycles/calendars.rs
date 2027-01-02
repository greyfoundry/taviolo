//! Retained civil rules and bounded decisions in the existing acquisition transaction.
#[path = "calendars_codec.rs"]
mod codec;
#[cfg(test)]
#[path = "calendars_transaction_tests.rs"]
mod transaction_tests;
use super::{
    AcquisitionError, AcquisitionKey, AcquisitionOperation, AcquisitionOutcome, CycleOperation,
    CycleOutcome, DiscoveryCycleKey, DiscoveryCycleRecord, Scope,
};
use crate::{
    execution::calendar::{BundledCalendarRules, CalendarRulesSnapshotV1},
    persistence::store::{RequestError, StoreClient},
};
use sqlx::SqliteConnection;
use std::{
    fmt,
    num::{NonZeroU8, NonZeroU16, NonZeroU32, NonZeroU64},
};
use taviolo_core::{
    security::{LibraryId, PrincipalId},
    subscriptions::{
        calendars::{
            CalendarBudget, CalendarCheckpointV1, CalendarDefinition, CalendarError,
            CalendarOccurrence, CalendarPosition, CalendarSchedule, continue_due_calendars,
            plan_due_calendars, restore_calendar_checkpoint_v1,
        },
        intervals::ScheduleRevisionRef,
    },
};

/// Exact scoped retry name; no credential or source identity is implied.
#[derive(Clone)]
pub struct CalendarScheduleKey(String);
impl CalendarScheduleKey {
    /// # Errors
    /// Requires the existing1..64 case-sensitive ASCII retry-key grammar.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        AcquisitionKey::parse(value).map(|key| Self(key.0))
    }
}
impl fmt::Debug for CalendarScheduleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CalendarScheduleKey([REDACTED])")
    }
}
/// Positive database-local handle, not an authenticated wire identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarScheduleId(i64);
impl CalendarScheduleId {
    /// # Errors
    /// Requires a positive representable local signed handle.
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
pub type CalendarScheduleRef = ScheduleRevisionRef<CalendarScheduleId>;
pub type CalendarSchedulePosition = CalendarPosition<CalendarScheduleId>;

/// Complete desired policy and original retained public timezone bytes.
/// Adoption creates metadata, not future execution permission.
#[derive(Clone, PartialEq, Eq)]
pub struct CalendarPolicy {
    definition: CalendarDefinition,
    rules: CalendarRulesSnapshotV1,
    item_limit: NonZeroU32,
}
impl fmt::Debug for CalendarPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CalendarPolicy")
            .field("definition", &self.definition)
            .field("release", &self.rules.release)
            .field("tzif_bytes", &self.rules.tzif.len())
            .field("item_limit", &self.item_limit)
            .finish()
    }
}
impl CalendarPolicy {
    /// # Errors
    /// Requires a valid definition bound to the exact complete retained snapshot.
    pub fn new(
        definition: CalendarDefinition,
        rules: CalendarRulesSnapshotV1,
        item_limit: NonZeroU32,
    ) -> Result<Self, AcquisitionError> {
        if definition.zone != rules.reference {
            return Err(AcquisitionError::InvalidCalendarPolicy);
        }
        BundledCalendarRules::from_snapshot_v1(rules.clone())
            .map_err(|_| AcquisitionError::InvalidCalendarPolicy)?;
        CalendarSchedule::new(
            ScheduleRevisionRef {
                schedule: CalendarScheduleId(1),
                revision: NonZeroU64::MIN,
            },
            definition.clone(),
        )
        .map_err(|_| AcquisitionError::InvalidCalendarPolicy)?;
        Ok(Self {
            definition,
            rules,
            item_limit,
        })
    }
    #[must_use]
    pub fn definition(&self) -> &CalendarDefinition {
        &self.definition
    }
    #[must_use]
    pub fn rules(&self) -> &CalendarRulesSnapshotV1 {
        &self.rules
    }
    #[must_use]
    pub fn item_limit(&self) -> NonZeroU32 {
        self.item_limit
    }
    fn schedule(
        &self,
        reference: CalendarScheduleRef,
    ) -> Result<CalendarSchedule<CalendarScheduleId>, AcquisitionError> {
        CalendarSchedule::new(reference, self.definition.clone())
            .map_err(|_| AcquisitionError::Integrity)
    }
    fn retained_rules(&self) -> Result<BundledCalendarRules, AcquisitionError> {
        BundledCalendarRules::from_snapshot_v1(self.rules.clone())
            .map_err(|_| AcquisitionError::Integrity)
    }
}
/// Ordered durable decision, separate from the last selected civil occurrence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarDecisionPosition {
    pub reference: CalendarScheduleRef,
    pub sequence: NonZeroU64,
}
/// Exact retry body. An active search keeps its original observed cutoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarDecisionInput {
    pub schedule: CalendarScheduleRef,
    pub previous: Option<CalendarDecisionPosition>,
    pub observed_at: i64,
    pub slots: NonZeroU16,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarScheduleRecord {
    pub reference: CalendarScheduleRef,
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub policy: CalendarPolicy,
    pub last: Option<CalendarSchedulePosition>,
    pub position: Option<CalendarDecisionPosition>,
    pub checkpoint: Option<CalendarCheckpointV1<CalendarScheduleId>>,
    pub current: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarScheduleSaved {
    pub schedule: CalendarScheduleRecord,
    pub replayed: bool,
}
/// Original immutable planning metadata with current observations of its cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarDecisionReceipt {
    pub position: CalendarDecisionPosition,
    pub previous: Option<CalendarDecisionPosition>,
    pub observed_at: i64,
    pub examined_slots: u16,
    pub skipped_gap_slots: u16,
    pub skipped_month_slots: u16,
    pub coalesced_before: Option<CalendarSchedulePosition>,
    pub occurrence: Option<CalendarOccurrence<CalendarScheduleId>>,
    pub cycle: Option<DiscoveryCycleRecord>,
    pub last: Option<CalendarSchedulePosition>,
    pub checkpoint: Option<CalendarCheckpointV1<CalendarScheduleId>>,
    pub replayed: bool,
}
pub(in crate::persistence) enum CalendarOperation {
    Revise {
        scope: Scope,
        key: CalendarScheduleKey,
        expected: i64,
        policy: Box<CalendarPolicy>,
    },
    Inspect {
        scope: Scope,
        reference: CalendarScheduleRef,
    },
    Next {
        scope: Scope,
        input: CalendarDecisionInput,
    },
}
impl CalendarOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Revise { scope, .. } | Self::Inspect { scope, .. } | Self::Next { scope, .. } => {
                *scope
            }
        }
    }
}
pub(in crate::persistence) enum CalendarOutcome {
    Saved(Box<CalendarScheduleSaved>),
    Record(Option<Box<CalendarScheduleRecord>>),
    Next(Box<CalendarDecisionReceipt>),
}

fn revision(reference: CalendarScheduleRef) -> Result<i64, AcquisitionError> {
    i64::try_from(reference.revision.get()).map_err(|_| AcquisitionError::InvalidId)
}
fn reference(id: i64, rev: i64) -> Result<CalendarScheduleRef, AcquisitionError> {
    Ok(ScheduleRevisionRef {
        schedule: CalendarScheduleId::from_u64(
            u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?,
        )?,
        revision: u64::try_from(rev)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(AcquisitionError::Integrity)?,
    })
}
fn prior(input: CalendarDecisionInput) -> Result<i64, AcquisitionError> {
    if input
        .previous
        .is_some_and(|p| p.reference != input.schedule)
    {
        return Err(AcquisitionError::CalendarConflict);
    }
    input.previous.map_or(Ok(0), |p| {
        i64::try_from(p.sequence.get()).map_err(|_| AcquisitionError::InvalidId)
    })
}
fn decision_position(
    reference: CalendarScheduleRef,
    sequence: i64,
) -> Result<Option<CalendarDecisionPosition>, AcquisitionError> {
    if sequence == 0 {
        return Ok(None);
    }
    Ok(Some(CalendarDecisionPosition {
        reference,
        sequence: u64::try_from(sequence)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(AcquisitionError::Integrity)?,
    }))
}
impl StoreClient {
    /// Appends the complete immutable policy or recovers the identical historical edit.
    /// # Errors
    /// Requires current scope/grants, an exact expected revision and an identical retry body.
    pub async fn revise_calendar_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        key: &CalendarScheduleKey,
        expected_revision: u64,
        policy: CalendarPolicy,
    ) -> Result<CalendarScheduleSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        let expected = i64::try_from(expected_revision)
            .ok()
            .filter(|v| *v < i64::MAX)
            .ok_or(RequestError::Operation(AcquisitionError::InvalidId))?;
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Calendar(
                Box::new(CalendarOperation::Revise {
                    scope,
                    key: key.clone(),
                    expected,
                    policy: Box::new(policy),
                }),
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Calendar(CalendarOutcome::Saved(value))) => {
                Ok(*value)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Observes an exact revision and its bounded, verified durable planning tip.
    /// # Errors
    /// Requires current permission, a representable reference and consistent stored state.
    pub async fn inspect_calendar_schedule(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: CalendarScheduleRef,
    ) -> Result<Option<CalendarScheduleRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        revision(reference).map_err(RequestError::Operation)?;
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Calendar(
                Box::new(CalendarOperation::Inspect { scope, reference }),
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Calendar(CalendarOutcome::Record(value))) => {
                Ok(value.map(|v| *v))
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Commits one bounded decision, including empty progress, and at most one empty cycle.
    /// Retry the exact previous decision, cutoff and budget to recover a lost reply.
    /// An active search retains its original cutoff; no timer or provider effect is started.
    /// # Errors
    /// Requires current permission and exact revision/progress; a changed retry conflicts.
    pub async fn plan_next_calendar_cycle(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: CalendarDecisionInput,
    ) -> Result<CalendarDecisionReceipt, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        revision(input.schedule).map_err(RequestError::Operation)?;
        prior(input).map_err(RequestError::Operation)?;
        if input.observed_at < 0 {
            return Err(RequestError::Operation(AcquisitionError::Clock));
        }
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Calendar(
                Box::new(CalendarOperation::Next { scope, input }),
            )))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Calendar(CalendarOutcome::Next(value))) => {
                Ok(*value)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    operation: CalendarOperation,
) -> Result<CalendarOutcome, AcquisitionError> {
    match operation {
        CalendarOperation::Revise {
            scope,
            key,
            expected,
            policy,
        } => revise(c, scope, &key, expected, *policy)
            .await
            .map(|v| CalendarOutcome::Saved(Box::new(v))),
        CalendarOperation::Inspect { scope, reference } => read(c, scope, reference)
            .await
            .map(|v| CalendarOutcome::Record(v.map(Box::new))),
        CalendarOperation::Next { scope, input } => next(c, scope, input)
            .await
            .map(|v| CalendarOutcome::Next(Box::new(v))),
    }
}
type StoredRevision = (String, String, Vec<u8>, i64, i64, Option<i64>, bool);
async fn metadata(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: CalendarScheduleRef,
) -> Result<Option<(CalendarPolicy, i64, i64)>, AcquisitionError> {
    let rev = revision(reference)?;
    let raw:Option<StoredRevision>=sqlx::query_as("SELECT r.definition,r.rules_release,r.rules_tzif,r.item_limit,h.head_revision,p.last_decision,EXISTS(SELECT 1 FROM calendar_schedule_revisions x WHERE x.schedule_id=h.id AND x.revision=h.head_revision) FROM calendar_schedules h JOIN calendar_schedule_revisions r ON r.schedule_id=h.id LEFT JOIN calendar_positions p ON p.schedule_id=r.schedule_id AND p.revision=r.revision WHERE h.id=? AND h.principal_id=? AND h.library_id=? AND r.revision=?")
        .bind(reference.schedule.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(rev).fetch_optional(&mut *c).await?;
    let Some((definition, release, tzif, limit, head, tip, head_exists)) = raw else {
        return Ok(None);
    };
    if head < rev || !head_exists {
        return Err(AcquisitionError::Integrity);
    }
    let tip = tip.filter(|v| *v >= 0).ok_or(AcquisitionError::Integrity)?;
    let actual: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(sequence) FROM calendar_decisions WHERE schedule_id=? AND revision=?",
    )
    .bind(reference.schedule.0)
    .bind(rev)
    .fetch_one(&mut *c)
    .await?;
    if actual.unwrap_or(0) != tip {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some((
        codec::policy(&definition, release, tzif, limit)?,
        head,
        tip,
    )))
}
async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: CalendarScheduleRef,
) -> Result<Option<CalendarScheduleRecord>, AcquisitionError> {
    let Some((policy, head, tip)) = metadata(c, scope, reference).await? else {
        return Ok(None);
    };
    let state = if tip == 0 {
        codec::State::empty()
    } else {
        let raw = raw(c, reference, tip)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
        let receipt = verify_receipt(c, scope, reference, &policy, tip, &raw).await?;
        codec::State {
            last: receipt.last,
            checkpoint: receipt.checkpoint,
        }
    };
    Ok(Some(CalendarScheduleRecord {
        reference,
        principal: scope.principal,
        library: scope.library,
        policy,
        last: state.last,
        position: decision_position(reference, tip)?,
        checkpoint: state.checkpoint,
        current: head == revision(reference)?,
    }))
}
async fn revise(
    c: &mut SqliteConnection,
    scope: Scope,
    key: &CalendarScheduleKey,
    expected: i64,
    policy: CalendarPolicy,
) -> Result<CalendarScheduleSaved, AcquisitionError> {
    let header:Option<(i64,i64)>=sqlx::query_as("SELECT id,head_revision FROM calendar_schedules WHERE principal_id=? AND library_id=? AND schedule_key=?")
        .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&key.0).fetch_optional(&mut *c).await?;
    let target = expected.checked_add(1).ok_or(AcquisitionError::InvalidId)?;
    let id = if let Some((id, head)) = header {
        if let Some(schedule) = read(c, scope, reference(id, target)?).await? {
            if schedule.policy != policy {
                return Err(AcquisitionError::CalendarConflict);
            }
            return Ok(CalendarScheduleSaved {
                schedule,
                replayed: true,
            });
        }
        if head != expected {
            return Err(AcquisitionError::CalendarConflict);
        }
        id
    } else {
        if expected != 0 {
            return Err(AcquisitionError::CalendarConflict);
        }
        let id:Option<i64>=sqlx::query_scalar("INSERT INTO calendar_schedules(principal_id,library_id,schedule_key) VALUES(?,?,?) RETURNING id")
            .bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(&key.0).fetch_optional(&mut *c).await?;
        id.ok_or(AcquisitionError::Integrity)?
    };
    let inserted=sqlx::query("INSERT INTO calendar_schedule_revisions(schedule_id,revision,definition,rules_release,rules_tzif,item_limit) VALUES(?,?,?,?,?,?)")
        .bind(id).bind(target).bind(codec::definition(&policy)?).bind(&policy.rules.release).bind(&policy.rules.tzif)
        .bind(i64::from(policy.item_limit.get())).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let schedule = read(c, scope, reference(id, target)?)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if schedule.policy != policy || !schedule.current || schedule.position.is_some() {
        return Err(AcquisitionError::Integrity);
    }
    Ok(CalendarScheduleSaved {
        schedule,
        replayed: false,
    })
}

// Exactly one indexed row and its original selected-cycle pointer are inspected.
// No unbounded prefix replay and no client-supplied checkpoint are accepted here.
type StoredDecision = (
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    bool,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    String,
    Option<i64>,
);
struct RawDecision {
    previous: i64,
    observed: i64,
    slots: NonZeroU16,
    examined: u16,
    gaps: u16,
    months: u16,
    coalesced: bool,
    occurrence: Option<CalendarOccurrence<CalendarScheduleId>>,
    last_sequence: Option<i64>,
    state: codec::State,
    cycle_id: Option<i64>,
}
async fn raw(
    c: &mut SqliteConnection,
    reference: CalendarScheduleRef,
    sequence: i64,
) -> Result<Option<StoredDecision>, AcquisitionError> {
    Ok(sqlx::query_as("SELECT previous_sequence,observed_at,slot_budget,examined_slots,skipped_gap_slots,skipped_month_slots,coalesced,occurrence_json,tick,part,last_occurrence_sequence,state_json,cycle_id FROM calendar_decisions WHERE schedule_id=? AND revision=? AND sequence=?")
        .bind(reference.schedule.0).bind(revision(reference)?).bind(sequence).fetch_optional(c).await?)
}
fn decode(
    raw: &StoredDecision,
    reference: CalendarScheduleRef,
    policy: &CalendarPolicy,
    sequence: i64,
) -> Result<RawDecision, AcquisitionError> {
    let (
        previous,
        observed,
        slots,
        examined,
        gaps,
        months,
        coalesced,
        occurrence,
        tick,
        part,
        last_sequence,
        state,
        cycle_id,
    ) = raw;
    let positive = |v: i64| {
        u16::try_from(v)
            .ok()
            .and_then(NonZeroU16::new)
            .ok_or(AcquisitionError::Integrity)
    };
    let count = |v: i64| u16::try_from(v).map_err(|_| AcquisitionError::Integrity);
    let slots = positive(*slots)?;
    let examined = count(*examined)?;
    let gaps = count(*gaps)?;
    let months = count(*months)?;
    let occurrence = occurrence
        .as_deref()
        .map(|v| codec::read_occurrence(v, reference))
        .transpose()?;
    if *previous < 0
        || previous.checked_add(1) != Some(sequence)
        || *observed < 0
        || examined > slots.get()
        || gaps > examined
        || months > examined
        || last_sequence.is_some_and(|v| v <= 0 || v > sequence)
    {
        return Err(AcquisitionError::Integrity);
    }
    match occurrence {
        Some(o)
            if i64::try_from(o.tick).ok() == *tick
                && Some(i64::from(codec::part(o))) == *part
                && cycle_id.is_some()
                && *last_sequence == Some(sequence) => {}
        None if tick.is_none() && part.is_none() && cycle_id.is_none() && !*coalesced => {}
        _ => return Err(AcquisitionError::Integrity),
    }
    Ok(RawDecision {
        previous: *previous,
        observed: *observed,
        slots,
        examined,
        gaps,
        months,
        coalesced: *coalesced,
        occurrence,
        last_sequence: *last_sequence,
        state: codec::read_state(state, reference, policy)?,
        cycle_id: *cycle_id,
    })
}
fn cycle_key(
    reference: CalendarScheduleRef,
    sequence: i64,
) -> Result<DiscoveryCycleKey, AcquisitionError> {
    DiscoveryCycleKey::parse(&format!(
        "ca.{}.{}.{}",
        reference.schedule.get(),
        reference.revision,
        sequence
    ))
}
async fn cycle(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: CalendarScheduleRef,
    policy: &CalendarPolicy,
    sequence: i64,
    id: i64,
) -> Result<DiscoveryCycleRecord, AcquisitionError> {
    let id = super::DiscoveryCycleId::from_u64(
        u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?,
    )?;
    let cycle = super::read(c, scope, id)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let key: String = sqlx::query_scalar("SELECT cycle_key FROM discovery_cycles WHERE id=?")
        .bind(id.0)
        .fetch_one(c)
        .await?;
    if key != cycle_key(reference, sequence)?.0 || cycle.item_limit != policy.item_limit {
        return Err(AcquisitionError::Integrity);
    }
    Ok(cycle)
}
async fn validate_last(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: CalendarScheduleRef,
    policy: &CalendarPolicy,
    row: &RawDecision,
) -> Result<(), AcquisitionError> {
    match (row.last_sequence, row.state.last) {
        (None, None) => Ok(()),
        (Some(sequence), Some(last)) => {
            let stored = raw(c, reference, sequence)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            let selected = decode(&stored, reference, policy, sequence)?;
            if selected.occurrence != Some(last.occurrence) {
                return Err(AcquisitionError::Integrity);
            }
            cycle(
                c,
                scope,
                reference,
                policy,
                sequence,
                selected.cycle_id.ok_or(AcquisitionError::Integrity)?,
            )
            .await?;
            Ok(())
        }
        _ => Err(AcquisitionError::Integrity),
    }
}
async fn previous_state(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: CalendarScheduleRef,
    policy: &CalendarPolicy,
    previous: i64,
) -> Result<(codec::State, Option<i64>), AcquisitionError> {
    if previous == 0 {
        return Ok((codec::State::empty(), None));
    }
    let stored = raw(c, reference, previous)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let row = decode(&stored, reference, policy, previous)?;
    validate_last(c, scope, reference, policy, &row).await?;
    Ok((row.state, row.last_sequence))
}
fn page(
    reference: CalendarScheduleRef,
    policy: &CalendarPolicy,
    state: &codec::State,
    observed: i64,
    slots: NonZeroU16,
) -> Result<
    taviolo_core::subscriptions::calendars::CalendarPage<CalendarScheduleId>,
    AcquisitionError,
> {
    let schedule = policy.schedule(reference)?;
    let rules = policy.retained_rules()?;
    let budget = CalendarBudget {
        occurrences: NonZeroU8::MIN,
        slots,
    };
    let result = if let Some(checkpoint) = &state.checkpoint {
        if checkpoint.cutoff != observed {
            return Err(AcquisitionError::CalendarConflict);
        }
        let cursor = restore_calendar_checkpoint_v1(&schedule, &rules, checkpoint.clone())
            .map_err(|_| AcquisitionError::Integrity)?;
        continue_due_calendars(&schedule, &rules, cursor, budget)
    } else {
        plan_due_calendars(&schedule, &rules, observed, state.last, budget)
    };
    result.map_err(|error| match error {
        CalendarError::InvalidTime => AcquisitionError::Clock,
        CalendarError::GapRejected
        | CalendarError::FoldRejected
        | CalendarError::InvalidResolution => AcquisitionError::CalendarPlanningRejected,
        _ => AcquisitionError::Integrity,
    })
}
async fn verify_receipt(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: CalendarScheduleRef,
    policy: &CalendarPolicy,
    sequence: i64,
    stored: &StoredDecision,
) -> Result<CalendarDecisionReceipt, AcquisitionError> {
    let row = decode(stored, reference, policy, sequence)?;
    let (before, last_sequence) = previous_state(c, scope, reference, policy, row.previous).await?;
    let plan = page(reference, policy, &before, row.observed, row.slots)
        .map_err(|_| AcquisitionError::Integrity)?;
    let occurrence = plan.occurrences.first().copied();
    let state = codec::State {
        last: occurrence.map(|o| o.position()).or(before.last),
        checkpoint: plan.continuation.as_ref().map(|v| v.checkpoint_v1()),
    };
    if row.occurrence != occurrence
        || row.examined != plan.examined_slots
        || row.gaps != plan.skipped_gap_slots
        || row.months != plan.skipped_month_slots
        || row.coalesced != plan.coalesced_before.is_some()
        || row.state != state
        || row.last_sequence != occurrence.map(|_| sequence).or(last_sequence)
    {
        return Err(AcquisitionError::Integrity);
    }
    validate_last(c, scope, reference, policy, &row).await?;
    let cycle = if let Some(id) = row.cycle_id {
        Some(cycle(c, scope, reference, policy, sequence, id).await?)
    } else {
        None
    };
    Ok(CalendarDecisionReceipt {
        position: decision_position(reference, sequence)?.ok_or(AcquisitionError::Integrity)?,
        previous: decision_position(reference, row.previous)?,
        observed_at: row.observed,
        examined_slots: row.examined,
        skipped_gap_slots: row.gaps,
        skipped_month_slots: row.months,
        coalesced_before: plan.coalesced_before,
        occurrence,
        cycle,
        last: state.last,
        checkpoint: state.checkpoint,
        replayed: true,
    })
}
async fn next(
    c: &mut SqliteConnection,
    scope: Scope,
    input: CalendarDecisionInput,
) -> Result<CalendarDecisionReceipt, AcquisitionError> {
    let schedule = read(c, scope, input.schedule)
        .await?
        .ok_or(AcquisitionError::CalendarNotFound)?;
    let previous = prior(input)?;
    let sequence = previous.checked_add(1).ok_or(AcquisitionError::InvalidId)?;
    if let Some(stored) = raw(c, input.schedule, sequence).await? {
        let row = decode(&stored, input.schedule, &schedule.policy, sequence)?;
        if row.observed != input.observed_at || row.slots != input.slots {
            return Err(AcquisitionError::CalendarConflict);
        }
        return verify_receipt(
            c,
            scope,
            input.schedule,
            &schedule.policy,
            sequence,
            &stored,
        )
        .await;
    }
    if super::calendar_sources::schedule_used(c, input.schedule.schedule).await? {
        return Err(AcquisitionError::CalendarConflict);
    }
    if !schedule.current || schedule.position != input.previous {
        return Err(AcquisitionError::CalendarConflict);
    }
    let before = codec::State {
        last: schedule.last,
        checkpoint: schedule.checkpoint,
    };
    let plan = page(
        input.schedule,
        &schedule.policy,
        &before,
        input.observed_at,
        input.slots,
    )?;
    let occurrence = plan.occurrences.first().copied();
    let state = codec::State {
        last: occurrence.map(|o| o.position()).or(before.last),
        checkpoint: plan.continuation.as_ref().map(|v| v.checkpoint_v1()),
    };
    let (_, last_sequence) =
        previous_state(c, scope, input.schedule, &schedule.policy, previous).await?;
    let opened = if occurrence.is_some() {
        let opened = super::open_cycle(
            c,
            scope,
            &cycle_key(input.schedule, sequence)?,
            schedule.policy.item_limit,
        )
        .await?;
        if opened.replayed {
            return Err(AcquisitionError::CalendarConflict);
        }
        Some(opened)
    } else {
        None
    };
    let inserted=sqlx::query("INSERT INTO calendar_decisions(schedule_id,revision,sequence,previous_sequence,observed_at,slot_budget,examined_slots,skipped_gap_slots,skipped_month_slots,coalesced,occurrence_json,tick,part,last_occurrence_sequence,state_json,cycle_id) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(input.schedule.schedule.0).bind(revision(input.schedule)?).bind(sequence).bind(previous).bind(input.observed_at).bind(i64::from(input.slots.get()))
        .bind(i64::from(plan.examined_slots)).bind(i64::from(plan.skipped_gap_slots)).bind(i64::from(plan.skipped_month_slots)).bind(plan.coalesced_before.is_some())
        .bind(occurrence.map(codec::occurrence).transpose()?).bind(occurrence.map(|o|i64::try_from(o.tick).map_err(|_|AcquisitionError::Integrity)).transpose()?)
        .bind(occurrence.map(|o|i64::from(codec::part(o)))).bind(occurrence.map(|_|sequence).or(last_sequence)).bind(codec::state(&state)?)
        .bind(opened.as_ref().map(|o|o.cycle.id.0)).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let stored = read(c, scope, input.schedule)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if stored.position != decision_position(input.schedule, sequence)?
        || stored.last != state.last
        || stored.checkpoint != state.checkpoint
    {
        return Err(AcquisitionError::Integrity);
    }
    let raw = raw(c, input.schedule, sequence)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let mut receipt =
        verify_receipt(c, scope, input.schedule, &schedule.policy, sequence, &raw).await?;
    if receipt.cycle != opened.map(|o| o.cycle) {
        return Err(AcquisitionError::Integrity);
    }
    receipt.replayed = false;
    Ok(receipt)
}
