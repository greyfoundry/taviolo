use std::{
    future::Future,
    num::{NonZeroU16, NonZeroU32},
};
use taviolo_core::{
    policy::discovery::DiscoveryPatch,
    security::Action,
    subscriptions::calendars::{
        CalendarCadence, CalendarCatchUp, CalendarDate, CalendarDefinition, CalendarFold,
        CalendarGap, CalendarRules, CalendarTime,
    },
};
use taviolo_runtime::{
    execution::calendar::BundledCalendarRules,
    persistence::{
        acquisitions::{
            CalendarPolicy, CalendarScheduleKey, DiscoverySourceIdentifier,
            DiscoverySourceNamespace, RecurringCalendarSourceFamily,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
        local_profiles::{ProfileKey, ProfileParent},
        recurring_interests::{RecurringInterestInput, RecurringInterestKey},
        store::StoreOwner,
    },
};
fn block_on<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}
fn policy() -> CalendarPolicy {
    let rules = BundledCalendarRules::load("Etc/UTC").unwrap();
    CalendarPolicy::new(
        CalendarDefinition {
            anchor: CalendarDate::new(2027, 1, 2).unwrap(),
            time: CalendarTime::new(12, 0, 0).unwrap(),
            cadence: CalendarCadence::Daily {
                every: NonZeroU16::MIN,
            },
            zone: rules.reference().clone(),
            catch_up: CalendarCatchUp::All,
            gap: CalendarGap::Reject,
            fold: CalendarFold::Both,
        },
        rules.snapshot_v1(),
        NonZeroU32::new(4).unwrap(),
    )
    .unwrap()
}

use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionError, CalendarDecisionInput, CalendarScheduleId, DiscoverySourceId,
        IntervalCatchUp, IntervalPolicy, IntervalScheduleKey,
    },
    local_authority::ProvisionedScope,
    recurring_interests::{RecurringInterestId, RecurringInterestPreferenceInput},
    store::RequestError,
};
struct Fixture {
    root: tempfile::TempDir,
    s: ProvisionedScope,
    owner: StoreOwner,
    interest: RecurringInterestId,
    source: DiscoverySourceId,
    schedule: CalendarScheduleId,
    intent: RecurringInterestInput,
}
fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let s = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("calendar-reservation").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    let (interest, source, schedule, intent) = block_on(async {
        let c = owner.client();
        c.grant_local_action(s.principal, s.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                s.principal,
                s.library,
                true,
                &DiscoverySourceNamespace::parse("calendar-account").unwrap(),
                &DiscoverySourceIdentifier::parse("original").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let key = ProfileKey::parse("calendar-profile").unwrap();
        c.revise_local_profile(s.library, &key, 0, 2).await.unwrap();
        let intent = RecurringInterestInput {
            source,
            profile: ProfileParent { key, revision: 1 },
            enabled: true,
            discovery: DiscoveryPatch::default(),
        };
        let interest = c
            .revise_recurring_interest(
                s.principal,
                s.library,
                true,
                &RecurringInterestKey::parse("calendar-interest").unwrap(),
                0,
                &intent,
            )
            .await
            .unwrap()
            .snapshot
            .interest
            .id;
        let schedule = c
            .revise_calendar_schedule(
                s.principal,
                s.library,
                true,
                &CalendarScheduleKey::parse("calendar-schedule").unwrap(),
                0,
                policy(),
            )
            .await
            .unwrap()
            .schedule
            .reference
            .schedule;
        (interest, source, schedule, intent)
    });
    Fixture {
        root,
        s,
        owner,
        interest,
        source,
        schedule,
        intent,
    }
}
fn conflict<T>(v: Result<T, RequestError<AcquisitionError>>) {
    assert!(matches!(
        v,
        Err(RequestError::Operation(AcquisitionError::CalendarConflict))
    ));
}
