use super::*;
use std::num::NonZeroU8;

#[test]
#[ignore = "owned committed opds12 configuration fixture invoked and killed by bounded parent"]
fn committed_opds12_configuration_child() {
    use std::io::Write;
    let root = std::path::PathBuf::from(std::env::var_os("TAVIOLO_OPDS12_CONFIG_ROOT").unwrap());
    let (scope, owner, source) = fixture_at(&root);
    for (expected, version, bytes) in [(0, "first", 65536), (1, "second", 131072)] {
        block_on(owner.client().revise_opds12_source_configuration(
            scope.principal,
            scope.library,
            true,
            source,
            expected,
            configured(version, bytes),
        ))
        .unwrap();
    }
    let mut marker = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(root.join("opds12-config-checkpoint.pending"))
        .unwrap();
    marker
        .write_all(
            &serde_json::to_vec(&[
                scope.principal.0 as u64,
                scope.library.0 as u64,
                source.get(),
            ])
            .unwrap(),
        )
        .unwrap();
    marker.sync_all().unwrap();
    drop(marker);
    std::fs::rename(
        root.join("opds12-config-checkpoint.pending"),
        root.join("opds12-config-checkpoint"),
    )
    .unwrap();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
#[test]
fn opds12_actual_killed_owner_recovers_original_private_input_and_later_head_without_jobs_or_retargeting()
 {
    use std::{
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
    let root = tempfile::tempdir().unwrap();
    let mut child = Child(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recovery::committed_opds12_configuration_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAVIOLO_OPDS12_CONFIG_ROOT", root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let marker = root.path().join("opds12-config-checkpoint");
    while !marker.exists() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned configuration child exited before checkpoint"
        );
        assert!(
            Instant::now() < deadline,
            "owned configuration checkpoint deadline"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    let bytes = std::fs::read(marker).unwrap();
    assert!(bytes.len() <= 256);
    let [p, l, s]: [u64; 3] = serde_json::from_slice(&bytes).unwrap();
    let (principal, library, source) = (
        PrincipalId(u128::from(p)),
        LibraryId(u128::from(l)),
        DiscoverySourceId::from_u64(s).unwrap(),
    );
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let first = c
            .revise_opds12_source_configuration(
                principal,
                library,
                true,
                source,
                0,
                configured("first", 65536),
            )
            .await
            .unwrap();
        assert!(first.replayed);
        assert!(!first.configuration.current);
        let second = c
            .revise_opds12_source_configuration(
                principal,
                library,
                true,
                source,
                1,
                configured("second", 131072),
            )
            .await
            .unwrap();
        assert!(second.replayed);
        assert!(second.configuration.current);
        let resolved = c
            .resolve_opds12_source_configuration(
                principal,
                library,
                true,
                first.configuration.reference,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.document.expose_secret(),
            "https://catalogue.example.test/owned.json?private-first"
        );
        assert!(
            c.list_http_acquisitions(principal, library, true, None, NonZeroU8::MIN)
                .await
                .unwrap()
                .entries
                .is_empty()
        );
    });
    block_on(owner.shutdown()).unwrap();
}
