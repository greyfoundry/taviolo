use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        InitialBackfill,
    },
    security::Action,
    subscriptions::intervals::IntervalCatchUp,
};
use taviolo_runtime::{
    adapters::sources::opds::{OpdsLimits, OpdsLinkKind},
    persistence::{
        acquisitions::{
            AcquisitionError, AcquisitionKey, DiscoveryCycleId, DiscoveryCycleKey,
            DiscoveryEligibility, DiscoverySourceIdentifier, DiscoverySourceNamespace,
            Opds2CatalogInput, Opds2CatalogRef, Opds2ProjectionInput,
            Opds2SourceConfigurationInput, RecurringAdmissionLimits, RecurringCyclePolicyInput,
            RecurringCyclePurpose, RecurringOpds2HttpItem, SourceUri,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        local_profiles::{
            DiscoveryProfileInput, ProfileKey, ProfileParent, ProfileResolutionContext,
        },
        recurring_interests::{
            RecurringInterestContext, RecurringInterestId, RecurringInterestInput,
            RecurringInterestKey,
        },
        store::{RequestError, StoreClient, StoreOwner},
    },
};
#[path = "opds_source_admission/contracts.rs"]
mod contracts;
#[path = "opds_source_admission/metadata.rs"]
mod metadata;
#[path = "opds_source_admission/native.rs"]
mod native;
#[path = "opds_source_admission/pending.rs"]
mod pending;
#[path = "opds_source_admission/recovery.rs"]
mod recovery;
#[path = "opds_source_admission/transfer.rs"]
mod transfer;
fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
fn context() -> RecurringInterestContext {
    RecurringInterestContext {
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
            recurring_item_limit: n(4),
            initial_backfill: InitialBackfill::Disabled,
            order: CandidateOrder::OldestObserved,
        },
        group_discovery: DiscoveryPatch::default(),
        operation_discovery: DiscoveryPatch::default(),
        discovery_bounds: DiscoveryBounds {
            minimum_interval_seconds: n(30),
            max_recurring_items: 16,
            max_backfill_admissions: 4,
            max_recent_selection: 64,
        },
    }
}
fn limits() -> RecurringAdmissionLimits {
    RecurringAdmissionLimits {
        max_pending: n(16),
        discovery_bounds: context().discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}
fn document() -> SourceUri {
    SourceUri::from_owned("https://owned.example.test/actual/catalog.json?private-catalog".into())
        .unwrap()
}
fn catalog_bytes() -> Vec<u8> {
    let publications=(1..=6).map(|i|{
        let count=if i==1 {64} else {1};
        let links=(1..=count).map(|j|serde_json::json!({
            "href":format!("media/book-{i}-{j}.bin"),
            "rel":if j==count {"http://opds-spec.org/acquisition/open-access"} else {"preview"},
            "type":"application/octet-stream","size":999999,
        })).collect::<Vec<_>>();
        serde_json::json!({"metadata":{"title":format!("Owned book {i}"),"identifier":format!("urn:owned:book:{i}"),"published":"2026-12-01"},"links":links,"retained":{"notDiscarded":true}})
    }).collect::<Vec<_>>();
    serde_json::to_vec(&serde_json::json!({"metadata":{"title":"Owned catalog"},"links":[{"rel":"self","href":"ignored-self.json"},{"rel":"next","href":"{?page}","templated":true}],"publications":publications})).unwrap()
}
struct Setup {
    root: tempfile::TempDir,
    scope: ProvisionedScope,
    owner: StoreOwner,
    interest: RecurringInterestId,
    cycle: DiscoveryCycleId,
    catalog: Opds2CatalogRef,
}
impl Setup {
    fn new() -> Self {
        Self::with_bytes(catalog_bytes())
    }
    fn with_bytes(bytes: Vec<u8>) -> Self {
        Self::with_inputs(
            bytes,
            document().expose_secret().to_owned(),
            document().expose_secret().to_owned(),
        )
    }
    fn with_inputs(bytes: Vec<u8>, initial: String, supplied_base: String) -> Self {
        Self::at_root(tempfile::tempdir().unwrap(), bytes, initial, supplied_base)
    }
    fn at_root(
        root: tempfile::TempDir,
        bytes: Vec<u8>,
        initial: String,
        supplied_base: String,
    ) -> Self {
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("owned-opds-admission").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let (interest, cycle, catalog) = block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let source = c
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoverySourceNamespace::parse("owned-opds-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("stable-root-catalog").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            let configuration = c
                .revise_opds2_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    Opds2SourceConfigurationInput {
                        document: SourceUri::from_owned(initial).unwrap(),
                        limits: OpdsLimits::new(4194304, 256, 64, 65536, 64, 65536).unwrap(),
                    },
                )
                .await
                .unwrap()
                .configuration
                .reference;
            let catalog = c
                .record_supplied_opds2_catalog(
                    scope.principal,
                    scope.library,
                    true,
                    0,
                    Opds2CatalogInput::new(
                        configuration,
                        SourceUri::from_owned(supplied_base).unwrap(),
                        bytes,
                    )
                    .unwrap(),
                )
                .await
                .unwrap()
                .catalog
                .reference;
            let key = ProfileKey::parse("owned-opds-policy").unwrap();
            c.revise_discovery_profile(
                scope.library,
                &key,
                0,
                &DiscoveryProfileInput {
                    parallelism: NonZeroU16::new(2),
                    parent: None,
                    discovery: DiscoveryPatch {
                        recurring_item_limit: Some(n(4)),
                        order: Some(CandidateOrder::OldestObserved),
                        ..DiscoveryPatch::default()
                    },
                },
            )
            .await
            .unwrap();
            let interest = c
                .revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &RecurringInterestKey::parse("owned-opds-interest").unwrap(),
                    0,
                    &RecurringInterestInput {
                        source,
                        profile: ProfileParent { key, revision: 1 },
                        enabled: true,
                        discovery: DiscoveryPatch::default(),
                    },
                )
                .await
                .unwrap()
                .snapshot
                .interest
                .id;
            let cycle = c
                .open_discovery_cycle(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoveryCycleKey::parse("owned-opds-cycle").unwrap(),
                    n(4),
                )
                .await
                .unwrap()
                .cycle
                .id;
            bind(&c, scope, interest, cycle, 1).await;
            (interest, cycle, catalog)
        });
        Self {
            root,
            scope,
            owner,
            interest,
            cycle,
            catalog,
        }
    }
}
async fn bind(
    c: &StoreClient,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
    cycle: DiscoveryCycleId,
    revision: u64,
) {
    c.bind_recurring_cycle_policy(
        scope.principal,
        scope.library,
        true,
        RecurringCyclePolicyInput {
            cycle,
            interest,
            revision,
            purpose: RecurringCyclePurpose::Recurring,
            alias: None,
            context: context(),
        },
    )
    .await
    .unwrap();
}
fn projection(setup: &Setup) -> Opds2ProjectionInput {
    Opds2ProjectionInput {
        cycle: setup.cycle,
        catalog: setup.catalog,
        eligibility: vec![DiscoveryEligibility::Eligible; 6],
    }
}
fn capture(
    cycle: DiscoveryCycleId,
    representation: taviolo_runtime::persistence::acquisitions::Opds2RepresentationRef,
    key: &str,
) -> RecurringOpds2HttpItem {
    RecurringOpds2HttpItem {
        cycle,
        representation,
        request_key: AcquisitionKey::parse(key).unwrap(),
        max_bytes: 128,
        max_attempts: 2,
    }
}
async fn next_cycle(
    c: &StoreClient,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
    key: &str,
) -> DiscoveryCycleId {
    let cycle = c
        .open_discovery_cycle(
            scope.principal,
            scope.library,
            true,
            &DiscoveryCycleKey::parse(key).unwrap(),
            n(4),
        )
        .await
        .unwrap()
        .cycle
        .id;
    bind(c, scope, interest, cycle, 1).await;
    cycle
}

#[test]
fn native_root_projection_retains_all_choices_and_admits_only_the_explicit_original_link_with_one_charge()
 {
    let setup = Setup::new();
    let scope = setup.scope;
    let owner = setup.owner;
    block_on(async {
        let c = owner.client();
        let input = Opds2ProjectionInput {
            cycle: setup.cycle,
            catalog: setup.catalog,
            eligibility: vec![DiscoveryEligibility::Eligible; 6],
        };
        let projected = c
            .project_supplied_opds2_catalog(scope.principal, scope.library, true, input.clone())
            .await
            .unwrap();
        assert!(!projected.replayed);
        assert_eq!(projected.record.catalog.reference, setup.catalog);
        assert_eq!(projected.record.page.observations.len(), 6);
        assert_eq!(projected.record.items.len(), 6);
        assert_eq!(projected.record.items[0].representations.len(), 64);
        let representation = projected.record.items[0].representations[63];
        let resolved = c
            .resolve_opds2_source_representation(
                scope.principal,
                scope.library,
                true,
                representation,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resolved.kind, OpdsLinkKind::DirectDownload);
        assert_eq!(resolved.original_size, Some(999999));
        assert_eq!(
            resolved.source.as_ref().unwrap().expose_secret(),
            "https://owned.example.test/actual/media/book-1-64.bin"
        );
        assert_eq!(
            projected.record.page.observations[0].published_at, None,
            "date-only must not invent an instant"
        );
        let item = || RecurringOpds2HttpItem {
            cycle: setup.cycle,
            representation,
            request_key: AcquisitionKey::parse("owned-opds-first").unwrap(),
            max_bytes: 128,
            max_attempts: 2,
        };
        let first = c
            .admit_recurring_opds2_http_item(scope.principal, scope.library, true, item(), limits())
            .await
            .unwrap();
        assert!(!first.admission.replayed);
        assert_eq!(first.representation, representation);
        assert_eq!(first.admission.charge.ordinal.get(), 1);
        assert_eq!(
            c.inspect_discovery_cycle(scope.principal, scope.library, true, setup.cycle)
                .await
                .unwrap()
                .unwrap()
                .admitted,
            1
        );
        assert_eq!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                NonZeroU8::new(8).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            1
        );
        c.close_discovery_cycle(scope.principal, scope.library, true, setup.cycle)
            .await
            .unwrap();
        let replay = c
            .admit_recurring_opds2_http_item(scope.principal, scope.library, true, item(), limits())
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, first.admission.charge);
        assert_eq!(replay.admission.record.id, first.admission.record.id);
        let mut changed = item();
        changed.representation = projected.record.items[0].representations[62];
        assert_eq!(
            c.admit_recurring_opds2_http_item(
                scope.principal,
                scope.library,
                true,
                changed,
                limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::CycleConflict)
        );
        let retry = c
            .project_supplied_opds2_catalog(scope.principal, scope.library, true, input)
            .await
            .unwrap();
        assert!(retry.replayed);
        assert_eq!(retry.record.page.reference, projected.record.page.reference);
        owner.shutdown().await.unwrap();
    });
    let owner = StoreOwner::open(setup.root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let record = c
            .inspect_opds2_projection(scope.principal, scope.library, true, setup.cycle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.catalog.reference, setup.catalog);
        assert_eq!(record.items[0].representations.len(), 64);
        assert_eq!(
            c.inspect_recurring_candidate(
                scope.principal,
                scope.library,
                true,
                setup.interest,
                record.page.observations[0].item
            )
            .await
            .unwrap()
            .unwrap()
            .admission
            .unwrap()
            .ordinal
            .get(),
            1
        );
        assert_eq!(
            c.list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                NonZeroU8::new(8).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            1
        );
        owner.shutdown().await.unwrap();
    });
}
