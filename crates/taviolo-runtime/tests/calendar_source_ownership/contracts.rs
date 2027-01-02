#[test]
fn each_calendar_source_family_retains_original_ownership_through_cold_replay_without_a_source_key()
{
    for family in [
        RecurringCalendarSourceFamily::Feed,
        RecurringCalendarSourceFamily::Opds2,
        RecurringCalendarSourceFamily::Opds12,
    ] {
        let root = tempfile::tempdir().unwrap();
        let s = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("owned-calendar-source").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let (interest, schedule, binding) = block_on(async {
            let c = owner.client();
            c.grant_local_action(s.principal, s.library, Action::CreateJob)
                .await
                .unwrap();
            let source = c
                .register_discovery_source(
                    s.principal,
                    s.library,
                    true,
                    &DiscoverySourceNamespace::parse("owned-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("original-source").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            let key = ProfileKey::parse("original-profile").unwrap();
            c.revise_local_profile(s.library, &key, 0, 2).await.unwrap();
            let interest = c
                .revise_recurring_interest(
                    s.principal,
                    s.library,
                    true,
                    &RecurringInterestKey::parse("original-interest").unwrap(),
                    0,
                    &RecurringInterestInput {
                        source,
                        profile: ProfileParent { key, revision: 1 },
                        enabled: true,
                        discovery: DiscoveryPatch::default(),
                    },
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
                    &CalendarScheduleKey::parse("original-calendar").unwrap(),
                    0,
                    policy(),
                )
                .await
                .unwrap()
                .schedule
                .reference
                .schedule;
            assert!(
                c.inspect_recurring_calendar_source_schedule(
                    s.principal,
                    s.library,
                    true,
                    interest
                )
                .await
                .unwrap()
                .is_none()
            );
            let saved = c
                .bind_recurring_calendar_source_schedule(
                    s.principal,
                    s.library,
                    true,
                    interest,
                    schedule,
                    family,
                )
                .await
                .unwrap();
            assert!(!saved.replayed);
            assert_eq!(saved.binding.interest, interest);
            assert_eq!(saved.binding.schedule, schedule);
            assert_eq!(saved.binding.source, source);
            assert_eq!(saved.binding.family, family);
            assert!(saved.binding.recorded_at >= 0);
            owner.shutdown().await.unwrap();
            (interest, schedule, saved.binding)
        });
        assert!(!root.path().join("acquisition.key").exists());
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        block_on(async {
            let c = owner.client();
            assert_eq!(
                c.inspect_recurring_calendar_source_schedule(
                    s.principal,
                    s.library,
                    true,
                    interest
                )
                .await
                .unwrap(),
                Some(binding)
            );
            let replay = c
                .bind_recurring_calendar_source_schedule(
                    s.principal,
                    s.library,
                    true,
                    interest,
                    schedule,
                    family,
                )
                .await
                .unwrap();
            assert!(replay.replayed);
            assert_eq!(replay.binding, binding);
            owner.shutdown().await.unwrap();
        });
        assert!(!root.path().join("acquisition.key").exists());
    }
}
#[test]
fn calendar_source_reservation_keeps_one_interest_schedule_and_family_after_later_heads_and_disable()
 {
    let f = fixture();
    block_on(async {
        let c = f.owner.client();
        let original = c
            .bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Feed,
            )
            .await
            .unwrap()
            .binding;
        let second = c
            .revise_calendar_schedule(
                f.s.principal,
                f.s.library,
                true,
                &CalendarScheduleKey::parse("second-calendar").unwrap(),
                0,
                policy(),
            )
            .await
            .unwrap()
            .schedule
            .reference
            .schedule;
        conflict(
            c.bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                second,
                RecurringCalendarSourceFamily::Feed,
            )
            .await,
        );
        conflict(
            c.bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Opds2,
            )
            .await,
        );
        let other = c
            .revise_recurring_interest(
                f.s.principal,
                f.s.library,
                true,
                &RecurringInterestKey::parse("second-interest").unwrap(),
                0,
                &f.intent,
            )
            .await
            .unwrap()
            .snapshot
            .interest
            .id;
        conflict(
            c.bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                other,
                f.schedule,
                RecurringCalendarSourceFamily::Feed,
            )
            .await,
        );
        let mut disabled = f.intent.clone();
        disabled.enabled = false;
        c.revise_recurring_interest(
            f.s.principal,
            f.s.library,
            true,
            &RecurringInterestKey::parse("calendar-interest").unwrap(),
            1,
            &disabled,
        )
        .await
        .unwrap();
        c.revise_calendar_schedule(
            f.s.principal,
            f.s.library,
            true,
            &CalendarScheduleKey::parse("calendar-schedule").unwrap(),
            1,
            policy(),
        )
        .await
        .unwrap();
        let replay = c
            .bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Feed,
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.binding, original);
        assert_eq!(
            c.inspect_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest
            )
            .await
            .unwrap(),
            Some(original)
        );
        assert!(matches!(
            c.inspect_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                false,
                f.interest
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        assert!(matches!(
            c.bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                false,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Feed
            )
            .await,
            Err(RequestError::Operation(AcquisitionError::Denied))
        ));
        f.owner.shutdown().await.unwrap();
    });
    assert!(!f.root.path().join("acquisition.key").exists());
}
#[test]
fn even_an_empty_manual_calendar_decision_prevents_retroactive_source_reservation() {
    let f = fixture();
    block_on(async {
        let c = f.owner.client();
        let schedule = c
            .inspect_calendar_schedule(
                f.s.principal,
                f.s.library,
                true,
                taviolo_runtime::persistence::acquisitions::CalendarScheduleRef {
                    schedule: f.schedule,
                    revision: std::num::NonZeroU64::MIN,
                },
            )
            .await
            .unwrap()
            .unwrap();
        let decision = c
            .plan_next_calendar_cycle(
                f.s.principal,
                f.s.library,
                true,
                CalendarDecisionInput {
                    schedule: schedule.reference,
                    previous: None,
                    observed_at: 0,
                    slots: NonZeroU16::MIN,
                },
            )
            .await
            .unwrap();
        assert!(decision.cycle.is_none());
        assert!(decision.occurrence.is_none());
        conflict(
            c.bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest,
                f.schedule,
                RecurringCalendarSourceFamily::Opds2,
            )
            .await,
        );
        assert!(
            c.inspect_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                f.interest
            )
            .await
            .unwrap()
            .is_none()
        );
        f.owner.shutdown().await.unwrap();
    });
}
#[test]
fn reserved_calendar_sources_refuse_standalone_empty_and_due_decisions_without_advancing_progress()
{
    let f = fixture();
    block_on(async {
        let c = f.owner.client();
        c.bind_recurring_calendar_source_schedule(
            f.s.principal,
            f.s.library,
            true,
            f.interest,
            f.schedule,
            RecurringCalendarSourceFamily::Opds12,
        )
        .await
        .unwrap();
        let reference = taviolo_runtime::persistence::acquisitions::CalendarScheduleRef {
            schedule: f.schedule,
            revision: std::num::NonZeroU64::MIN,
        };
        let before = c
            .inspect_calendar_schedule(f.s.principal, f.s.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        for observed_at in [0, 1_800_000_000] {
            conflict(
                c.plan_next_calendar_cycle(
                    f.s.principal,
                    f.s.library,
                    true,
                    CalendarDecisionInput {
                        schedule: reference,
                        previous: None,
                        observed_at,
                        slots: NonZeroU16::MIN,
                    },
                )
                .await,
            );
            assert_eq!(
                c.inspect_calendar_schedule(f.s.principal, f.s.library, true, reference)
                    .await
                    .unwrap()
                    .unwrap(),
                before
            );
        }
        f.owner.shutdown().await.unwrap();
    });
}
#[test]
fn calendar_and_all_three_interval_source_reservations_are_mutually_exclusive_in_both_orders() {
    for family in [
        RecurringCalendarSourceFamily::Feed,
        RecurringCalendarSourceFamily::Opds2,
        RecurringCalendarSourceFamily::Opds12,
    ] {
        for calendar_first in [false, true] {
            let f = fixture();
            block_on(async {
                let c = f.owner.client();
                let interval = c
                    .revise_interval_schedule(
                        f.s.principal,
                        f.s.library,
                        true,
                        &IntervalScheduleKey::parse("interval-schedule").unwrap(),
                        0,
                        IntervalPolicy::new(
                            100,
                            NonZeroU32::new(60).unwrap(),
                            IntervalCatchUp::All,
                            NonZeroU32::new(4).unwrap(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap()
                    .schedule
                    .reference
                    .schedule;
                if calendar_first {
                    c.bind_recurring_calendar_source_schedule(
                        f.s.principal,
                        f.s.library,
                        true,
                        f.interest,
                        f.schedule,
                        family,
                    )
                    .await
                    .unwrap();
                }
                let bound = match family {
                    RecurringCalendarSourceFamily::Feed => c
                        .bind_recurring_feed_schedule(
                            f.s.principal,
                            f.s.library,
                            true,
                            f.interest,
                            interval,
                        )
                        .await
                        .map(|_| ()),
                    RecurringCalendarSourceFamily::Opds2 => c
                        .bind_recurring_opds2_schedule(
                            f.s.principal,
                            f.s.library,
                            true,
                            f.interest,
                            interval,
                        )
                        .await
                        .map(|_| ()),
                    RecurringCalendarSourceFamily::Opds12 => c
                        .bind_recurring_opds12_schedule(
                            f.s.principal,
                            f.s.library,
                            true,
                            f.interest,
                            interval,
                        )
                        .await
                        .map(|_| ()),
                };
                if calendar_first {
                    assert!(matches!(
                        bound,
                        Err(RequestError::Operation(
                            AcquisitionError::FeedRunConflict
                                | AcquisitionError::Opds2RunConflict
                                | AcquisitionError::Opds12RunConflict
                        ))
                    ));
                } else {
                    bound.unwrap();
                    conflict(
                        c.bind_recurring_calendar_source_schedule(
                            f.s.principal,
                            f.s.library,
                            true,
                            f.interest,
                            f.schedule,
                            family,
                        )
                        .await,
                    );
                }
                f.owner.shutdown().await.unwrap();
            });
        }
    }
}
#[test]
fn calendar_source_reservation_reads_actual_kind2_interest_without_adopting_desired_cadence_or_private_configuration()
 {
    use taviolo_core::policy::discovery::{DiscoveryCadencePreference, DiscoveryPreferencePatch};
    let f = fixture();
    block_on(async {
        let c = f.owner.client();
        let input = RecurringInterestPreferenceInput {
            source: f.source,
            profile: f.intent.profile.clone(),
            enabled: true,
            discovery: DiscoveryPreferencePatch {
                cadence: Some(DiscoveryCadencePreference::Calendar(
                    policy().definition().clone(),
                )),
                ..DiscoveryPreferencePatch::default()
            },
        };
        let interest = c
            .revise_recurring_interest_preferences(
                f.s.principal,
                f.s.library,
                true,
                &RecurringInterestKey::parse("whole-interest").unwrap(),
                0,
                &input,
            )
            .await
            .unwrap()
            .snapshot;
        assert_eq!(interest.schema_version, 2);
        let saved = c
            .bind_recurring_calendar_source_schedule(
                f.s.principal,
                f.s.library,
                true,
                interest.interest.id,
                f.schedule,
                RecurringCalendarSourceFamily::Opds2,
            )
            .await
            .unwrap();
        assert_eq!(saved.binding.source, f.source);
        assert_eq!(saved.binding.interest, interest.interest.id);
        f.owner.shutdown().await.unwrap();
    });
    assert!(!f.root.path().join("acquisition.key").exists());
}
