//! Genuine accepted41 charge/offline history survives42, failed DDL and older-reader refusal.
use super::{
    opds2_ownership_upgrade::observe_prefix,
    tests::{block_on, migration},
    *,
};
use crate::persistence::{
    acquisitions::*, native41_fixture, prepare_database, sqlite::prepare_with, store::StoreOwner,
};
use std::num::{NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::DiscoveryBounds,
    security::{LibraryId, PrincipalId},
};

#[test]
fn genuine41_reviewed_original_xml_and_offline_asset_survive42_failure_reprepare_and_old_refusal() {
    let root = tempfile::tempdir().unwrap();
    let fixture = native41_fixture::restore(root.path());
    let prior = embedded()[..41].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        41
    );
    let (columns, before) = observe_prefix(root.path(), None, 41);
    let mut failing = prior.clone();
    failing.push(migration(
        42,
        concat!(
            include_str!("../../migrations/0042_opds12_pending_drain.sql"),
            "\nINSERT INTO absent_owned_xml_pending_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            42
        )))
    ));
    assert_eq!(observe_prefix(root.path(), Some(&columns), 41).1, before);
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        41
    );
    for _ in 0..2 {
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 46);
        assert_eq!(observe_prefix(root.path(), Some(&columns), 41).1, before);
    }
    let after = observe_prefix(root.path(), None, 42);
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(42)))
    ));
    assert_eq!(observe_prefix(root.path(), Some(&after.0), 42).1, after.1);
    let principal = PrincipalId(fixture["principal"].as_u64().unwrap() as u128);
    let library = LibraryId(fixture["library"].as_u64().unwrap() as u128);
    let cycle = DiscoveryCycleId::from_u64(fixture["projected_cycle"].as_u64().unwrap()).unwrap();
    let run = RecurringOpds12RunId::from_u64(fixture["xml_run"].as_u64().unwrap()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let projection = c
            .inspect_opds12_projection(principal, library, true, cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(projection.items.len(), 1);
        assert_eq!(projection.page.cycle.admitted, 1);
        let Opds12ProjectedIdentityResolution::Reviewed(review) =
            &projection.items[0].identity_resolution
        else {
            panic!("accepted original reviewed identity missing");
        };
        assert_eq!(review.run, run);
        assert_eq!(review.original_kind, Opds12OriginalIdentityKind::Missing);
        assert_eq!(review.identity.id, projection.page.observations[0].identity);
        assert_eq!(
            c.inspect_recurring_opds12_run(principal, library, true, run)
                .await
                .unwrap()
                .unwrap()
                .mode,
            Opds12RunMode::Observe
        );
        let reference = projection.items[0].representations[0];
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
        let recovered = c
            .admit_recurring_opds12_http_item(
                principal,
                library,
                true,
                RecurringOpds12HttpItem {
                    cycle,
                    representation: reference,
                    request_key: AcquisitionKey::parse("owned-selected-xml").unwrap(),
                    max_bytes: 4096,
                    max_attempts: 2,
                },
                limits,
            )
            .await
            .unwrap();
        assert!(recovered.admission.replayed);
        assert_eq!(
            recovered.admission.charge.job.get(),
            fixture["charged_job"].as_u64().unwrap()
        );
        assert_eq!(
            recovered.admission.record.snapshot.state,
            taviolo_core::jobs::JobState::Completed
        );
        let retained = c
            .review_recurring_opds12_identity(
                principal,
                library,
                true,
                Opds12IdentityReviewInput {
                    run,
                    entry: NonZeroU16::MIN,
                    identity: review.identity.id,
                },
            )
            .await
            .unwrap();
        assert!(retained.replayed);
        assert_eq!(&retained.record, review.as_ref());
        let replay = c
            .project_recurring_opds12_run(
                principal,
                library,
                true,
                run,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record, projection);
        owner.shutdown().await.unwrap();
    });
    for (name, encoded) in fixture["files"].as_object().unwrap() {
        if name == "state.sqlite3" {
            continue;
        }
        let actual = std::fs::read(root.path().join(name))
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert!(
            actual == encoded.as_str().unwrap(),
            "original predecessor file changed: {name}"
        );
    }
    assert_eq!(
        std::fs::read(root.path().join(
            "content-v1/objects/283f4698a9d73fd16c02ef3baafe33f225d319d58aaf668d764b33037992e470"
        ))
        .unwrap(),
        b"owned XML original offline bytes"
    );
}
