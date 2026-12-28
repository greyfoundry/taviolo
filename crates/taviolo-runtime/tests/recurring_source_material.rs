use std::{
    num::{NonZeroU8, NonZeroU16, NonZeroU32},
    path::Path,
};
use taviolo_core::{
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        InitialBackfill,
    },
    security::Action,
    subscriptions::intervals::IntervalCatchUp,
};
use taviolo_runtime::persistence::{
    acquisitions::{
        AcquisitionKey, DiscoveryCycleId, DiscoveryCycleKey, DiscoveryEligibility,
        DiscoveryPageEnd, DiscoveryPageKey, DiscoverySourceIdentifier, DiscoverySourceNamespace,
        RecurringAdmissionLimits, RecurringCyclePolicyInput, RecurringCyclePurpose,
        RecurringPageInput, RecurringPageItemInput, RecurringSourceHttpItem,
        RecurringSourcePageInput, SourceAdapterTag, SourceItemMaterialInput,
        SourcePublicationInput, SourceRepresentationInput, SourceUri,
    },
    catalogue::SourceItemIdentifier,
    local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
    local_profiles::{DiscoveryProfileInput, ProfileKey, ProfileParent, ProfileResolutionContext},
    recurring_interests::{
        RecurringInterestContext, RecurringInterestId, RecurringInterestInput, RecurringInterestKey,
    },
    store::{StoreClient, StoreOwner},
};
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
                interval_seconds: n(300),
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
fn fixture(
    root: &Path,
) -> (
    ProvisionedScope,
    StoreOwner,
    RecurringInterestId,
    DiscoveryCycleId,
) {
    let scope = provision_local_scope(
        root,
        &ProvisioningKey::parse("source-material-owned").unwrap(),
    )
    .unwrap();
    let owner = StoreOwner::open(root, NonZeroU16::new(16).unwrap()).unwrap();
    let (interest, cycle) = block_on(async {
        let c = owner.client();
        c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
            .await
            .unwrap();
        let source = c
            .register_discovery_source(
                scope.principal,
                scope.library,
                true,
                &DiscoverySourceNamespace::parse("owned-feed-specific-namespace").unwrap(),
                &DiscoverySourceIdentifier::parse("owned-feed-source").unwrap(),
            )
            .await
            .unwrap()
            .source
            .id;
        let key = ProfileKey::parse("source-material-policy").unwrap();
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
                &RecurringInterestKey::parse("source-material-interest").unwrap(),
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
                &DiscoveryCycleKey::parse("source-material-cycle").unwrap(),
                n(4),
            )
            .await
            .unwrap()
            .cycle
            .id;
        bind(&c, scope, interest, cycle).await;
        (interest, cycle)
    });
    (scope, owner, interest, cycle)
}
async fn bind(
    c: &StoreClient,
    scope: ProvisionedScope,
    interest: RecurringInterestId,
    cycle: DiscoveryCycleId,
) {
    c.bind_recurring_cycle_policy(
        scope.principal,
        scope.library,
        true,
        RecurringCyclePolicyInput {
            cycle,
            interest,
            revision: 1,
            purpose: RecurringCyclePurpose::Recurring,
            alias: None,
            context: context(),
        },
    )
    .await
    .unwrap();
}
fn input(
    cycle: DiscoveryCycleId,
    key: &str,
    previous: u64,
    version: &str,
    time: i64,
) -> RecurringSourcePageInput {
    RecurringSourcePageInput {
        page: RecurringPageInput {
            cycle,
            key: DiscoveryPageKey::parse(key).unwrap(),
            expected_previous: previous,
            observed_at: time,
            end: if previous == 0 {
                DiscoveryPageEnd::More
            } else {
                DiscoveryPageEnd::Exhausted
            },
            items: vec![RecurringPageItemInput {
                identifier: SourceItemIdentifier::parse("urn:owned:source-item").unwrap(),
                eligibility: DiscoveryEligibility::Eligible,
                published_at: Some(time),
            }],
        },
        adapter: SourceAdapterTag::parse("feed/atom1-v1").unwrap(),
        document: SourceUri::from_owned(format!(
            "https://feed.example.test/archive/feed?owned-private-document-{version}"
        ))
        .unwrap(),
        continuation: Some(
            SourceUri::from_owned(format!(
                "https://feed.example.test/next?owned-private-cursor-{version}"
            ))
            .unwrap(),
        ),
        items: vec![SourceItemMaterialInput {
            publication: SourcePublicationInput {
                raw: Some(format!("1970-01-01T00:02:{:02}Z", time - 120)),
                unix_seconds: Some(time),
            },
            representations: vec![SourceRepresentationInput {
                source: SourceUri::from_owned(format!(
                    "https://media.example.test/clip?owned-private-address-{version}"
                ))
                .unwrap(),
                media_type: Some("application/octet-stream".into()),
                declared_length: Some(17),
            }],
        }],
    }
}

#[test]
fn complete_source_page_retains_private_original_document_and_representation_across_new_observations_and_reopen()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, _interest, cycle) = fixture(root.path());
    let (reference, representation) = block_on(async {
        let c = owner.client();
        let first = c
            .record_recurring_source_page(
                scope.principal,
                scope.library,
                true,
                input(cycle, "first-material-page", 0, "first", 123),
            )
            .await
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.record.page.observations.len(), 1);
        assert_eq!(first.record.items.len(), 1);
        assert!(first.record.has_continuation);
        let reference = first.record.page.reference;
        let representation = first.record.items[0].representations[0];
        let old = c
            .resolve_recurring_source_representation(
                scope.principal,
                scope.library,
                true,
                representation,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            old.source.expose_secret(),
            "https://media.example.test/clip?owned-private-address-first"
        );
        assert_eq!(old.media_type.as_deref(), Some("application/octet-stream"));
        assert_eq!(old.declared_length, Some(17));
        assert!(!format!("{old:?} {:?}", first.record).contains("owned-private"));
        c.record_recurring_source_page(
            scope.principal,
            scope.library,
            true,
            input(cycle, "second-material-page", 1, "second", 124),
        )
        .await
        .unwrap();
        let replay = c
            .record_recurring_source_page(
                scope.principal,
                scope.library,
                true,
                input(cycle, "first-material-page", 0, "first", 123),
            )
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.record.page.reference, reference);
        (reference, representation)
    });
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let metadata = c
            .inspect_recurring_source_page(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(metadata.items[0].representations, [representation]);
        assert!(!format!("{metadata:?}").contains("owned-private"));
        let private = c
            .resolve_recurring_source_representation(
                scope.principal,
                scope.library,
                true,
                representation,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            private.source.expose_secret(),
            "https://media.example.test/clip?owned-private-address-first"
        );
        let document = c
            .resolve_recurring_source_document(scope.principal, scope.library, true, reference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            document.document.expose_secret(),
            "https://feed.example.test/archive/feed?owned-private-document-first"
        );
        assert_eq!(
            document.continuation.unwrap().expose_secret(),
            "https://feed.example.test/next?owned-private-cursor-first"
        );
    });
    block_on(owner.shutdown()).unwrap();
}

fn limits() -> RecurringAdmissionLimits {
    RecurringAdmissionLimits {
        max_pending: n(32),
        discovery_bounds: context().discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}
#[test]
fn six_source_representations_four_original_charges_and_two_later_admissions_survive_reopen_without_rediscovery()
 {
    let root = tempfile::tempdir().unwrap();
    let (scope, owner, interest, cycle) = fixture(root.path());
    let (representations, first_jobs) = block_on(async {
        let c = owner.client();
        let mut page = input(cycle, "source-six-observations", 0, "snapshot", 123);
        page.page.end = DiscoveryPageEnd::Exhausted;
        page.continuation = None;
        page.items.clear();
        page.page.items.clear();
        for i in 1..=6 {
            let mut entry = input(
                cycle,
                "source-six-observations",
                0,
                &format!("item-{i}"),
                123,
            );
            let mut observed = entry.page.items.remove(0);
            observed.identifier =
                SourceItemIdentifier::parse(&format!("urn:owned:source-item-{i}")).unwrap();
            page.page.items.push(observed);
            page.items.push(entry.items.remove(0));
        }
        let saved = c
            .record_recurring_source_page(scope.principal, scope.library, true, page)
            .await
            .unwrap();
        let representations = saved
            .record
            .items
            .iter()
            .map(|v| v.representations[0])
            .collect::<Vec<_>>();
        let mut jobs = Vec::new();
        for (i, representation) in representations.iter().take(4).copied().enumerate() {
            let admitted = c
                .admit_recurring_source_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    RecurringSourceHttpItem {
                        cycle,
                        representation,
                        request_key: AcquisitionKey::parse(&format!("source-first-{i}")).unwrap(),
                        max_bytes: 1024,
                        max_attempts: 2,
                    },
                    limits(),
                )
                .await
                .unwrap();
            assert!(!admitted.admission.replayed);
            assert_eq!(admitted.representation, representation);
            assert_eq!(
                admitted.admission.charge.observation,
                representation.observation
            );
            jobs.push(admitted.admission.record.id);
        }
        let pending = c
            .inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                interest,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 2);
        c.close_discovery_cycle(scope.principal, scope.library, true, cycle)
            .await
            .unwrap();
        (representations, jobs)
    });
    block_on(owner.shutdown()).unwrap();
    let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
    block_on(async {
        let c = owner.client();
        let later = c
            .open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                &DiscoveryCycleKey::parse("source-later-cycle").unwrap(),
                n(4),
            )
            .await
            .unwrap()
            .cycle
            .id;
        bind(&c, scope, interest, later).await;
        for (i, representation) in representations.iter().copied().take(4).enumerate() {
            let replay = c
                .admit_recurring_source_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    RecurringSourceHttpItem {
                        cycle,
                        representation,
                        request_key: AcquisitionKey::parse(&format!("source-first-{i}")).unwrap(),
                        max_bytes: 1024,
                        max_attempts: 2,
                    },
                    limits(),
                )
                .await
                .unwrap();
            assert!(replay.admission.replayed);
            assert_eq!(replay.admission.record.id, first_jobs[i]);
        }
        for (i, representation) in representations.iter().copied().skip(4).enumerate() {
            let admitted = c
                .admit_recurring_source_http_item(
                    scope.principal,
                    scope.library,
                    true,
                    RecurringSourceHttpItem {
                        cycle: later,
                        representation,
                        request_key: AcquisitionKey::parse(&format!("source-later-{i}")).unwrap(),
                        max_bytes: 1024,
                        max_attempts: 2,
                    },
                    limits(),
                )
                .await
                .unwrap();
            assert!(!admitted.admission.replayed);
            assert_eq!(admitted.admission.charge.cycle, later);
        }
        assert!(
            c.inspect_recurring_pending(
                scope.principal,
                scope.library,
                true,
                interest,
                None,
                NonZeroU16::new(16).unwrap()
            )
            .await
            .unwrap()
            .items
            .is_empty()
        );
        assert!(
            c.inspect_recurring_discovery_page_head(scope.principal, scope.library, true, later)
                .await
                .unwrap()
                .is_none()
        );
        let jobs = c
            .list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                None,
                NonZeroU8::new(32).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(jobs.entries.len(), 6);
    });
    block_on(owner.shutdown()).unwrap();
}

#[path = "recurring_source_material/contracts.rs"]
mod contracts;

#[path = "recurring_source_material/recovery.rs"]
mod recovery;

#[path = "recurring_source_material/owned_feed.rs"]
mod owned_feed;
