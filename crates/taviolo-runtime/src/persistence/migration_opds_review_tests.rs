//! Actual published33 collection selections, complete maps, observations and charges survive34.
use super::{
    opds2_ownership_upgrade::observe_prefix,
    tests::{block_on, fixture_bytes, migration},
    *,
};
use crate::persistence::{
    StateAuthority, acquisitions::*, prepare_database, sqlite::prepare_with, store::StoreOwner,
};
use sqlx::{ConnectOptions, Connection};
use std::{
    io::Write,
    num::{NonZeroU16, NonZeroU32},
    path::Path,
};
use taviolo_core::{
    jobs::JobState,
    security::{LibraryId, PrincipalId},
};

pub(in crate::persistence) fn fixture(root: &Path) -> serde_json::Value {
    let text = include_str!("../../tests/fixtures/native-v33.json");
    assert!(text.len() < 3_000_000);
    let value: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["format"], "taviolo-native-v33-fixture");
    assert_eq!(
        value["source_commit"],
        "995a2e710e5c1b42ddb2040d0127d44cd7a2134f"
    );
    assert_eq!(
        value["source_tree"],
        "b449437deb975990ac6681d2596c4460e6dea403"
    );
    assert_eq!(value["synthetic_key_material"], true);
    assert_eq!(value["owned_loopback_only"], true);
    let files = value["files"].as_object().unwrap();
    assert_eq!(files.len(), 10);
    for (name, hex) in files {
        assert!(
            Path::new(name)
                .components()
                .all(|v| matches!(v, std::path::Component::Normal(_)))
        );
        assert!(!name.contains('\\'));
        let parts = name.split('/').collect::<Vec<_>>();
        assert!(match parts.as_slice() {
            ["state.sqlite3"] | ["acquisition.key"] | ["content-v1", "identity"] => true,
            ["instance.lock"] => hex.as_str() == Some(""),
            ["content-v1", "objects", leaf] =>
                leaf.len() == 64 && leaf.bytes().all(|v| matches!(v,b'0'..=b'9'|b'a'..=b'f')),
            _ => false,
        });
        let path = root.join(name);
        let mut dir = std::fs::DirBuilder::new();
        dir.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.create(path.parent().unwrap()).unwrap();
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).unwrap();
        file.write_all(&fixture_bytes(hex.as_str().unwrap()))
            .unwrap();
        file.sync_all().unwrap();
    }
    value
}
fn schema(root: &Path) -> Vec<(String, String)> {
    let guard = StateAuthority::try_acquire(root).unwrap();
    block_on(async {
        let mut c = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(guard.root().join("state.sqlite3"))
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let schema = sqlx::query_as(
            "SELECT name,sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name",
        )
        .fetch_all(&mut c)
        .await
        .unwrap();
        c.close().await.unwrap();
        schema
    })
}
#[test]
fn genuine33_selected_collection_complete_map_both_run_modes_six_charges_native_files_and_every_prior_row_survive34_failed_ddl_and_repeated_preparation()
 {
    let root = tempfile::tempdir().unwrap();
    let files = fixture(root.path());
    let prior = embedded()[..33].to_vec();
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        33
    );
    let old_schema = schema(root.path());
    assert!(
        !old_schema
            .iter()
            .any(|(name, _)| name == "recurring_opds2_identity_reviews")
    );
    let (columns, before) = observe_prefix(root.path(), None, 33);
    let mut failing = prior.clone();
    failing.push(migration(
        34,
        concat!(
            include_str!("../../migrations/0034_opds2_reviewed_identities.sql"),
            "\nINSERT INTO absent_owned_review34_fixture VALUES(1);"
        ),
    ));
    assert!(matches!(
        prepare_with(root.path(), failing),
        Err(DatabaseError::Migration(MigrateError::ExecuteMigration(
            _,
            34
        )))
    ));
    assert_eq!(schema(root.path()), old_schema);
    assert_eq!(observe_prefix(root.path(), Some(&columns), 33).1, before);
    assert_eq!(
        prepare_with(root.path(), prior.clone())
            .unwrap()
            .schema_version,
        33
    );
    for _ in 0..2 {
        assert_eq!(prepare_database(root.path()).unwrap().schema_version, 45);
        assert_eq!(
            observe_prefix(root.path(), Some(&columns), 33).1,
            before,
            "forward34 changed a published33 field, row, sequence or ledger"
        );
    }
    assert!(matches!(
        prepare_with(root.path(), prior),
        Err(DatabaseError::Migration(MigrateError::VersionMissing(34)))
    ));
    for (name, hex) in files["files"].as_object().unwrap() {
        if name != "state.sqlite3" {
            assert_eq!(
                std::fs::read(root.path().join(name)).unwrap(),
                fixture_bytes(hex.as_str().unwrap())
            );
        }
    }
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let principal = PrincipalId(1);
        let library = LibraryId(1);
        let observed = c
            .inspect_recurring_opds2_run_observation(
                principal,
                library,
                true,
                RecurringOpds2RunId::from_u64(1).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.run.state, JobState::Completed);
        assert_eq!(observed.catalog.publications, 8);
        assert_eq!(observed.run.mode, Opds2RunMode::Observe);
        let pending = c
            .inspect_recurring_opds2_pending_result(
                principal,
                library,
                true,
                RecurringOpds2RunId::from_u64(2).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pending.run.state, JobState::Completed);
        let projection = c
            .inspect_opds2_projection(
                principal,
                library,
                true,
                DiscoveryCycleId::from_u64(1).unwrap(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            projection.collection,
            Opds2Collection::Group(NonZeroU16::new(2).unwrap())
        );
        assert!(
            projection
                .items
                .iter()
                .all(|v| v.identity_resolution == Opds2ProjectedIdentityResolution::Original)
        );
        assert_eq!(projection.items.len(), 6);
        let raw = c
            .resolve_opds2_catalog(principal, library, true, observed.catalog.reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(raw.catalog().groups()[1].publications().len(), 6);
        for (index, cycle, expected_job) in [(0, 1, 1), (4, 2, 5)] {
            let original = c
                .admit_recurring_opds2_http_item(
                    principal,
                    library,
                    true,
                    RecurringOpds2HttpItem {
                        cycle: DiscoveryCycleId::from_u64(cycle).unwrap(),
                        representation: projection.items[index].representations[0],
                        request_key: AcquisitionKey::parse(&format!(
                            "managed-opds2-original-{index}"
                        ))
                        .unwrap(),
                        max_bytes: 128,
                        max_attempts: 2,
                    },
                    RecurringAdmissionLimits {
                        max_pending: NonZeroU32::new(16).unwrap(),
                        discovery_bounds: observed.run.policy.context.discovery_bounds,
                        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
                    },
                )
                .await
                .unwrap();
            assert!(original.admission.replayed);
            assert_eq!(original.admission.record.id.get(), expected_job);
            assert_eq!(
                original.admission.record.snapshot.state,
                JobState::Completed
            );
        }
        assert!(
            c.project_recurring_opds2_run(
                principal,
                library,
                true,
                observed.run.id,
                vec![DiscoveryEligibility::Eligible; 6]
            )
            .await
            .is_err()
        );
        assert!(
            c.project_recurring_opds2_collection(
                principal,
                library,
                true,
                observed.run.id,
                Opds2Collection::Group(NonZeroU16::new(2).unwrap()),
                vec![DiscoveryEligibility::Eligible; 6]
            )
            .await
            .unwrap()
            .replayed
        );
        assert!(
            c.inspect_recurring_opds2_run_observation(
                principal,
                library,
                true,
                RecurringOpds2RunId::from_u64(2).unwrap()
            )
            .await
            .unwrap()
            .is_none()
        );
        owner.shutdown().await.unwrap();
    });
    let authority = StateAuthority::try_acquire(root.path()).unwrap();
    for asset in files["assets"].as_array().unwrap() {
        let i = asset["index"].as_u64().unwrap();
        let bytes = std::fs::read(
            authority
                .root()
                .join("content-v1/objects")
                .join(asset["sha256"].as_str().unwrap()),
        )
        .unwrap();
        assert_eq!(bytes, format!("owned OPDS original {}", i + 1).as_bytes());
        assert_eq!(bytes.len() as u64, asset["bytes"].as_u64().unwrap());
    }
}
