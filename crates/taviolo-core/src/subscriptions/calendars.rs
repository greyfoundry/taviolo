//! Finite calendar observations with explicit civil-time policy. No clock or IO.
//!
//! A trusted rules adapter supplies anchored civil slots from one exact ruleset.
//! Runtime must bind decisions to immutable desired revisions and commit original
//! positions/cycles atomically before effects. Pages and cursors grant no authority.

use super::intervals::ScheduleRevisionRef;
use std::{
    fmt,
    num::{NonZeroU8, NonZeroU16},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CalendarDate {
    year: u16,
    month: u8,
    day: u8,
}

impl CalendarDate {
    /// # Errors
    /// Rejects invalid Gregorian dates and years outside1970–9999.
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, CalendarError> {
        if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
            return Err(CalendarError::InvalidDefinition);
        }
        let value = Self { year, month, day };
        if day == 0 || day > value.days_in_month() {
            return Err(CalendarError::InvalidDefinition);
        }
        Ok(value)
    }
    #[must_use]
    pub fn year(self) -> u16 {
        self.year
    }
    #[must_use]
    pub fn month(self) -> u8 {
        self.month
    }
    #[must_use]
    pub fn day(self) -> u8 {
        self.day
    }
    fn days_in_month(self) -> u8 {
        match self.month {
            4 | 6 | 9 | 11 => 30,
            2 if self.year.is_multiple_of(400)
                || (self.year.is_multiple_of(4) && !self.year.is_multiple_of(100)) =>
            {
                29
            }
            2 => 28,
            _ => 31,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarTime {
    hour: u8,
    minute: u8,
    second: u8,
}
impl CalendarTime {
    /// # Errors
    /// Requires a24-hour clock and POSIX seconds; leap-second input is refused.
    pub fn new(hour: u8, minute: u8, second: u8) -> Result<Self, CalendarError> {
        if hour > 23 || minute > 59 || second > 59 {
            return Err(CalendarError::InvalidDefinition);
        }
        Ok(Self {
            hour,
            minute,
            second,
        })
    }
    #[must_use]
    pub fn hour(self) -> u8 {
        self.hour
    }
    #[must_use]
    pub fn minute(self) -> u8 {
        self.minute
    }
    #[must_use]
    pub fn second(self) -> u8 {
        self.second
    }
}

/// Exact public zone name and immutable rules content binding, not permission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarZoneRef {
    name: String,
    fingerprint: [u8; 32],
}
impl CalendarZoneRef {
    /// # Errors
    /// Refuses empty, overlong or non-IANA-shaped names. Existence belongs to the
    /// rules adapter; this constructor performs no lookup or authentication.
    pub fn new(name: &str, fingerprint: [u8; 32]) -> Result<Self, CalendarError> {
        if name.is_empty()
            || name.len() > 128
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
            || name.split('/').any(str::is_empty)
        {
            return Err(CalendarError::InvalidDefinition);
        }
        Ok(Self {
            name: name.to_owned(),
            fingerprint,
        })
    }
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
    #[must_use]
    pub fn fingerprint(&self) -> &[u8; 32] {
        &self.fingerprint
    }
}

/// Monday is bit0; Sunday is bit6. At least one day is explicit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarWeekdays(u8);
impl CalendarWeekdays {
    /// # Errors
    /// Refuses an empty set or bits outside the seven-day week.
    pub fn new(bits: u8) -> Result<Self, CalendarError> {
        if bits == 0 || bits & 0x80 != 0 {
            return Err(CalendarError::InvalidDefinition);
        }
        Ok(Self(bits))
    }
    #[must_use]
    pub fn bits(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarMonthOverflow {
    Skip,
    LastDay,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarCadence {
    Daily {
        every: NonZeroU16,
    },
    Weekly {
        every: NonZeroU16,
        days: CalendarWeekdays,
    },
    Monthly {
        every: NonZeroU16,
        day: u8,
        missing: CalendarMonthOverflow,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarCatchUp {
    All,
    Latest,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarGap {
    Skip,
    ShiftForward,
    Reject,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarFold {
    Earlier,
    Later,
    Both,
    Reject,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarDefinition {
    pub anchor: CalendarDate,
    pub time: CalendarTime,
    pub cadence: CalendarCadence,
    pub zone: CalendarZoneRef,
    pub catch_up: CalendarCatchUp,
    pub gap: CalendarGap,
    pub fold: CalendarFold,
}
impl CalendarDefinition {
    /// Checks the civil definition without adopting a schedule or looking up rules.
    /// # Errors
    /// Refuses an invalid requested monthly day without clamping the definition.
    pub fn validate(&self) -> Result<(), CalendarError> {
        if let CalendarCadence::Monthly { day, .. } = self.cadence
            && !(1..=31).contains(&day)
        {
            return Err(CalendarError::InvalidDefinition);
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarSchedule<Id> {
    reference: ScheduleRevisionRef<Id>,
    definition: CalendarDefinition,
}
impl<Id: Copy> CalendarSchedule<Id> {
    /// # Errors
    /// Refuses an invalid requested monthly day without clamping the definition.
    pub fn new(
        reference: ScheduleRevisionRef<Id>,
        definition: CalendarDefinition,
    ) -> Result<Self, CalendarError> {
        definition.validate()?;
        Ok(Self {
            reference,
            definition,
        })
    }
    #[must_use]
    pub fn reference(&self) -> ScheduleRevisionRef<Id> {
        self.reference
    }
    #[must_use]
    pub fn definition(&self) -> &CalendarDefinition {
        &self.definition
    }
}

/// Raw timezone classification. The core chooses policy instead of library defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarResolution {
    Exact { scheduled_for: i64 },
    Gap { shifted_forward: i64 },
    Fold { earlier: i64, later: i64 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarSlot {
    /// A missing monthly day is represented by that month's real last day.
    pub date: CalendarDate,
    pub missing_month_day: bool,
    pub resolution: CalendarResolution,
}

/// Trusted, pure civil arithmetic and timezone adapter. No implicit clock/IO.
/// Slots derive from the original anchor in ascending nominal order. A fixed
/// ruleset must give identical results; it must not consult mutable system data.
pub trait CalendarRules {
    fn reference(&self) -> &CalendarZoneRef;
    /// Conservative finite upper tick at this cutoff; may include future slots.
    /// # Errors
    /// Reports unsupported timestamp/rules ranges rather than approximating.
    fn latest_possible_tick(
        &self,
        definition: &CalendarDefinition,
        now: i64,
    ) -> Result<Option<u64>, CalendarError>;
    /// Returns none only beyond the supported date domain.
    /// # Errors
    /// Reports inconsistent or unrepresentable civil resolution.
    fn resolve_slot(
        &self,
        definition: &CalendarDefinition,
        tick: u64,
    ) -> Result<Option<CalendarSlot>, CalendarError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarBudget {
    pub occurrences: NonZeroU8,
    pub slots: NonZeroU16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarResolutionKind {
    Exact,
    GapShifted,
    FoldEarlier,
    FoldLater,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarOccurrence<Id> {
    pub reference: ScheduleRevisionRef<Id>,
    pub tick: u64,
    pub date: CalendarDate,
    pub scheduled_for: i64,
    pub resolution: CalendarResolutionKind,
    pub month_clamped: bool,
}
impl<Id: Copy> CalendarOccurrence<Id> {
    #[must_use]
    pub fn position(self) -> CalendarPosition<Id> {
        CalendarPosition { occurrence: self }
    }
}
/// Original committed observation supplied by runtime, not an authorization proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarPosition<Id> {
    pub occurrence: CalendarOccurrence<Id>,
}
/// Opaque in-process cursor. Use the explicit versioned checkpoint contract for
/// persistence adapters rather than serializing this private representation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarContinuation<Id> {
    schedule: CalendarSchedule<Id>,
    cutoff: i64,
    through: u64,
    next: u64,
    part: u8,
    after: Option<(u64, usize)>,
    origin: Option<CalendarPosition<Id>>,
    backwards: bool,
}

/// Version1 planning state for a trusted persistence adapter, not permission.
///
/// Fields describe the captured search window and original committed boundary.
/// They do not prove that earlier pages were committed or searched. A runtime
/// must atomically persist this state with its original decisions/positions and
/// validate current authority separately. Never accept a client-supplied search
/// position as evidence of completed work. Byte encoding and format migration
/// belong to the runtime; this type does not define a public network document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarCheckpointV1<Id> {
    pub schedule: CalendarSchedule<Id>,
    pub cutoff: i64,
    /// Original conservative final nominal tick, revalidated on restoration.
    pub through: u64,
    /// Next nominal tick, descending only for the explicit Latest policy.
    pub next: u64,
    /// Zero for a fresh slot; one only after the first selected fold part.
    pub part: u8,
    /// The original committed boundary, not the most recently yielded row.
    pub after: Option<CalendarPosition<Id>>,
}

impl<Id: Copy> CalendarContinuation<Id> {
    #[must_use]
    pub fn checkpoint_v1(&self) -> CalendarCheckpointV1<Id> {
        CalendarCheckpointV1 {
            schedule: self.schedule.clone(),
            cutoff: self.cutoff,
            through: self.through,
            next: self.next,
            part: self.part,
            after: self.origin,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarPage<Id> {
    pub occurrences: Vec<CalendarOccurrence<Id>>,
    pub continuation: Option<CalendarContinuation<Id>>,
    pub examined_slots: u16,
    pub skipped_gap_slots: u16,
    pub skipped_month_slots: u16,
    /// Latest coalesces nominal positions before this original position. This
    /// deliberately does not invent a count of real missed occurrences.
    pub coalesced_before: Option<CalendarPosition<Id>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarError {
    InvalidDefinition,
    InvalidTime,
    InvalidPosition,
    ChangedSchedule,
    ChangedRules,
    InvalidResolution,
    InvalidCheckpoint,
    GapRejected,
    FoldRejected,
}
impl fmt::Display for CalendarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDefinition => "invalid calendar definition",
            Self::InvalidTime => "unsupported calendar time",
            Self::InvalidPosition => "inconsistent calendar position",
            Self::ChangedSchedule => "calendar definition changed; explicit replanning required",
            Self::ChangedRules => "calendar timezone rules changed; explicit replanning required",
            Self::InvalidResolution => "inconsistent calendar civil resolution",
            Self::InvalidCheckpoint => "inconsistent calendar planning checkpoint",
            Self::GapRejected => "calendar policy rejects the nonexistent civil time",
            Self::FoldRejected => "calendar policy rejects the repeated civil time",
        })
    }
}
impl std::error::Error for CalendarError {}

struct Selection<Id> {
    rows: Vec<CalendarOccurrence<Id>>,
    skipped_gap: bool,
    skipped_month: bool,
    future: bool,
}

fn select<Id: Copy>(
    schedule: &CalendarSchedule<Id>,
    slot: CalendarSlot,
    tick: u64,
    cutoff: Option<i64>,
) -> Result<Selection<Id>, CalendarError> {
    match slot.resolution {
        CalendarResolution::Exact { scheduled_for } if scheduled_for < 0 => {
            return Err(CalendarError::InvalidResolution);
        }
        CalendarResolution::Gap { shifted_forward } if shifted_forward < 0 => {
            return Err(CalendarError::InvalidResolution);
        }
        CalendarResolution::Fold { earlier, later } if earlier < 0 || earlier >= later => {
            return Err(CalendarError::InvalidResolution);
        }
        _ => {}
    }
    let mut out = Selection {
        rows: Vec::with_capacity(2),
        skipped_gap: false,
        skipped_month: false,
        future: false,
    };
    if slot.missing_month_day {
        let CalendarCadence::Monthly { day, missing, .. } = schedule.definition.cadence else {
            return Err(CalendarError::InvalidResolution);
        };
        if slot.date.day != slot.date.days_in_month() || day <= slot.date.day {
            return Err(CalendarError::InvalidResolution);
        }
        if missing == CalendarMonthOverflow::Skip {
            out.skipped_month = true;
            return Ok(out);
        }
    }
    let make = |scheduled_for, resolution| CalendarOccurrence {
        reference: schedule.reference,
        tick,
        date: slot.date,
        scheduled_for,
        resolution,
        month_clamped: slot.missing_month_day,
    };
    match slot.resolution {
        CalendarResolution::Exact { scheduled_for } => out
            .rows
            .push(make(scheduled_for, CalendarResolutionKind::Exact)),
        CalendarResolution::Gap { shifted_forward } => match schedule.definition.gap {
            CalendarGap::Skip => out.skipped_gap = true,
            CalendarGap::ShiftForward => out
                .rows
                .push(make(shifted_forward, CalendarResolutionKind::GapShifted)),
            CalendarGap::Reject if cutoff.is_some_and(|now| shifted_forward > now) => {
                out.future = true
            }
            CalendarGap::Reject => return Err(CalendarError::GapRejected),
        },
        CalendarResolution::Fold { earlier, later } => match schedule.definition.fold {
            CalendarFold::Earlier => out
                .rows
                .push(make(earlier, CalendarResolutionKind::FoldEarlier)),
            CalendarFold::Later => out
                .rows
                .push(make(later, CalendarResolutionKind::FoldLater)),
            CalendarFold::Both => {
                out.rows
                    .push(make(earlier, CalendarResolutionKind::FoldEarlier));
                out.rows
                    .push(make(later, CalendarResolutionKind::FoldLater));
            }
            CalendarFold::Reject if cutoff.is_some_and(|now| earlier > now) => out.future = true,
            CalendarFold::Reject => return Err(CalendarError::FoldRejected),
        },
    }
    Ok(out)
}

fn empty<Id>() -> CalendarPage<Id> {
    CalendarPage {
        occurrences: Vec::new(),
        continuation: None,
        examined_slots: 0,
        skipped_gap_slots: 0,
        skipped_month_slots: 0,
        coalesced_before: None,
    }
}

/// Plans a finite captured window after an original committed position. No
/// timer, durable advancement or cycle/effect permission is created here.
/// # Errors
/// Refuses changed rules/references, inconsistent positions, unsupported time,
/// malformed adapter results and ambiguities rejected by explicit policy.
pub fn plan_due_calendars<Id: Copy + Eq>(
    schedule: &CalendarSchedule<Id>,
    rules: &impl CalendarRules,
    now: i64,
    after: Option<CalendarPosition<Id>>,
    budget: CalendarBudget,
) -> Result<CalendarPage<Id>, CalendarError> {
    match initial_cursor(schedule, rules, now, after)? {
        Some(cursor) => page(schedule, rules, cursor, budget),
        None => Ok(empty()),
    }
}

fn initial_cursor<Id: Copy + Eq>(
    schedule: &CalendarSchedule<Id>,
    rules: &impl CalendarRules,
    now: i64,
    after: Option<CalendarPosition<Id>>,
) -> Result<Option<CalendarContinuation<Id>>, CalendarError> {
    if now < 0 {
        return Err(CalendarError::InvalidTime);
    }
    if rules.reference() != &schedule.definition.zone {
        return Err(CalendarError::ChangedRules);
    }
    let mut start = (0, 0);
    let mut boundary = None;
    if let Some(position) = after {
        let original = position.occurrence;
        if original.reference != schedule.reference {
            return Err(CalendarError::ChangedSchedule);
        }
        let slot = rules
            .resolve_slot(&schedule.definition, original.tick)?
            .ok_or(CalendarError::InvalidPosition)?;
        let selected = select(schedule, slot, original.tick, None)?;
        let part = selected
            .rows
            .iter()
            .position(|row| *row == original)
            .ok_or(CalendarError::InvalidPosition)?;
        boundary = Some((original.tick, part));
        start = if part + 1 < selected.rows.len() {
            // A civil fold has exactly two selected parts.
            (original.tick, 1)
        } else {
            (
                original
                    .tick
                    .checked_add(1)
                    .ok_or(CalendarError::InvalidPosition)?,
                0,
            )
        };
    }
    let Some(through) = rules.latest_possible_tick(&schedule.definition, now)? else {
        return Ok(None);
    };
    if boundary.is_some_and(|(tick, _)| tick > through) {
        return Ok(None);
    }
    let backwards = schedule.definition.catch_up == CalendarCatchUp::Latest;
    if !backwards && start.0 > through {
        return Ok(None);
    }
    Ok(Some(CalendarContinuation {
        schedule: schedule.clone(),
        cutoff: now,
        through,
        next: if backwards { through } else { start.0 },
        part: if backwards { 0 } else { start.1 },
        after: boundary,
        origin: after,
        backwards,
    }))
}

/// Restores the explicit version1 checkpoint without rescanning searched slots.
///
/// Rechecks the complete definition, exact rules, original position, captured
/// search bound and structural progress. This does not certify skipped history:
/// the trusted runtime must load an original atomically stored checkpoint, never
/// treat supplied progress as authorization or as a committed receipt.
///
/// # Errors
/// Refuses changed definitions/rules, invalid original positions, unsupported
/// cutoffs, inconsistent bounds/direction and impossible partial-fold progress.
pub fn restore_calendar_checkpoint_v1<Id: Copy + Eq>(
    schedule: &CalendarSchedule<Id>,
    rules: &impl CalendarRules,
    checkpoint: CalendarCheckpointV1<Id>,
) -> Result<CalendarContinuation<Id>, CalendarError> {
    if checkpoint.schedule != *schedule {
        return Err(CalendarError::ChangedSchedule);
    }
    let mut cursor = initial_cursor(schedule, rules, checkpoint.cutoff, checkpoint.after)?
        .ok_or(CalendarError::InvalidCheckpoint)?;
    if checkpoint.through != cursor.through
        || checkpoint.next > cursor.through
        || checkpoint.part > 1
    {
        return Err(CalendarError::InvalidCheckpoint);
    }
    if cursor.backwards {
        if checkpoint.part != 0 || cursor.after.is_some_and(|(tick, _)| checkpoint.next < tick) {
            return Err(CalendarError::InvalidCheckpoint);
        }
    } else {
        if (checkpoint.next, checkpoint.part) < (cursor.next, cursor.part) {
            return Err(CalendarError::InvalidCheckpoint);
        }
        if checkpoint.part == 1 {
            let slot = rules
                .resolve_slot(&schedule.definition, checkpoint.next)?
                .ok_or(CalendarError::InvalidCheckpoint)?;
            let selected = select(schedule, slot, checkpoint.next, Some(checkpoint.cutoff))?;
            if selected.rows.len() != 2 || selected.rows[0].scheduled_for > checkpoint.cutoff {
                return Err(CalendarError::InvalidCheckpoint);
            }
        }
    }
    cursor.next = checkpoint.next;
    cursor.part = checkpoint.part;
    Ok(cursor)
}

/// Continues the original finite cutoff with independent occurrence/slot bounds.
/// # Errors
/// Requires the same full desired definition and exact timezone rules.
pub fn continue_due_calendars<Id: Copy + Eq>(
    schedule: &CalendarSchedule<Id>,
    rules: &impl CalendarRules,
    continuation: CalendarContinuation<Id>,
    budget: CalendarBudget,
) -> Result<CalendarPage<Id>, CalendarError> {
    if continuation.schedule != *schedule {
        return Err(CalendarError::ChangedSchedule);
    }
    if rules.reference() != &schedule.definition.zone {
        return Err(CalendarError::ChangedRules);
    }
    page(schedule, rules, continuation, budget)
}

fn page<Id: Copy + Eq>(
    schedule: &CalendarSchedule<Id>,
    rules: &impl CalendarRules,
    mut cursor: CalendarContinuation<Id>,
    budget: CalendarBudget,
) -> Result<CalendarPage<Id>, CalendarError> {
    let mut out = empty();
    while out.examined_slots < budget.slots.get() && cursor.next <= cursor.through {
        if cursor.backwards && cursor.after.is_some_and(|(tick, _)| cursor.next < tick) {
            return Ok(out);
        }
        let slot = rules
            .resolve_slot(&schedule.definition, cursor.next)?
            .ok_or(CalendarError::InvalidResolution)?;
        let selected = select(schedule, slot, cursor.next, Some(cursor.cutoff))?;
        out.examined_slots += 1;
        out.skipped_gap_slots += u16::from(selected.skipped_gap);
        out.skipped_month_slots += u16::from(selected.skipped_month);
        if cursor.backwards {
            for (part, occurrence) in selected.rows.iter().enumerate().rev() {
                if cursor
                    .after
                    .is_some_and(|after| (cursor.next, part) <= after)
                {
                    return Ok(out);
                }
                if occurrence.scheduled_for <= cursor.cutoff {
                    out.occurrences.push(*occurrence);
                    out.coalesced_before = Some(occurrence.position());
                    return Ok(out);
                }
            }
            let Some(previous) = cursor.next.checked_sub(1) else {
                return Ok(out);
            };
            cursor.next = previous;
        } else {
            if selected.future {
                return Ok(out);
            }
            if usize::from(cursor.part) > selected.rows.len() {
                return Err(CalendarError::InvalidResolution);
            }
            for (part, occurrence) in selected
                .rows
                .iter()
                .enumerate()
                .skip(usize::from(cursor.part))
            {
                if occurrence.scheduled_for > cursor.cutoff {
                    return Ok(out);
                }
                out.occurrences.push(*occurrence);
                if out.occurrences.len() == usize::from(budget.occurrences.get()) {
                    if part + 1 < selected.rows.len() {
                        // Only the second part of a two-part fold can remain.
                        cursor.part = 1;
                    } else {
                        cursor.next = cursor
                            .next
                            .checked_add(1)
                            .ok_or(CalendarError::InvalidPosition)?;
                        cursor.part = 0;
                    }
                    if cursor.next <= cursor.through {
                        out.continuation = Some(cursor);
                    }
                    return Ok(out);
                }
            }
            cursor.next = cursor
                .next
                .checked_add(1)
                .ok_or(CalendarError::InvalidPosition)?;
            cursor.part = 0;
        }
    }
    if cursor.next <= cursor.through {
        out.continuation = Some(cursor);
    }
    Ok(out)
}
