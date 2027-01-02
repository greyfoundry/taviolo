//! Strict private V1 desired civil definition, without adopted rules or effects.
//! Existing format44 field names, order and numeric codes remain unchanged.
use std::num::NonZeroU16;
use taviolo_core::subscriptions::calendars::{
    CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarError,
    CalendarFold, CalendarGap, CalendarMonthOverflow, CalendarTime, CalendarWeekdays,
    CalendarZoneRef,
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
fn checked<T>(value: Result<T, impl std::fmt::Debug>) -> Result<T, CalendarError> {
    value.map_err(|_| CalendarError::InvalidDefinition)
}
pub(crate) fn encode(d: &CalendarDefinition) -> Result<String, CalendarError> {
    d.validate()?;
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
    let text = checked(serde_json::to_string(&value))?;
    if text.len() > 4096 {
        return Err(CalendarError::InvalidDefinition);
    }
    Ok(text)
}
pub(crate) fn decode(text: &str) -> Result<CalendarDefinition, CalendarError> {
    if text.len() > 4096 {
        return Err(CalendarError::InvalidDefinition);
    }
    let d: DefinitionV1 = checked(serde_json::from_str(text))?;
    if d.version != 1 {
        return Err(CalendarError::InvalidDefinition);
    }
    let positive = |n| NonZeroU16::new(n).ok_or(CalendarError::InvalidDefinition);
    let cadence = match d.cadence {
        CadenceV1::Daily { every } => CalendarCadence::Daily {
            every: positive(every)?,
        },
        CadenceV1::Weekly { every, days } => CalendarCadence::Weekly {
            every: positive(every)?,
            days: checked(CalendarWeekdays::new(days))?,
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
                _ => return Err(CalendarError::InvalidDefinition),
            },
        },
    };
    let zone = checked(CalendarZoneRef::new(&d.zone, d.fingerprint))?;
    let definition = CalendarDefinition {
        anchor: checked(CalendarDate::new(d.year, d.month, d.day))?,
        time: checked(CalendarTime::new(d.time[0], d.time[1], d.time[2]))?,
        cadence,
        zone,
        catch_up: match d.catch_up {
            0 => CalendarCatchUp::All,
            1 => CalendarCatchUp::Latest,
            _ => return Err(CalendarError::InvalidDefinition),
        },
        gap: match d.gap {
            0 => CalendarGap::Skip,
            1 => CalendarGap::ShiftForward,
            2 => CalendarGap::Reject,
            _ => return Err(CalendarError::InvalidDefinition),
        },
        fold: match d.fold {
            0 => CalendarFold::Earlier,
            1 => CalendarFold::Later,
            2 => CalendarFold::Both,
            3 => CalendarFold::Reject,
            _ => return Err(CalendarError::InvalidDefinition),
        },
    };
    definition.validate()?;
    Ok(definition)
}
