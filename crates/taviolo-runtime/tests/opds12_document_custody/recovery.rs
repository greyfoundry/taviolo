use super::*;

#[test]
#[ignore = "owned committed document fixture invoked and killed by bounded parent"]
fn committed_document_child() {
    use std::io::Write;
    let root =
        std::path::PathBuf::from(std::env::var_os("TAVIOLO_OWNED_XML_CUSTODY_ROOT").unwrap());
    let (scope, owner, configuration) = fixture_at(&root);
    for (expected, bytes) in [(0, original_bytes()), (1, empty_bytes())] {
        block_on(owner.client().record_supplied_opds12_document(
            scope.principal,
            scope.library,
            true,
            expected,
            input(configuration, bytes),
        ))
        .unwrap();
    }
    let mut marker = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(root.join("document.pending"))
        .unwrap();
    marker
        .write_all(
            &serde_json::to_vec(&[
                scope.principal.0 as u64,
                scope.library.0 as u64,
                configuration.source.get(),
            ])
            .unwrap(),
        )
        .unwrap();
    marker.sync_all().unwrap();
    drop(marker);
    std::fs::rename(root.join("document.pending"), root.join("document.ready")).unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
#[test]
fn killed_and_reaped_owner_recovers_exact_original_document_and_later_head_without_new_effects() {
    use std::{
        num::{NonZeroU8, NonZeroU64},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use taviolo_core::security::{LibraryId, PrincipalId};
    use taviolo_runtime::persistence::acquisitions::{
        DiscoverySourceId, Opds12SourceConfigurationRef,
    };
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = tempfile::tempdir().unwrap();
    let mut child = Child(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recovery::committed_document_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAVIOLO_OWNED_XML_CUSTODY_ROOT", root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let marker = root.path().join("document.ready");
    while !marker.exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned custody child exited before checkpoint"
        );
        assert!(
            Instant::now() < deadline,
            "owned custody checkpoint deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let bytes = std::fs::read(marker).unwrap();
    assert!(bytes.len() <= 256);
    let [p, l, s]: [u64; 3] = serde_json::from_slice(&bytes).unwrap();
    let (principal, library) = (PrincipalId(u128::from(p)), LibraryId(u128::from(l)));
    let configuration = Opds12SourceConfigurationRef {
        source: DiscoverySourceId::from_u64(s).unwrap(),
        revision: NonZeroU64::new(1).unwrap(),
    };
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let original = c
            .record_supplied_opds12_document(
                principal,
                library,
                true,
                0,
                input(configuration, original_bytes()),
            )
            .await
            .unwrap();
        assert!(original.replayed);
        assert!(!original.document.current);
        let later = c
            .record_supplied_opds12_document(
                principal,
                library,
                true,
                1,
                input(configuration, empty_bytes()),
            )
            .await
            .unwrap();
        assert!(later.replayed && later.document.current);
        assert_eq!(
            c.resolve_opds12_document(principal, library, true, original.document.reference)
                .await
                .unwrap()
                .unwrap()
                .private_bytes(),
            original_bytes()
        );
        assert!(
            c.list_http_acquisitions(principal, library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
        owner.shutdown().await.unwrap();
    });
    let snapshot = super::native::counts(root.path());
    assert_eq!(snapshot.0[4..], [0, 0, 0, 0, 0]);
}
