use super::*;
use crate::{
    adapters::sources::opds::OpdsLimits,
    persistence::{
        acquisitions::{
            DiscoveryCycleKey, DiscoverySourceIdentifier, DiscoverySourceNamespace,
            Opds2CatalogInput, Opds2SourceConfigurationInput, RecurringCyclePolicyInput,
            RecurringCyclePurpose,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        local_profiles::{
            DiscoveryProfileInput, ProfileKey, ProfileParent, ProfileResolutionContext,
        },
        recurring_interests::{
            RecurringInterestContext, RecurringInterestInput, RecurringInterestKey,
        },
        store::StoreOwner,
    },
};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        InitialBackfill,
    },
    security::Action,
    subscriptions::intervals::IntervalCatchUp,
};

pub(in crate::persistence) struct OpdsAdmissionFixture {
    pub root: tempfile::TempDir,
    pub scope: ProvisionedScope,
    pub catalog: Opds2CatalogRef,
    pub cycle: DiscoveryCycleId,
    pub interest: RecurringInterestId,
    pub limits: RecurringAdmissionLimits,
}
pub(in crate::persistence) fn opds_admission_fixture() -> OpdsAdmissionFixture {
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(
        root.path(),
        &ProvisioningKey::parse("native-opds-transaction").unwrap(),
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
    let n = |v| NonZeroU32::new(v).unwrap();
    let context = RecurringInterestContext {
        parallelism: ProfileResolutionContext {
            default_parallelism: 2,
            group_parallelism: None,
            operation_parallelism: None,
            operator_ceiling: 8,
        },
        default_discovery: DiscoveryPolicy {
            cadence: DiscoveryCadence {
                interval_seconds: n(60),
                catch_up: IntervalCatchUp::All,
            },
            recurring_item_limit: n(2),
            initial_backfill: InitialBackfill::Disabled,
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPatch::default(),
        operation_discovery: DiscoveryPatch::default(),
        discovery_bounds: DiscoveryBounds {
            minimum_interval_seconds: n(30),
            max_recurring_items: 8,
            max_backfill_admissions: 4,
            max_recent_selection: 64,
        },
    };
    let (catalog,cycle,interest)=rt.block_on(async {
        let c=owner.client();c.grant_local_action(scope.principal,scope.library,Action::CreateJob).await.unwrap();
        let source=c.register_discovery_source(scope.principal,scope.library,true,&DiscoverySourceNamespace::parse("owned-opds-native").unwrap(),&DiscoverySourceIdentifier::parse("owned-root-source").unwrap()).await.unwrap().source.id;
        let configuration=c.revise_opds2_source_configuration(scope.principal,scope.library,true,source,0,Opds2SourceConfigurationInput {document:SourceUri::from_owned("https://owned.example.test/native/catalog.json".into()).unwrap(),limits:OpdsLimits::new(65536,64,16,4096,64,8192).unwrap()}).await.unwrap().configuration.reference;
        let bytes=br#"{"metadata":{"title":"owned native catalog"},"links":[{"rel":"self","href":"ignored.json"}],"publications":[{"metadata":{"title":"one","identifier":"urn:owned:native:one","published":"2026-12-01"},"links":[{"rel":"http://opds-spec.org/acquisition/open-access","href":"one.bin","size":999999}]},{"metadata":{"title":"two","identifier":"urn:owned:native:two"},"links":[{"rel":"http://opds-spec.org/acquisition/open-access","href":"two.bin"}]}]}"#.to_vec();
        let catalog=c.record_supplied_opds2_catalog(scope.principal,scope.library,true,0,Opds2CatalogInput::new(configuration,SourceUri::from_owned("https://owned.example.test/native/catalog.json".into()).unwrap(),bytes).unwrap()).await.unwrap().catalog.reference;
        let key=ProfileKey::parse("owned-native-opds-policy").unwrap();c.revise_discovery_profile(scope.library,&key,0,&DiscoveryProfileInput {parallelism:NonZeroU16::new(2),parent:None,discovery:DiscoveryPatch::default()}).await.unwrap();
        let interest=c.revise_recurring_interest(scope.principal,scope.library,true,&RecurringInterestKey::parse("owned-native-opds-interest").unwrap(),0,&RecurringInterestInput {source,profile:ProfileParent {key,revision:1},enabled:true,discovery:DiscoveryPatch::default()}).await.unwrap().snapshot.interest.id;
        let cycle=c.open_discovery_cycle(scope.principal,scope.library,true,&DiscoveryCycleKey::parse("owned-native-opds-cycle").unwrap(),n(2)).await.unwrap().cycle.id;
        c.bind_recurring_cycle_policy(scope.principal,scope.library,true,RecurringCyclePolicyInput {cycle,interest,revision:1,purpose:RecurringCyclePurpose::Recurring,alias:None,context}).await.unwrap();
        owner.shutdown().await.unwrap();(catalog,cycle,interest)
    });
    OpdsAdmissionFixture {
        root,
        scope,
        catalog,
        cycle,
        interest,
        limits: RecurringAdmissionLimits {
            max_pending: n(8),
            discovery_bounds: context.discovery_bounds,
            parallelism_ceiling: NonZeroU16::new(8).unwrap(),
        },
    }
}
