//! Anchored, finite interval observations. No clock reads, timer or IO.
//!
//! Runtime must bind each exact occurrence to a durable cycle and commit its
//! planning position atomically. These values are neither permission nor a
//! receipt; calendar/timezone and source discovery rules are separate contracts.

use std::{
    fmt,
    num::{NonZeroU8, NonZeroU32, NonZeroU64},
};

/// Caller-validated scoped schedule identity and exact immutable revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduleRevisionRef<Id> {
    pub schedule: Id,
    pub revision: NonZeroU64,
}
/// Explicit catch-up choice; no implicit deployment default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntervalCatchUp {
    /// Retain missed occurrences in bounded pages with a fixed sweep cutoff.
    All,
    /// Select the latest due occurrence and explain the omitted due count.
    Latest,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalSchedule<Id> {
    reference: ScheduleRevisionRef<Id>,
    anchor: i64,
    seconds: NonZeroU32,
    catch_up: IntervalCatchUp,
}
impl<Id: Copy> IntervalSchedule<Id> {
    /// # Errors
    /// Rejects a negative anchor in the runtime's nonnegative second domain.
    pub fn new(
        reference: ScheduleRevisionRef<Id>,
        anchor: i64,
        seconds: NonZeroU32,
        catch_up: IntervalCatchUp,
    ) -> Result<Self, IntervalError> {
        if anchor < 0 {
            return Err(IntervalError::InvalidTime);
        }
        Ok(Self {
            reference,
            anchor,
            seconds,
            catch_up,
        })
    }
    #[must_use]
    pub fn reference(&self) -> ScheduleRevisionRef<Id> {
        self.reference
    }
    #[must_use]
    pub fn anchor(&self) -> i64 {
        self.anchor
    }
    #[must_use]
    pub fn seconds(&self) -> NonZeroU32 {
        self.seconds
    }
    #[must_use]
    pub fn catch_up(&self) -> IntervalCatchUp {
        self.catch_up
    }
}
/// Last durably planned tick. The adapter must establish its committed binding.
/// Restoring this observation is not authority to repeat or refund old work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalPosition<Id> {
    pub reference: ScheduleRevisionRef<Id>,
    pub tick: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalOccurrence<Id> {
    pub reference: ScheduleRevisionRef<Id>,
    pub tick: u64,
    pub scheduled_for: i64,
}
/// Scratch pagination only, distinct from a committed planning position.
/// The captured immutable schedule/cutoff cannot grow with a later clock.
/// This is no stable wire/durable encoding or authorization assertion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalContinuation<Id> {
    schedule: IntervalSchedule<Id>,
    next: u64,
    through: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntervalPage<Id> {
    /// At most255 exact occurrences, in ascending anchored tick order.
    pub occurrences: Vec<IntervalOccurrence<Id>>,
    pub skipped_due: u64,
    pub continuation: Option<IntervalContinuation<Id>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntervalError {
    InvalidTime,
    InvalidPosition,
    ChangedSchedule,
}
impl fmt::Display for IntervalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidTime => "invalid interval schedule time",
            Self::InvalidPosition => "inconsistent interval planning position",
            Self::ChangedSchedule => "interval schedule changed; explicit replanning required",
        })
    }
}
impl std::error::Error for IntervalError {}

fn scheduled_for<Id: Copy>(
    schedule: &IntervalSchedule<Id>,
    tick: u64,
) -> Result<i64, IntervalError> {
    tick.checked_mul(u64::from(schedule.seconds.get()))
        .and_then(|offset| offset.checked_add(schedule.anchor as u64))
        .and_then(|time| i64::try_from(time).ok())
        .ok_or(IntervalError::InvalidPosition)
}
fn empty<Id>() -> IntervalPage<Id> {
    IntervalPage {
        occurrences: Vec::new(),
        skipped_due: 0,
        continuation: None,
    }
}

/// Plans from the original anchor, after the supplied committed position.
/// Captures a finite due window at `now`; completion time never shifts it.
/// Clock rollback yields no new work rather than rewinding a valid position.
/// Reading a packet does not authorize advancing durable history.
///
/// # Errors
/// Rejects negative time, stale schedule references and unrepresentable prior
/// ticks. Identity, grant and committed-item checks belong to runtime.
pub fn plan_due_intervals<Id: Copy + Eq>(
    schedule: &IntervalSchedule<Id>,
    now: i64,
    after: Option<IntervalPosition<Id>>,
    limit: NonZeroU8,
) -> Result<IntervalPage<Id>, IntervalError> {
    if now < 0 {
        return Err(IntervalError::InvalidTime);
    }
    let first = if let Some(position) = after {
        if position.reference != schedule.reference {
            return Err(IntervalError::ChangedSchedule);
        }
        scheduled_for(schedule, position.tick)?;
        position
            .tick
            .checked_add(1)
            .ok_or(IntervalError::InvalidPosition)?
    } else {
        0
    };
    if now < schedule.anchor {
        return Ok(empty());
    }
    let through = (now - schedule.anchor) as u64 / u64::from(schedule.seconds.get());
    if first > through {
        return Ok(empty());
    }
    if schedule.catch_up == IntervalCatchUp::Latest {
        return Ok(IntervalPage {
            occurrences: vec![IntervalOccurrence {
                reference: schedule.reference,
                tick: through,
                scheduled_for: scheduled_for(schedule, through)?,
            }],
            skipped_due: through - first,
            continuation: None,
        });
    }
    page(schedule, first, through, limit)
}

/// Continues only the captured schedule and due cutoff, without a clock read.
///
/// # Errors
/// A changed reference or schedule body requires explicit replanning, even if
/// the caller incorrectly reused an immutable revision identity.
pub fn continue_due_intervals<Id: Copy + Eq>(
    schedule: &IntervalSchedule<Id>,
    continuation: IntervalContinuation<Id>,
    limit: NonZeroU8,
) -> Result<IntervalPage<Id>, IntervalError> {
    if continuation.schedule != *schedule {
        return Err(IntervalError::ChangedSchedule);
    }
    page(schedule, continuation.next, continuation.through, limit)
}

fn page<Id: Copy>(
    schedule: &IntervalSchedule<Id>,
    first: u64,
    through: u64,
    limit: NonZeroU8,
) -> Result<IntervalPage<Id>, IntervalError> {
    let remaining = through
        .checked_sub(first)
        .and_then(|n| n.checked_add(1))
        .ok_or(IntervalError::InvalidPosition)?;
    let count = remaining.min(u64::from(limit.get()));
    let end = first
        .checked_add(count)
        .ok_or(IntervalError::InvalidPosition)?;
    let mut occurrences = Vec::with_capacity(count as usize);
    for tick in first..end {
        occurrences.push(IntervalOccurrence {
            reference: schedule.reference,
            tick,
            scheduled_for: scheduled_for(schedule, tick)?,
        });
    }
    let continuation = (end <= through).then_some(IntervalContinuation {
        schedule: *schedule,
        next: end,
        through,
    });
    Ok(IntervalPage {
        occurrences,
        skipped_due: 0,
        continuation,
    })
}
