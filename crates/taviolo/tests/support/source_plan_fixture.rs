use std::{num::NonZeroU32, path::PathBuf};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native,
    persistence::{
        acquisitions::{
            DiscoverySourceAliasRef, DiscoverySourceId, IntervalCatchUp, IntervalPolicy,
            IntervalScheduleRef,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
    },
};
pub struct Fixture {
    pub _directory: tempfile::TempDir,
    pub root: PathBuf,
    pub path: PathBuf,
    pub scope: ProvisionedScope,
    pub source: DiscoverySourceId,
    pub schedule: IntervalScheduleRef,
    pub interest: u64,
    pub alias: DiscoverySourceAliasRef,
}
impl Fixture {
    pub fn new(family: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        let scope = provision_local_scope(
            &root,
            &ProvisioningKey::parse("owned-source-plan-fixture").unwrap(),
        )
        .unwrap();
        let path = directory.path().join("operator.json");
        std::fs::write(
            &path,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":8}),
            )
            .unwrap(),
        )
        .unwrap();
        let cfg = BootstrapConfig::from_file(&path).unwrap();
        native::set_download_grant(&cfg, scope, true).unwrap();
        let identity = native::DiscoverySourceIdentityInput::from_reader(
            br#"{"namespace":"source-plan-fixture","identifier":"private-source"}"#.as_slice(),
        )
        .unwrap();
        let source = native::register_discovery_source(&cfg, scope, &identity)
            .unwrap()
            .source
            .id;
        let profile = native::DiscoveryProfileDesiredInput::from_reader(
            br#"{"key":"private-plan-profile","parallelism":2,"discovery":{}}"#.as_slice(),
        )
        .unwrap();
        native::revise_discovery_profile(&cfg, scope.library, 0, &profile).unwrap();
        let desired=serde_json::json!({"key":"private-plan-interest","source":source.get(),"profile":{"key":"private-plan-profile","revision":1},"enabled":true,"discovery":{}}).to_string();
        let interest = native::revise_recurring_interest(
            &cfg,
            scope,
            0,
            &native::RecurringInterestDesiredInput::from_reader(desired.as_bytes()).unwrap(),
        )
        .unwrap()
        .snapshot
        .interest
        .id
        .get();
        let name = native::IntervalScheduleNameInput::from_reader(
            br#"{"key":"private-plan-schedule"}"#.as_slice(),
        )
        .unwrap();
        let schedule = native::revise_interval_schedule(
            &cfg,
            scope,
            &name,
            0,
            IntervalPolicy::new(
                100,
                NonZeroU32::new(60).unwrap(),
                IntervalCatchUp::All,
                NonZeroU32::new(4).unwrap(),
            )
            .unwrap(),
        )
        .unwrap()
        .schedule
        .reference;
        let name = native::DiscoverySourceAliasNameInput::from_reader(
            br#"{"namespace":"source-plan-fixture","alias":"private-plan-alias"}"#.as_slice(),
        )
        .unwrap();
        let alias = native::revise_discovery_source_alias(&cfg, scope, &name, 0, Some(source), 50)
            .unwrap()
            .alias
            .reference;
        let f = Self {
            _directory: directory,
            root,
            path,
            scope,
            source,
            schedule,
            interest,
            alias,
        };
        f.revise_configuration(family, 0, "original");
        f
    }
    pub fn revise_configuration(&self, family: &str, expected: u64, tag: &str) {
        let cfg = BootstrapConfig::from_file(&self.path).unwrap();
        let limits = match family {
            "feed" => {
                serde_json::json!({"bytes":65536,"entries":64,"depth":16,"text":4096,"representations":4})
            }
            "opds2" => {
                serde_json::json!({"bytes":65536,"publications":64,"depth":16,"text":4096,"links":32,"nodes":8192})
            }
            _ => {
                serde_json::json!({"bytes":65536,"entries":64,"depth":16,"text":4096,"links":32,"events":8192,"attributes":32,"namespaces":256})
            }
        };
        let body=serde_json::json!({"document":format!("https://owned-source-plan.test/private-{tag}"),"limits":limits}).to_string();
        match family {
            "feed" => {
                native::revise_feed_source_configuration(
                    &cfg,
                    self.scope,
                    self.source,
                    expected,
                    native::FeedSourceConfigurationDesiredInput::from_reader(body.as_bytes())
                        .unwrap(),
                )
                .unwrap();
            }
            "opds2" => {
                native::revise_opds2_source_configuration(
                    &cfg,
                    self.scope,
                    self.source,
                    expected,
                    native::Opds2SourceConfigurationDesiredInput::from_reader(body.as_bytes())
                        .unwrap(),
                )
                .unwrap();
            }
            _ => {
                native::revise_opds12_source_configuration(
                    &cfg,
                    self.scope,
                    self.source,
                    expected,
                    native::Opds12SourceConfigurationDesiredInput::from_reader(body.as_bytes())
                        .unwrap(),
                )
                .unwrap();
            }
        }
    }
    pub fn recipe(
        &self,
        observed_at: i64,
        previous: Option<u64>,
        configuration_revision: u64,
    ) -> serde_json::Value {
        serde_json::json!({"schedule":{"id":self.schedule.schedule.get(),"revision":self.schedule.revision.get()},"previous":previous.map_or(serde_json::json!({"kind":"first"}),|tick|serde_json::json!({"kind":"after","tick":tick})),"observed_at":observed_at,"interest_revision":1,"configuration":{"source":self.source.get(),"revision":configuration_revision},"alias":{"kind":"exact","id":self.alias.alias.get(),"revision":self.alias.revision.get()},"max_attempts":2,"context":{"default_parallelism":2,"default_discovery":{"cadence":{"interval_seconds":60,"catch_up":"all"},"recurring_item_limit":4,"initial_backfill":{"kind":"disabled"},"order":"oldest_observed"},"bounds":{"minimum_interval_seconds":30,"max_recurring_items":16,"max_backfill_admissions":4,"max_recent_selection":64}}})
    }
}
