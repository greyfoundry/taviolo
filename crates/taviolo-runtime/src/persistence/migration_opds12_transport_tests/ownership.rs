use super::*;
use crate::persistence::{
    recurring_interests::{RecurringInterestInput, RecurringInterestKey},
    store::StoreClient,
};

pub(super) async fn exercise(
    c: &StoreClient,
    principal: PrincipalId,
    library: LibraryId,
    original: &Opds2RunObserved,
    configuration: Opds12SourceConfigurationRef,
) {
    let legacy = c
        .inspect_recurring_opds12_run(
            principal,
            library,
            true,
            RecurringOpds12RunId::from_u64(1).unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(legacy.state, JobState::Cancelled);
    assert_eq!(legacy.attempts, 1);
    assert!(
        c.inspect_recurring_opds12_run_observation(principal, library, true, legacy.id)
            .await
            .unwrap()
            .is_none()
    );
    let doc = c
        .inspect_opds12_document_head(principal, library, true, configuration.source)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(doc.reference.revision.get(), 2);
    assert!(doc.byte_count > 32768);
    let retained = c
        .resolve_opds12_document(principal, library, true, doc.reference)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retained.private_bytes().len(), doc.byte_count as usize);
    assert_eq!(retained.observation().entries().len(), 1);
    assert_eq!(
        retained.observation().entries()[0].links()[0]
            .address()
            .unwrap()
            .expose_address(),
        "https://owned.example.test/editions/owned.epub"
    );
    let old = &original.run.policy.interest;
    let interest = c
        .revise_recurring_interest(
            principal,
            library,
            true,
            &RecurringInterestKey::parse("genuine38-xml-interest").unwrap(),
            0,
            &RecurringInterestInput {
                source: configuration.source,
                profile: old.profile.clone(),
                enabled: true,
                discovery: old.discovery,
            },
        )
        .await
        .unwrap()
        .snapshot;
    let desired = original.run.policy.explanation.policy;
    let schedule = c
        .revise_interval_schedule(
            principal,
            library,
            true,
            &IntervalScheduleKey::parse("genuine38-xml-schedule").unwrap(),
            0,
            IntervalPolicy::new(
                100,
                desired.cadence.interval_seconds,
                desired.cadence.catch_up,
                desired.recurring_item_limit,
            )
            .unwrap(),
        )
        .await
        .unwrap()
        .schedule;
    c.bind_recurring_opds12_schedule(
        principal,
        library,
        true,
        interest.interest.id,
        schedule.reference.schedule,
    )
    .await
    .unwrap();
    let input = RecurringOpds12RunInput {
        schedule: schedule.reference,
        previous: None,
        observed_at: 100,
        interest_revision: 1,
        configuration,
        alias: None,
        context: original.run.policy.context,
        adapter: Opds12RunAdapter::Opds12V1,
        max_attempts: NonZeroU32::new(2).unwrap(),
    };
    let run = c
        .plan_next_recurring_opds12_run(principal, library, true, input)
        .await
        .unwrap()
        .unwrap();
    assert!(!run.replayed);
    assert_eq!(run.record.configuration.reference, configuration);
    assert_eq!(run.record.trigger.cycle.admitted, 0);
    assert!(!run.record.trigger.cycle.closed);
    assert!(
        c.plan_next_recurring_opds12_run(principal, library, true, input)
            .await
            .unwrap()
            .unwrap()
            .replayed
    );
    let Opds12RunClaimDecision::Claimed(claim) = c
        .claim_recurring_opds12_run(
            principal,
            library,
            true,
            run.record.id,
            Opds12RunClaimLimits {
                max_active: NonZeroU16::new(16).unwrap(),
                lease_seconds: NonZeroU16::new(600).unwrap(),
                opds: run.record.configuration.limits,
            },
        )
        .await
        .unwrap()
    else {
        panic!("missing native XML claim")
    };
    assert_eq!(claim.configuration.configuration.reference, configuration);
    assert_eq!(
        claim.configuration.document.expose_secret(),
        "https://owned.example.test/later-format35.xml"
    );
    assert_eq!(
        c.cancel_recurring_opds12_run(principal, library, true, run.record.id)
            .await
            .unwrap()
            .state,
        JobState::Cancelling
    );
    assert_eq!(
        c.reconcile_recurring_opds12_run(
            principal,
            library,
            true,
            claim.lease,
            Opds12RunFailureDisposition::Fail
        )
        .await
        .unwrap()
        .state,
        JobState::Cancelled
    );
    assert!(
        c.inspect_recurring_opds12_run_lease(principal, library, true, run.record.id)
            .await
            .unwrap()
            .is_none()
    );
}

pub(super) fn assert_prior_rows_retained(
    before: &[(String, Vec<String>)],
    after: &[(String, Vec<String>)],
) {
    let appended = [
        "recurring_interests",
        "recurring_interest_revisions",
        "interval_schedules",
        "interval_schedule_revisions",
        "interval_positions",
        "interval_occurrences",
        "discovery_cycles",
        "recurring_cycle_policies",
        "recurring_opds12_schedule_bindings",
        "recurring_opds12_runs",
        "recurring_opds12_occurrence_links",
        "recurring_opds12_attempts",
        "discovery_cycle_sources",
    ];
    for (table, old) in before {
        let current = &after.iter().find(|(name, _)| name == table).unwrap().1;
        if table == "sqlite_sequence" {
            for row in old {
                let (name, value) = row.rsplit_once('|').unwrap();
                let found = current
                    .iter()
                    .find_map(|r| {
                        r.rsplit_once('|')
                            .filter(|(n, _)| *n == name)
                            .map(|(_, v)| v.parse::<i64>().unwrap())
                    })
                    .unwrap();
                assert!(
                    found >= value.parse::<i64>().unwrap(),
                    "sequence moved backwards: {table}"
                );
            }
        } else if appended.contains(&table.as_str()) {
            for row in old {
                assert!(
                    current.contains(row),
                    "changed or removed published37 row in {table}"
                );
            }
        } else {
            assert_eq!(current, old, "unrelated published37 table changed: {table}");
        }
    }
}
