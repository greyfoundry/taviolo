use super::*;

#[test]
#[ignore = "owned committed projection and original HTTP charge invoked and killed by bounded parent"]
fn committed_original_child() {
    use std::io::Write;
    let parent =
        std::path::PathBuf::from(std::env::var_os("TAVIOLO_OWNED_OPDS_ADMISSION_ROOT").unwrap());
    let setup = Setup::at_root(
        tempfile::tempdir_in(&parent).unwrap(),
        catalog_bytes(),
        document().expose_secret().to_owned(),
        document().expose_secret().to_owned(),
    );
    block_on(async {
        let c = setup.owner.client();
        let projected = c
            .project_supplied_opds2_catalog(
                setup.scope.principal,
                setup.scope.library,
                true,
                projection(&setup),
            )
            .await
            .unwrap();
        c.admit_recurring_opds2_http_item(
            setup.scope.principal,
            setup.scope.library,
            true,
            capture(
                setup.cycle,
                projected.record.items[0].representations[63],
                "owned-killed-original",
            ),
            limits(),
        )
        .await
        .unwrap();
        c.close_discovery_cycle(
            setup.scope.principal,
            setup.scope.library,
            true,
            setup.cycle,
        )
        .await
        .unwrap();
    });
    let mut marker = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(parent.join("original.pending"))
        .unwrap();
    marker
        .write_all(
            &serde_json::to_vec(&(
                setup.root.path(),
                setup.scope.principal.0,
                setup.scope.library.0,
                setup.cycle.get(),
                setup.catalog.source.get(),
            ))
            .unwrap(),
        )
        .unwrap();
    marker.sync_all().unwrap();
    drop(marker);
    std::fs::rename(
        parent.join("original.pending"),
        parent.join("original.ready"),
    )
    .unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

#[test]
fn killed_and_reaped_owner_recovers_complete_projection_and_same_original_charge_without_another_job()
 {
    use std::{
        num::NonZeroU64,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_core::security::{LibraryId, PrincipalId};
    use taviolo_runtime::persistence::acquisitions::DiscoverySourceId;
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let parent = tempfile::tempdir().unwrap();
    let mut child = Child(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recovery::committed_original_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAVIOLO_OWNED_OPDS_ADMISSION_ROOT", parent.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let marker = parent.path().join("original.ready");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !marker.exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned OPDS child exited before checkpoint"
        );
        assert!(Instant::now() < deadline, "owned OPDS checkpoint deadline");
        std::thread::sleep(Duration::from_millis(5));
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let bytes = std::fs::read(marker).unwrap();
    assert!(bytes.len() <= 2048);
    let (root, p, l, cycle, source): (std::path::PathBuf, u128, u128, u64, u64) =
        serde_json::from_slice(&bytes).unwrap();
    assert_eq!(root.parent(), Some(parent.path()));
    let principal = PrincipalId(p);
    let library = LibraryId(l);
    let cycle = DiscoveryCycleId::from_u64(cycle).unwrap();
    let before = super::native::counts(&root);
    let owner = StoreOwner::open(&root, NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let input = Opds2ProjectionInput {
            cycle,
            catalog: Opds2CatalogRef {
                source: DiscoverySourceId::from_u64(source).unwrap(),
                revision: NonZeroU64::MIN,
            },
            eligibility: vec![DiscoveryEligibility::Eligible; 6],
        };
        let projected = c
            .project_supplied_opds2_catalog(principal, library, true, input)
            .await
            .unwrap();
        assert!(projected.replayed);
        assert_eq!(projected.record.items[0].representations.len(), 64);
        let reference = projected.record.items[0].representations[63];
        let original = c
            .admit_recurring_opds2_http_item(
                principal,
                library,
                true,
                capture(cycle, reference, "owned-killed-original"),
                limits(),
            )
            .await
            .unwrap();
        assert!(original.admission.replayed);
        assert_eq!(original.admission.record.id.get(), 1);
        assert_eq!(original.admission.charge.ordinal.get(), 1);
        assert_eq!(
            c.list_http_acquisitions(principal, library, true, None, NonZeroU8::new(8).unwrap())
                .await
                .unwrap()
                .entries
                .len(),
            1
        );
        let selected = c
            .resolve_opds2_source_representation(principal, library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            selected.source.unwrap().expose_secret(),
            "https://owned.example.test/actual/media/book-1-64.bin"
        );
        assert_eq!(selected.original_size, Some(999999));
        owner.shutdown().await.unwrap();
    });
    assert_eq!(super::native::counts(&root), before);
}
