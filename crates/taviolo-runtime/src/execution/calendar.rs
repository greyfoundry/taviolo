//! Pure calendar arithmetic using explicitly bundled, content-bound IANA rules.
//! No system timezone, environment lookup, clock, store, timer or source effect.

use jiff::tz::{AmbiguousOffset, TimeZone};
use sha2::{Digest, Sha256};
use taviolo_core::subscriptions::calendars::{
    CalendarCadence, CalendarDate, CalendarDefinition, CalendarError, CalendarResolution,
    CalendarRules, CalendarSlot, CalendarZoneRef,
};

/// One immutable bundled ruleset. Loading never falls back to a system database.
#[derive(Clone, Debug)]
pub struct BundledCalendarRules {
    reference: CalendarZoneRef,
    zone: TimeZone,
}

impl BundledCalendarRules {
    /// Resolves a bundled IANA name and binds its exact TZif bytes and release.
    /// The binding is an observation, not authentication or execution authority.
    ///
    /// # Errors
    /// Refuses unknown names and invalid bundled data without a system fallback.
    pub fn load(name: &str) -> Result<Self, CalendarError> {
        let (canonical, bytes) = jiff_tzdb::get(name).ok_or(CalendarError::InvalidDefinition)?;
        let zone =
            TimeZone::tzif(canonical, bytes).map_err(|_| CalendarError::InvalidResolution)?;
        let mut digest = Sha256::new();
        digest.update(b"taviolo/calendar-zone/v1\0");
        digest.update(canonical.as_bytes());
        digest.update([0]);
        digest.update(jiff_tzdb::VERSION.as_bytes());
        digest.update([0]);
        digest.update(bytes);
        let reference = CalendarZoneRef::new(canonical, digest.finalize().into())?;
        Ok(Self { reference, zone })
    }

    fn check_definition(&self, definition: &CalendarDefinition) -> Result<(), CalendarError> {
        if definition.zone != self.reference {
            return Err(CalendarError::ChangedRules);
        }
        Ok(())
    }

    fn anchor(definition: &CalendarDefinition) -> Result<time::Date, CalendarError> {
        time::Date::from_calendar_date(
            i32::from(definition.anchor.year()),
            time::Month::try_from(definition.anchor.month())
                .map_err(|_| CalendarError::InvalidDefinition)?,
            definition.anchor.day(),
        )
        .map_err(|_| CalendarError::InvalidDefinition)
    }

    fn plus_days(anchor: time::Date, days: u64) -> Option<time::Date> {
        let available = u64::try_from((time::Date::MAX - anchor).whole_days()).ok()?;
        if days > available {
            return None;
        }
        anchor.checked_add(time::Duration::days(i64::try_from(days).ok()?))
    }

    fn month_day(month_index: u64, requested: u8) -> Option<(time::Date, bool)> {
        let year = i32::try_from(month_index / 12).ok()?;
        let month = time::Month::try_from(u8::try_from(month_index % 12 + 1).ok()?).ok()?;
        // At most four candidate days are refused for a valid requested day.
        // Civil validation and leap-year arithmetic belong to the maintained library.
        (1..=requested).rev().find_map(|day| {
            time::Date::from_calendar_date(year, month, day)
                .ok()
                .map(|date| (date, day != requested))
        })
    }

    fn date_for_tick(
        definition: &CalendarDefinition,
        tick: u64,
    ) -> Result<Option<(time::Date, bool)>, CalendarError> {
        let anchor = Self::anchor(definition)?;
        let result = match definition.cadence {
            CalendarCadence::Daily { every } => tick
                .checked_mul(u64::from(every.get()))
                .and_then(|days| Self::plus_days(anchor, days))
                .map(|date| (date, false)),
            CalendarCadence::Weekly { every, days } => {
                let weekday = anchor.weekday().number_days_from_monday();
                let selected: Vec<u8> = (0_u8..7)
                    .filter(|day| days.bits() & (1 << day) != 0)
                    .collect();
                let partial: Vec<u8> = selected
                    .iter()
                    .copied()
                    .filter(|day| *day >= weekday)
                    .collect();
                let offset = if tick < partial.len() as u64 {
                    Some(u64::from(partial[tick as usize] - weekday))
                } else {
                    let remaining = tick - partial.len() as u64;
                    let week = (remaining / selected.len() as u64).checked_add(1);
                    week.and_then(|week| week.checked_mul(u64::from(every.get())))
                        .and_then(|weeks| weeks.checked_mul(7))
                        .and_then(|days| {
                            days.checked_add(u64::from(
                                selected[(remaining % selected.len() as u64) as usize],
                            ))
                        })
                        .and_then(|days| days.checked_sub(u64::from(weekday)))
                };
                offset
                    .and_then(|days| Self::plus_days(anchor, days))
                    .map(|date| (date, false))
            }
            CalendarCadence::Monthly { every, day, .. } => {
                if !(1..=31).contains(&day) {
                    return Err(CalendarError::InvalidDefinition);
                }
                let base = u64::try_from(anchor.year())
                    .map_err(|_| CalendarError::InvalidDefinition)?
                    * 12
                    + u64::from(u8::from(anchor.month()) - 1);
                let first = Self::month_day(base, day).ok_or(CalendarError::InvalidDefinition)?;
                let shift = u64::from(first.0 < anchor);
                tick.checked_add(shift)
                    .and_then(|tick| tick.checked_mul(u64::from(every.get())))
                    .and_then(|months| base.checked_add(months))
                    .and_then(|month| Self::month_day(month, day))
            }
        };
        Ok(result)
    }

    fn seconds(
        date: time::Date,
        definition: &CalendarDefinition,
        offset: jiff::tz::Offset,
    ) -> Result<i64, CalendarError> {
        // Jiff classifies the bundled civil offset. Its Timestamp has a smaller
        // all-offset-safe range than this calendar's POSIX-second domain, so
        // use the maintained civil arithmetic for the final offset conversion.
        let value = date
            .with_hms(
                definition.time.hour(),
                definition.time.minute(),
                definition.time.second(),
            )
            .map_err(|_| CalendarError::InvalidTime)?
            .assume_utc()
            .unix_timestamp()
            .checked_sub(i64::from(offset.seconds()))
            .ok_or(CalendarError::InvalidTime)?;
        if value < 0 {
            return Err(CalendarError::InvalidTime);
        }
        Ok(value)
    }
}

impl CalendarRules for BundledCalendarRules {
    fn reference(&self) -> &CalendarZoneRef {
        &self.reference
    }

    fn latest_possible_tick(
        &self,
        definition: &CalendarDefinition,
        now: i64,
    ) -> Result<Option<u64>, CalendarError> {
        self.check_definition(definition)?;
        if now < 0 {
            return Err(CalendarError::InvalidTime);
        }
        time::OffsetDateTime::from_unix_timestamp(now).map_err(|_| CalendarError::InvalidTime)?;
        // Jiff offsets are strictly less than26 hours in magnitude. A civil
        // occurrence at/before this cutoff therefore cannot have a nominal date
        // beyond UTC(cutoff+26h). Forward gap shifts do not move nominal dates later.
        let upper = now
            .checked_add(26 * 60 * 60)
            .and_then(|value| time::OffsetDateTime::from_unix_timestamp(value).ok())
            .map_or(time::Date::MAX, time::OffsetDateTime::date);
        let Some((first, _)) = Self::date_for_tick(definition, 0)? else {
            return Ok(None);
        };
        if first > upper {
            return Ok(None);
        }
        let mut low = 0_u64;
        let mut high = 1_u64;
        while Self::date_for_tick(definition, high)?.is_some_and(|(date, _)| date <= upper) {
            low = high;
            high = high
                .checked_mul(2)
                .ok_or(CalendarError::InvalidResolution)?;
        }
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            if Self::date_for_tick(definition, middle)?.is_some_and(|(date, _)| date <= upper) {
                low = middle;
            } else {
                high = middle;
            }
        }
        Ok(Some(low))
    }

    fn resolve_slot(
        &self,
        definition: &CalendarDefinition,
        tick: u64,
    ) -> Result<Option<CalendarSlot>, CalendarError> {
        self.check_definition(definition)?;
        let Some((date, missing_month_day)) = Self::date_for_tick(definition, tick)? else {
            return Ok(None);
        };
        let local = jiff::civil::DateTime::new(
            i16::try_from(date.year()).map_err(|_| CalendarError::InvalidTime)?,
            u8::from(date.month()) as i8,
            date.day() as i8,
            definition.time.hour() as i8,
            definition.time.minute() as i8,
            definition.time.second() as i8,
            0,
        )
        .map_err(|_| CalendarError::InvalidTime)?;
        let observed = self.zone.to_ambiguous_timestamp(local);
        let resolution = match observed.offset() {
            AmbiguousOffset::Unambiguous { offset } => CalendarResolution::Exact {
                scheduled_for: Self::seconds(date, definition, offset)?,
            },
            AmbiguousOffset::Gap { before, .. } => CalendarResolution::Gap {
                shifted_forward: Self::seconds(date, definition, before)?,
            },
            AmbiguousOffset::Fold { before, after } => CalendarResolution::Fold {
                earlier: Self::seconds(date, definition, before)?,
                later: Self::seconds(date, definition, after)?,
            },
        };
        Ok(Some(CalendarSlot {
            date: CalendarDate::new(
                u16::try_from(date.year()).map_err(|_| CalendarError::InvalidTime)?,
                u8::from(date.month()),
                date.day(),
            )?,
            missing_month_day,
            resolution,
        }))
    }
}
