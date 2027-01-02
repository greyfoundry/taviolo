//! Explicit private format44 V1 fields, never a Rust-layout or network encoding.
use super::{
    AcquisitionError, CalendarCheckpointV1, CalendarOccurrence, CalendarPolicy, CalendarScheduleId,
    CalendarSchedulePosition, CalendarScheduleRef,
};
use crate::execution::calendar::CalendarRulesSnapshotV1;
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::subscriptions::calendars::{
    CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold, CalendarGap,
    CalendarMonthOverflow, CalendarResolutionKind, CalendarTime, CalendarWeekdays, CalendarZoneRef,
};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum CadenceV1 {
    Daily { every: u16 },
    Weekly { every: u16, days: u8 },
    Monthly { every: u16, day: u8, missing: u8 },
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DefinitionV1 {
    version: u8,
    year: u16,
    month: u8,
    day: u8,
    time: [u8; 3],
    cadence: CadenceV1,
    zone: String,
    fingerprint: [u8; 32],
    catch_up: u8,
    gap: u8,
    fold: u8,
}
fn integrity<T>(value: Result<T, impl std::fmt::Debug>) -> Result<T, AcquisitionError> {
    value.map_err(|_| AcquisitionError::Integrity)
}
pub(super) fn definition(policy: &CalendarPolicy) -> Result<String, AcquisitionError> {
    let d = policy.definition();
    let cadence = match d.cadence {
        CalendarCadence::Daily { every } => CadenceV1::Daily { every: every.get() },
        CalendarCadence::Weekly { every, days } => CadenceV1::Weekly {
            every: every.get(),
            days: days.bits(),
        },
        CalendarCadence::Monthly {
            every,
            day,
            missing,
        } => CadenceV1::Monthly {
            every: every.get(),
            day,
            missing: match missing {
                CalendarMonthOverflow::Skip => 0,
                CalendarMonthOverflow::LastDay => 1,
            },
        },
    };
    let value = DefinitionV1 {
        version: 1,
        year: d.anchor.year(),
        month: d.anchor.month(),
        day: d.anchor.day(),
        time: [d.time.hour(), d.time.minute(), d.time.second()],
        cadence,
        zone: d.zone.name().to_owned(),
        fingerprint: *d.zone.fingerprint(),
        catch_up: match d.catch_up {
            CalendarCatchUp::All => 0,
            CalendarCatchUp::Latest => 1,
        },
        gap: match d.gap {
            CalendarGap::Skip => 0,
            CalendarGap::ShiftForward => 1,
            CalendarGap::Reject => 2,
        },
        fold: match d.fold {
            CalendarFold::Earlier => 0,
            CalendarFold::Later => 1,
            CalendarFold::Both => 2,
            CalendarFold::Reject => 3,
        },
    };
    let text = integrity(serde_json::to_string(&value))?;
    if text.len() > 4096 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(text)
}
pub(super) fn policy(
    text: &str,
    release: String,
    tzif: Vec<u8>,
    item_limit: i64,
) -> Result<CalendarPolicy, AcquisitionError> {
    if text.len() > 4096 {
        return Err(AcquisitionError::Integrity);
    }
    let d: DefinitionV1 = integrity(serde_json::from_str(text))?;
    if d.version != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let positive = |n| NonZeroU16::new(n).ok_or(AcquisitionError::Integrity);
    let cadence = match d.cadence {
        CadenceV1::Daily { every } => CalendarCadence::Daily {
            every: positive(every)?,
        },
        CadenceV1::Weekly { every, days } => CalendarCadence::Weekly {
            every: positive(every)?,
            days: integrity(CalendarWeekdays::new(days))?,
        },
        CadenceV1::Monthly {
            every,
            day,
            missing,
        } => CalendarCadence::Monthly {
            every: positive(every)?,
            day,
            missing: match missing {
                0 => CalendarMonthOverflow::Skip,
                1 => CalendarMonthOverflow::LastDay,
                _ => return Err(AcquisitionError::Integrity),
            },
        },
    };
    let zone = integrity(CalendarZoneRef::new(&d.zone, d.fingerprint))?;
    let definition = CalendarDefinition {
        anchor: integrity(CalendarDate::new(d.year, d.month, d.day))?,
        time: integrity(CalendarTime::new(d.time[0], d.time[1], d.time[2]))?,
        cadence,
        zone: zone.clone(),
        catch_up: match d.catch_up {
            0 => CalendarCatchUp::All,
            1 => CalendarCatchUp::Latest,
            _ => return Err(AcquisitionError::Integrity),
        },
        gap: match d.gap {
            0 => CalendarGap::Skip,
            1 => CalendarGap::ShiftForward,
            2 => CalendarGap::Reject,
            _ => return Err(AcquisitionError::Integrity),
        },
        fold: match d.fold {
            0 => CalendarFold::Earlier,
            1 => CalendarFold::Later,
            2 => CalendarFold::Both,
            3 => CalendarFold::Reject,
            _ => return Err(AcquisitionError::Integrity),
        },
    };
    let limit = u32::try_from(item_limit)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(AcquisitionError::Integrity)?;
    CalendarPolicy::new(
        definition,
        CalendarRulesSnapshotV1 {
            reference: zone,
            release,
            tzif,
        },
        limit,
    )
    .map_err(|_| AcquisitionError::Integrity)
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OccurrenceV1 {
    tick: u64,
    year: u16,
    month: u8,
    day: u8,
    scheduled_for: i64,
    resolution: u8,
    month_clamped: bool,
}
impl OccurrenceV1 {
    fn from_core(o: CalendarOccurrence<CalendarScheduleId>) -> Self {
        Self {
            tick: o.tick,
            year: o.date.year(),
            month: o.date.month(),
            day: o.date.day(),
            scheduled_for: o.scheduled_for,
            resolution: match o.resolution {
                CalendarResolutionKind::Exact => 0,
                CalendarResolutionKind::GapShifted => 1,
                CalendarResolutionKind::FoldEarlier => 2,
                CalendarResolutionKind::FoldLater => 3,
            },
            month_clamped: o.month_clamped,
        }
    }
    fn into_core(
        self,
        reference: CalendarScheduleRef,
    ) -> Result<CalendarOccurrence<CalendarScheduleId>, AcquisitionError> {
        if self.scheduled_for < 0 || i64::try_from(self.tick).is_err() {
            return Err(AcquisitionError::Integrity);
        }
        Ok(CalendarOccurrence {
            reference,
            tick: self.tick,
            date: integrity(CalendarDate::new(self.year, self.month, self.day))?,
            scheduled_for: self.scheduled_for,
            resolution: match self.resolution {
                0 => CalendarResolutionKind::Exact,
                1 => CalendarResolutionKind::GapShifted,
                2 => CalendarResolutionKind::FoldEarlier,
                3 => CalendarResolutionKind::FoldLater,
                _ => return Err(AcquisitionError::Integrity),
            },
            month_clamped: self.month_clamped,
        })
    }
}
pub(super) fn occurrence(
    o: CalendarOccurrence<CalendarScheduleId>,
) -> Result<String, AcquisitionError> {
    integrity(serde_json::to_string(&OccurrenceV1::from_core(o)))
}
pub(super) fn read_occurrence(
    text: &str,
    reference: CalendarScheduleRef,
) -> Result<CalendarOccurrence<CalendarScheduleId>, AcquisitionError> {
    if text.len() > 1024 {
        return Err(AcquisitionError::Integrity);
    }
    let value: OccurrenceV1 = integrity(serde_json::from_str(text))?;
    value.into_core(reference)
}
pub(super) fn part(o: CalendarOccurrence<CalendarScheduleId>) -> u8 {
    u8::from(o.resolution == CalendarResolutionKind::FoldLater)
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckpointV1 {
    cutoff: i64,
    through: u64,
    next: u64,
    part: u8,
    after: Option<OccurrenceV1>,
}
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StateV1 {
    version: u8,
    last: Option<OccurrenceV1>,
    checkpoint: Option<CheckpointV1>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct State {
    pub(super) last: Option<CalendarSchedulePosition>,
    pub(super) checkpoint: Option<CalendarCheckpointV1<CalendarScheduleId>>,
}
impl State {
    pub(super) fn empty() -> Self {
        Self {
            last: None,
            checkpoint: None,
        }
    }
}
pub(super) fn state(value: &State) -> Result<String, AcquisitionError> {
    let value = StateV1 {
        version: 1,
        last: value.last.map(|p| OccurrenceV1::from_core(p.occurrence)),
        checkpoint: value.checkpoint.as_ref().map(|c| CheckpointV1 {
            cutoff: c.cutoff,
            through: c.through,
            next: c.next,
            part: c.part,
            after: c.after.map(|p| OccurrenceV1::from_core(p.occurrence)),
        }),
    };
    let text = integrity(serde_json::to_string(&value))?;
    if text.len() > 8192 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(text)
}
pub(super) fn read_state(
    text: &str,
    reference: CalendarScheduleRef,
    policy: &CalendarPolicy,
) -> Result<State, AcquisitionError> {
    if text.len() > 8192 {
        return Err(AcquisitionError::Integrity);
    }
    let value: StateV1 = integrity(serde_json::from_str(text))?;
    if value.version != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let last = value
        .last
        .map(|v| v.into_core(reference).map(|o| o.position()))
        .transpose()?;
    let checkpoint = value
        .checkpoint
        .map(|v| -> Result<_, AcquisitionError> {
            let checkpoint = CalendarCheckpointV1 {
                schedule: policy.schedule(reference)?,
                cutoff: v.cutoff,
                through: v.through,
                next: v.next,
                part: v.part,
                after: v
                    .after
                    .map(|o| o.into_core(reference).map(|o| o.position()))
                    .transpose()?,
            };
            let rules = policy.retained_rules()?;
            super::restore_calendar_checkpoint_v1(&checkpoint.schedule, &rules, checkpoint.clone())
                .map_err(|_| AcquisitionError::Integrity)?;
            if let Some(after) = checkpoint.after {
                let last = last.ok_or(AcquisitionError::Integrity)?;
                if (last.occurrence.tick, part(last.occurrence))
                    < (after.occurrence.tick, part(after.occurrence))
                {
                    return Err(AcquisitionError::Integrity);
                }
            }
            Ok(checkpoint)
        })
        .transpose()?;
    Ok(State { last, checkpoint })
}
