//! Owned civil configuration fixtures exercise the shared definition boundary.
use super::definition_codec::{decode, encode};
use std::num::NonZeroU16;
use taviolo_core::subscriptions::calendars::{
    CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold, CalendarGap,
    CalendarMonthOverflow, CalendarTime, CalendarWeekdays, CalendarZoneRef,
};

const DAILY: &str = r#"{"version":1,"year":2027,"month":2,"day":28,"time":[1,30,0],"cadence":{"kind":"daily","every":2},"zone":"Owned/Fixture","fingerprint":[17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17,17],"catch_up":0,"gap":2,"fold":3}"#;

fn daily() -> CalendarDefinition {
    CalendarDefinition {
        anchor: CalendarDate::new(2027, 2, 28).unwrap(),
        time: CalendarTime::new(1, 30, 0).unwrap(),
        cadence: CalendarCadence::Daily {
            every: NonZeroU16::new(2).unwrap(),
        },
        zone: CalendarZoneRef::new("Owned/Fixture", [17; 32]).unwrap(),
        catch_up: CalendarCatchUp::All,
        gap: CalendarGap::Reject,
        fold: CalendarFold::Reject,
    }
}

// Catches wire field/code/order drift that would rewrite existing format44 bytes.
#[test]
fn calendar_definition_retains_existing_format44_canonical_bytes() {
    assert_eq!(encode(&daily()).unwrap(), DAILY);
}

// Catches an unwanted rules lookup, rule substitution or omitted civil member.
#[test]
fn calendar_definition_decodes_complete_desired_intent_without_adopting_rules() {
    assert_eq!(decode(DAILY).unwrap(), daily());
}

// Catches lost weekly masks and u16 narrowing; expected members are hand chosen.
#[test]
fn calendar_definition_weekly_roundtrip_retains_full_interval_and_days() {
    let raw = DAILY.replace(
        r#""kind":"daily","every":2"#,
        r#""kind":"weekly","every":65535,"days":85"#,
    );
    let expected = CalendarDefinition {
        cadence: CalendarCadence::Weekly {
            every: NonZeroU16::MAX,
            days: CalendarWeekdays::new(85).unwrap(),
        },
        ..daily()
    };
    assert_eq!(decode(&raw).unwrap(), expected);
    assert_eq!(encode(&expected).unwrap(), raw);
}

// Catches clamping the requested monthly day to the anchor's shorter month.
#[test]
fn calendar_definition_monthly_preserves_requested_day_and_overflow_choice() {
    for (code, missing) in [
        (0, CalendarMonthOverflow::Skip),
        (1, CalendarMonthOverflow::LastDay),
    ] {
        let raw = DAILY.replace(
            r#""kind":"daily","every":2"#,
            &format!(r#""kind":"monthly","every":2,"day":31,"missing":{code}"#),
        );
        let expected = CalendarDefinition {
            cadence: CalendarCadence::Monthly {
                every: NonZeroU16::new(2).unwrap(),
                day: 31,
                missing,
            },
            ..daily()
        };
        assert_eq!(decode(&raw).unwrap(), expected);
        assert_eq!(encode(&expected).unwrap(), raw);
    }
}

// Catches switched or silently defaulted catch-up/gap/fold enum codes.
#[test]
fn calendar_definition_keeps_each_explicit_civil_resolution_policy() {
    for (catch, catch_up) in [(0, CalendarCatchUp::All), (1, CalendarCatchUp::Latest)] {
        for (gap_code, gap) in [
            (0, CalendarGap::Skip),
            (1, CalendarGap::ShiftForward),
            (2, CalendarGap::Reject),
        ] {
            for (fold_code, fold) in [
                (0, CalendarFold::Earlier),
                (1, CalendarFold::Later),
                (2, CalendarFold::Both),
                (3, CalendarFold::Reject),
            ] {
                let raw = DAILY
                    .replace(r#""catch_up":0"#, &format!(r#""catch_up":{catch}"#))
                    .replace(r#""gap":2"#, &format!(r#""gap":{gap_code}"#))
                    .replace(r#""fold":3"#, &format!(r#""fold":{fold_code}"#));
                let expected = CalendarDefinition {
                    catch_up,
                    gap,
                    fold,
                    ..daily()
                };
                assert_eq!(decode(&raw).unwrap(), expected);
                assert_eq!(encode(&expected).unwrap(), raw);
            }
        }
    }
}

// Catches accepting incomplete/version-mismatched private documents as intent.
#[test]
fn calendar_definition_requires_the_exact_supported_document_shape() {
    for raw in [
        DAILY.replace(r#""version":1"#, r#""version":2"#),
        DAILY.replace(r#""version":1,"#, ""),
        DAILY.replace(r#""gap":2,"#, ""),
        DAILY.replace(r#""gap":2"#, r#""gap":2,"gap":2"#),
        DAILY.replace(r#""gap":2"#, r#""gap":2,"future":0"#),
        DAILY.replace(r#""every":2"#, r#""every":2,"future":0"#),
        DAILY.replace(r#""kind":"daily""#, r#""kind":"future""#),
    ] {
        assert!(decode(&raw).is_err(), "{raw}");
    }
}

// Catches acceptance of nonrepresentable civil values and unknown stored codes.
#[test]
fn calendar_definition_rejects_invalid_civil_values_without_repair() {
    for raw in [
        DAILY.replace(r#""day":28"#, r#""day":29"#),
        DAILY.replace("[1,30,0]", "[24,30,0]"),
        DAILY.replace(r#""every":2"#, r#""every":0"#),
        DAILY.replace(r#""every":2"#, r#""every":65536"#),
        DAILY.replace(
            r#""kind":"daily","every":2"#,
            r#""kind":"weekly","every":2,"days":0"#,
        ),
        DAILY.replace(
            r#""kind":"daily","every":2"#,
            r#""kind":"weekly","every":2,"days":128"#,
        ),
        DAILY.replace(
            r#""kind":"daily","every":2"#,
            r#""kind":"monthly","every":2,"day":0,"missing":0"#,
        ),
        DAILY.replace(
            r#""kind":"daily","every":2"#,
            r#""kind":"monthly","every":2,"day":32,"missing":1"#,
        ),
        DAILY.replace(
            r#""kind":"daily","every":2"#,
            r#""kind":"monthly","every":2,"day":31,"missing":2"#,
        ),
        DAILY.replace(r#""catch_up":0"#, r#""catch_up":2"#),
        DAILY.replace(r#""gap":2"#, r#""gap":3"#),
        DAILY.replace(r#""fold":3"#, r#""fold":4"#),
    ] {
        assert!(decode(&raw).is_err(), "{raw}");
    }
    for day in [0, 32] {
        let value = CalendarDefinition {
            cadence: CalendarCadence::Monthly {
                every: NonZeroU16::MIN,
                day,
                missing: CalendarMonthOverflow::Skip,
            },
            ..daily()
        };
        assert!(encode(&value).is_err());
    }
}

// Catches truncation/unbounded document acceptance at the actual decoded boundary.
#[test]
fn calendar_definition_enforces_the_existing_4096_byte_document_limit() {
    let at_limit = format!("{DAILY}{}", " ".repeat(4096 - DAILY.len()));
    assert_eq!(decode(&at_limit).unwrap(), daily());
    assert!(decode(&(at_limit + " ")).is_err());
}
