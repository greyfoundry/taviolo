//! Actual accepted39 projection survives40, including failed DDL and old-binary refusal.
use super::{
    opds2_ownership_upgrade::observe_prefix,
    tests::{block_on, migration},
    *,
};
use crate::persistence::{
    acquisitions::*, native39_fixture, prepare_database, sqlite::prepare_with, store::StoreOwner,
};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::DiscoveryBounds,
    security::{LibraryId, PrincipalId},
};

#[test]
fn genuine39_projection_survives40_failed_ddl_reprepare_and_old_refusal_then_admits_original_link()
{
    let root = tempfile::tempdir().unwrap();
    let files = native39_fixture::restore(root.path());
    let prior = embedded()[..39].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        39
    );
    let (columns, before) = observe_prefix(root.path(), None, 39);
    let mut failing = prior.clone();
    failing.push(migration(
        40,
        concat!(
            include_str!("../../migrations/0040_opds12_canonical_admission.sql"),
            "\nINSERT INTO absent_xml_admission_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            40
        )))
    ));
    assert_eq!(observe_prefix(root.path(), Some(&columns), 39).1, before);
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        39
    );
    for _ in 0..2 {
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 40);
        assert_eq!(observe_prefix(root.path(), Some(&columns), 39).1, before);
    }
    let after = observe_prefix(root.path(), None, 40);
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(40)))
    ));
    assert_eq!(observe_prefix(root.path(), Some(&after.0), 40).1, after.1);
    for name in ["acquisition.key", "instance.lock"] {
        assert_eq!(
            std::fs::read(root.path().join(name))
                .unwrap()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            files["files"][name].as_str().unwrap()
        );
    }
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let principal = PrincipalId(files["principal"].as_u64().unwrap() as u128);
        let library = LibraryId(files["library"].as_u64().unwrap() as u128);
        let run = RecurringOpds12RunId::from_u64(files["xml_run"].as_u64().unwrap()).unwrap();
        let observed = c
            .inspect_recurring_opds12_run_observation(principal, library, true, run)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.run.state, taviolo_core::jobs::JobState::Completed);
        assert_eq!(observed.run.attempts, 1);
        let projection = c
            .project_recurring_opds12_run(
                principal,
                library,
                true,
                run,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert!(projection.replayed);
        assert_eq!(projection.record.items.len(), 1);
        assert_eq!(
            projection.record.page.observations[0]
                .identifier
                .expose_identifier(),
            "urn:owned:book1"
        );
        assert_eq!(projection.record.page.cycle.admitted, 0);
        let reference = projection.record.items[0].representations[0];
        let input = || RecurringOpds12HttpItem {
            cycle: projection.record.page.reference.cycle,
            representation: reference,
            request_key: AcquisitionKey::parse("owned-upgraded-original-xml").unwrap(),
            max_bytes: 4096,
            max_attempts: 2,
        };
        let n = |v| NonZeroU32::new(v).unwrap();
        let limits = RecurringAdmissionLimits {
            max_pending: n(16),
            discovery_bounds: DiscoveryBounds {
                minimum_interval_seconds: n(30),
                max_recurring_items: 16,
                max_backfill_admissions: 4,
                max_recent_selection: 64,
            },
            parallelism_ceiling: NonZeroU16::new(8).unwrap(),
        };
        let saved = c
            .admit_recurring_opds12_http_item(principal, library, true, input(), limits)
            .await
            .unwrap();
        assert!(!saved.admission.replayed);
        assert_eq!(saved.representation, reference);
        let replay = c
            .admit_recurring_opds12_http_item(principal, library, true, input(), limits)
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, saved.admission.charge);
        let mut expected = observed;
        expected.run.trigger.cycle.admitted = 1;
        assert_eq!(
            c.inspect_recurring_opds12_run_observation(principal, library, true, run)
                .await
                .unwrap()
                .unwrap(),
            expected
        );
        owner.shutdown().await.unwrap();
    });
}
