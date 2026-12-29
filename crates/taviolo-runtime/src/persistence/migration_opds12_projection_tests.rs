//! Actual accepted38 HTTP XML receipt survives39 unchanged, then maps through normal APIs.
use super::{
    opds2_ownership_upgrade::observe_prefix,
    tests::{block_on, migration},
    *,
};
use crate::persistence::{
    acquisitions::*, native38_fixture, prepare_database, sqlite::prepare_with, store::StoreOwner,
};
use std::num::NonZeroU16;
use taviolo_core::security::{LibraryId, PrincipalId};
#[test]
fn genuine38_original_owned_xml_observation_survives39_failed_ddl_reprepare_and_old_refusal() {
    let root = tempfile::tempdir().unwrap();
    let files = native38_fixture::restore(root.path());
    let prior = embedded()[..38].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        38
    );
    let (columns, before) = observe_prefix(root.path(), None, 38);
    let mut failing = prior.clone();
    failing.push(migration(
        39,
        concat!(
            include_str!("../../migrations/0039_opds12_canonical_projection.sql"),
            "\nINSERT INTO absent_xml_projection_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            39
        )))
    ));
    assert_eq!(observe_prefix(root.path(), Some(&columns), 38).1, before);
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        38
    );
    for _ in 0..2 {
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 39);
        assert_eq!(observe_prefix(root.path(), Some(&columns), 38).1, before);
    }
    let after_upgrade = observe_prefix(root.path(), None, 39);
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(39)))
    ));
    assert_eq!(
        observe_prefix(root.path(), Some(&after_upgrade.0), 39).1,
        after_upgrade.1
    );
    for name in ["acquisition.key", "instance.lock"] {
        let expected = files["files"][name].as_str().unwrap();
        let actual = std::fs::read(root.path().join(name)).unwrap();
        assert_eq!(
            actual
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            expected
        );
    }
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let principal = PrincipalId(files["principal"].as_u64().unwrap() as u128);
        let library = LibraryId(files["library"].as_u64().unwrap() as u128);
        let id = RecurringOpds12RunId::from_u64(files["xml_run"].as_u64().unwrap()).unwrap();
        let observed = c
            .inspect_recurring_opds12_run_observation(principal, library, true, id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.run.state, taviolo_core::jobs::JobState::Completed);
        assert_eq!(observed.run.attempts, 1);
        assert_eq!(observed.http.byte_length, 282);
        assert!(
            c.inspect_opds12_projection(principal, library, true, observed.run.trigger.cycle.id)
                .await
                .unwrap()
                .is_none()
        );
        let projected = c
            .project_recurring_opds12_run(
                principal,
                library,
                true,
                id,
                vec![DiscoveryEligibility::Eligible],
            )
            .await
            .unwrap();
        assert!(!projected.replayed);
        assert_eq!(
            projected.record.document.reference,
            observed.document.reference
        );
        assert_eq!(
            projected.record.page.observations[0]
                .identifier
                .expose_identifier(),
            "urn:owned:reply:one"
        );
        assert_eq!(projected.record.page.cycle.admitted, 0);
        let source = c
            .resolve_opds12_representation(
                principal,
                library,
                true,
                projected.record.items[0].representations[0],
            )
            .await
            .unwrap()
            .unwrap();
        assert!(
            source
                .source
                .unwrap()
                .expose_secret()
                .ends_with("/owned.epub")
        );
        assert!(
            c.project_recurring_opds12_run(
                principal,
                library,
                true,
                id,
                vec![DiscoveryEligibility::Eligible]
            )
            .await
            .unwrap()
            .replayed
        );
        owner.shutdown().await.unwrap();
    });
}
