//! Read-only JSON projections of declared configuration metadata on owned state.
use serde_json::{Value, json};
use std::{
    num::{NonZeroU16, NonZeroU64},
    path::Path,
};
use taviolo_core::security::Action;
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, NativeContentError},
    persistence::{
        acquisitions::{
            AcquisitionError, DiscoverySourceId, DiscoverySourceIdentifier,
            DiscoverySourceNamespace, FeedSourceConfigurationRef, Opds2SourceConfigurationRef,
            Opds12SourceConfigurationRef,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        store::{RequestError, StoreOwner},
    },
};

const FAMILIES: [&str; 3] = ["feed", "opds2", "opds12"];

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}
fn config(root: &Path) -> BootstrapConfig {
    BootstrapConfig::from_json(
        &serde_json::to_vec(&json!({
            "schema_version":1,"state_root":root,"max_parallelism":2
        }))
        .unwrap(),
    )
    .unwrap()
}
fn limits(family: &str, later: bool) -> Value {
    // Literal independent selected input distinguishes every field and family.
    match (family, later) {
        ("feed", false) => {
            json!({"bytes":65536,"entries":37,"depth":11,"text":2048,"representations":7})
        }
        ("feed", true) => {
            json!({"bytes":131072,"entries":39,"depth":13,"text":4096,"representations":9})
        }
        ("opds2", false) => {
            json!({"bytes":131072,"publications":41,"depth":13,"text":4096,"links":19,"nodes":8192})
        }
        ("opds2", true) => {
            json!({"bytes":262144,"publications":47,"depth":17,"text":8192,"links":23,"nodes":16384})
        }
        ("opds12", false) => {
            json!({"bytes":262144,"entries":43,"depth":17,"text":8192,"links":23,"events":16384,"attributes":31,"namespaces":127})
        }
        ("opds12", true) => {
            json!({"bytes":524288,"entries":53,"depth":19,"text":16384,"links":29,"events":32768,"attributes":41,"namespaces":255})
        }
        _ => unreachable!(),
    }
}
fn read(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    source: DiscoverySourceId,
    family: &str,
    revision: Option<NonZeroU64>,
) -> Result<Option<String>, NativeContentError> {
    match (family, revision) {
        ("feed", Some(revision)) => native::inspect_feed_source_configuration_json_v1(
            config,
            scope,
            FeedSourceConfigurationRef { source, revision },
        ),
        ("feed", None) => {
            native::inspect_feed_source_configuration_head_json_v1(config, scope, source)
        }
        ("opds2", Some(revision)) => native::inspect_opds2_source_configuration_json_v1(
            config,
            scope,
            Opds2SourceConfigurationRef { source, revision },
        ),
        ("opds2", None) => {
            native::inspect_opds2_source_configuration_head_json_v1(config, scope, source)
        }
        ("opds12", Some(revision)) => native::inspect_opds12_source_configuration_json_v1(
            config,
            scope,
            Opds12SourceConfigurationRef { source, revision },
        ),
        ("opds12", None) => {
            native::inspect_opds12_source_configuration_head_json_v1(config, scope, source)
        }
        _ => unreachable!(),
    }
}
fn expected(
    family: &str,
    source: DiscoverySourceId,
    revision: u64,
    time: i64,
    current: bool,
    later: bool,
) -> Value {
    json!({"api_major":1,"configuration":{"kind":family,"metadata":{
        "source_id":source.get().to_string(),"revision":revision.to_string(),
        "recorded_at_unix_seconds":time.to_string(),"current":current
    },"limits":limits(family,later)}})
}

struct Fixture {
    root: tempfile::TempDir,
    scope: ProvisionedScope,
    other: ProvisionedScope,
    source: DiscoverySourceId,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("source-wire-fixture").unwrap(),
        )
        .unwrap();
        let other = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("source-wire-other").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let source = runtime().block_on(async {
            let client = owner.client();
            for current in [scope, other] {
                client
                    .grant_local_action(current.principal, current.library, Action::CreateJob)
                    .await
                    .unwrap();
            }
            let mut sources = Vec::new();
            for name in ["padding", "configured-input"] {
                sources.push(
                    client
                        .register_discovery_source(
                            scope.principal,
                            scope.library,
                            true,
                            &DiscoverySourceNamespace::parse("source-wire-fixture").unwrap(),
                            &DiscoverySourceIdentifier::parse(name).unwrap(),
                        )
                        .await
                        .unwrap()
                        .source
                        .id,
                );
            }
            owner.shutdown().await.unwrap();
            sources[1]
        });
        Self {
            root,
            scope,
            other,
            source,
        }
    }
    fn config(&self) -> BootstrapConfig {
        config(self.root.path())
    }
    fn closed(&self) {
        let owner = StoreOwner::open(self.root.path(), NonZeroU16::MIN).unwrap();
        runtime().block_on(owner.shutdown()).unwrap();
    }
    fn revise(&self, family: &str, expected: u64, later: bool) -> i64 {
        let body=serde_json::to_vec(&json!({
            "document":format!("https://configured.example.test/{family}?owned-revision-{expected}"),
            "limits":limits(family,later)
        })).unwrap();
        let cfg = self.config();
        match family {
            "feed" => {
                native::revise_feed_source_configuration(
                    &cfg,
                    self.scope,
                    self.source,
                    expected,
                    native::FeedSourceConfigurationDesiredInput::from_reader(body.as_slice())
                        .unwrap(),
                )
                .unwrap()
                .configuration
                .recorded_at
            }
            "opds2" => {
                native::revise_opds2_source_configuration(
                    &cfg,
                    self.scope,
                    self.source,
                    expected,
                    native::Opds2SourceConfigurationDesiredInput::from_reader(body.as_slice())
                        .unwrap(),
                )
                .unwrap()
                .configuration
                .recorded_at
            }
            "opds12" => {
                native::revise_opds12_source_configuration(
                    &cfg,
                    self.scope,
                    self.source,
                    expected,
                    native::Opds12SourceConfigurationDesiredInput::from_reader(body.as_slice())
                        .unwrap(),
                )
                .unwrap()
                .configuration
                .recorded_at
            }
            _ => unreachable!(),
        }
    }
    fn inspect(
        &self,
        family: &str,
        revision: Option<u64>,
    ) -> Result<Option<String>, NativeContentError> {
        read(
            &self.config(),
            self.scope,
            self.source,
            family,
            revision.map(|n| NonZeroU64::new(n).unwrap()),
        )
    }
}

#[test]
fn source_configuration_json_exact_and_head_keep_every_family_ceiling_after_acknowledged_close() {
    // Wrong projection or serialization before owner closure breaks exact data/reopen.
    let f = Fixture::new();
    for family in FAMILIES {
        let time = f.revise(family, 0, false);
        for revision in [Some(1), None] {
            let value = f.inspect(family, revision).unwrap().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&value).unwrap(),
                expected(family, f.source, 1, time, true, false)
            );
            let parsed: taviolo_api::v1::source_configurations::SourceConfigurationObservation =
                serde_json::from_str(&value).unwrap();
            assert_eq!(
                serde_json::to_value(parsed).unwrap(),
                expected(family, f.source, 1, time, true, false)
            );
            f.closed();
        }
    }
}

#[test]
fn source_configuration_json_history_keeps_original_revision_and_current_head_distinct() {
    // Following the newest head for an exact old reference or copying stale current=true fails.
    let f = Fixture::new();
    for family in FAMILIES {
        let original = f.revise(family, 0, false);
        let later = f.revise(family, 1, true);
        for (revision, want) in [
            (
                Some(1),
                expected(family, f.source, 1, original, false, false),
            ),
            (Some(2), expected(family, f.source, 2, later, true, true)),
            (None, expected(family, f.source, 2, later, true, true)),
        ] {
            let value = f.inspect(family, revision).unwrap().unwrap();
            assert_eq!(serde_json::from_str::<Value>(&value).unwrap(), want);
            f.closed();
        }
        assert!(f.inspect(family, Some(3)).unwrap().is_none());
        f.closed();
    }
}

#[test]
fn source_configuration_json_missing_and_foreign_records_remain_absent() {
    // A JSON adapter must not invent a default configuration for a missing scoped observation.
    let f = Fixture::new();
    for family in FAMILIES {
        for revision in [Some(1), None] {
            assert!(f.inspect(family, revision).unwrap().is_none());
            f.closed();
        }
        f.revise(family, 0, false);
        for revision in [NonZeroU64::new(1), None] {
            assert!(
                read(&f.config(), f.other, f.source, family, revision)
                    .unwrap()
                    .is_none()
            );
            f.closed();
        }
    }
}

#[test]
fn source_configuration_json_preserves_completed_grant_denial_and_closes_on_error() {
    // Turning an ordinary denied SDK read into None/success or retaining the owner fails here.
    let f = Fixture::new();
    for family in FAMILIES {
        f.revise(family, 0, false);
    }
    native::set_download_grant(&f.config(), f.scope, false).unwrap();
    for family in FAMILIES {
        for revision in [Some(1), None] {
            assert_eq!(
                f.inspect(family, revision),
                Err(NativeContentError::Request(RequestError::Operation(
                    AcquisitionError::Denied
                )))
            );
            f.closed();
        }
    }
    native::set_download_grant(&f.config(), f.scope, true).unwrap();
    for family in FAMILIES {
        assert!(f.inspect(family, None).unwrap().is_some());
        f.closed();
    }
}

#[test]
fn source_configuration_json_nested_context_is_refused_before_state_creation() {
    // The new projection must retain the blocking native owner's existing context boundary.
    let f = Fixture::new();
    let missing = f.root.path().join("not-created");
    let cfg = config(&missing);
    runtime().block_on(async {
        for family in FAMILIES {
            for revision in [NonZeroU64::new(1), None] {
                assert_eq!(
                    read(&cfg, f.scope, f.source, family, revision),
                    Err(NativeContentError::InvalidContext)
                );
                assert!(!missing.exists());
            }
        }
    });
}
