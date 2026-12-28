#[path = "managed_feed_admission/drain.rs"]
mod drain;
#[path = "managed_feed_admission/lifecycle.rs"]
mod lifecycle;
#[path = "managed_feed_admission/modes.rs"]
mod modes;
#[path = "managed_feed_admission/process.rs"]
mod process;
#[path = "managed_feed_admission/transfer.rs"]
mod transfer;

use std::{
    num::{NonZeroU8, NonZeroU16, NonZeroU32},
    time::Duration,
};
use taviolo_core::{
    jobs::JobState,
    policy::discovery::{
        CandidateOrder, DiscoveryBounds, DiscoveryCadence, DiscoveryPatch, DiscoveryPolicy,
        InitialBackfill,
    },
    security::Action,
};
use taviolo_runtime::{
    adapters::sources::feeds::FeedLimits,
    persistence::{
        acquisitions::{
            AcquisitionError, AcquisitionKey, DiscoveryEligibility, DiscoverySourceIdentifier,
            DiscoverySourceNamespace, FeedRunAdapter, FeedRunClaimDecision, FeedRunClaimLimits,
            FeedRunObserved, FeedSourceConfigurationInput, IntervalCatchUp, IntervalPolicy,
            IntervalScheduleKey, RecurringAdmissionLimits, RecurringFeedRunInput,
            RecurringSourceHttpItem, SourceUri,
        },
        local_authority::{ProvisionedScope, ProvisioningKey, provision_local_scope},
        local_profiles::{ProfileKey, ProfileParent, ProfileResolutionContext},
        recurring_interests::{
            RecurringInterestContext, RecurringInterestInput, RecurringInterestKey,
        },
        store::{RequestError, StoreOwner},
    },
    sources::http::{
        FeedRunExecutionInput, FeedRunFailureDisposition, HttpDns, HttpLimits, HttpSourceOwner,
        HttpTrust, NetworkPolicy, PinnedOrigin,
    },
};

#[path = "support/http_source.rs"]
#[expect(
    dead_code,
    reason = "This shared fixture's other protocol and held-body cases run in their own targets."
)]
mod http_source;
use http_source::{Fixture as HttpFixture, Reply, response};

fn n(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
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
fn limits() -> FeedRunClaimLimits {
    FeedRunClaimLimits {
        max_active: NonZeroU16::MIN,
        lease_seconds: NonZeroU16::new(600).unwrap(),
        feed: FeedLimits::new(65536, 64, 16, 4096, 4).unwrap(),
    }
}
fn admission_limits() -> RecurringAdmissionLimits {
    RecurringAdmissionLimits {
        max_pending: n(8),
        discovery_bounds: context().discovery_bounds,
        parallelism_ceiling: NonZeroU16::new(8).unwrap(),
    }
}
struct Setup {
    owner: StoreOwner,
    _root: tempfile::TempDir,
    scope: ProvisionedScope,
    plan: RecurringFeedRunInput,
}
impl Setup {
    fn new(uri: String) -> Self {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("managed-feed-owned").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(16).unwrap()).unwrap();
        let plan = block_on(async {
            let c = owner.client();
            c.grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            let source = c
                .register_discovery_source(
                    scope.principal,
                    scope.library,
                    true,
                    &DiscoverySourceNamespace::parse("managed-owned-account").unwrap(),
                    &DiscoverySourceIdentifier::parse("stable-managed-feed").unwrap(),
                )
                .await
                .unwrap()
                .source
                .id;
            let configuration = c
                .revise_feed_source_configuration(
                    scope.principal,
                    scope.library,
                    true,
                    source,
                    0,
                    FeedSourceConfigurationInput {
                        document: SourceUri::from_owned(uri).unwrap(),
                        limits: limits().feed,
                    },
                )
                .await
                .unwrap()
                .configuration
                .reference;
            let profile = ProfileKey::parse("managed-feed-profile").unwrap();
            c.revise_local_profile(scope.library, &profile, 0, 2)
                .await
                .unwrap();
            let interest = c
                .revise_recurring_interest(
                    scope.principal,
                    scope.library,
                    true,
                    &RecurringInterestKey::parse("managed-feed-interest").unwrap(),
                    0,
                    &RecurringInterestInput {
                        source,
                        profile: ProfileParent {
                            key: profile,
                            revision: 1,
                        },
                        enabled: true,
                        discovery: DiscoveryPatch::default(),
                    },
                )
                .await
                .unwrap()
                .snapshot;
            let schedule = c
                .revise_interval_schedule(
                    scope.principal,
                    scope.library,
                    true,
                    &IntervalScheduleKey::parse("managed-feed-interval").unwrap(),
                    0,
                    IntervalPolicy::new(100, n(60), IntervalCatchUp::All, n(4)).unwrap(),
                )
                .await
                .unwrap()
                .schedule;
            c.bind_recurring_feed_schedule(
                scope.principal,
                scope.library,
                true,
                interest.interest.id,
                schedule.reference.schedule,
            )
            .await
            .unwrap();
            RecurringFeedRunInput {
                schedule: schedule.reference,
                previous: None,
                observed_at: 100,
                interest_revision: 1,
                configuration,
                alias: None,
                context: context(),
                adapter: FeedRunAdapter::RssAtomV1,
                max_attempts: n(2),
            }
        });
        Self {
            owner,
            _root: root,
            scope,
            plan,
        }
    }
    fn observe(&self, network: &HttpFixture, origin: &str) -> FeedRunObserved {
        self.observe_with_limits(network, origin, limits())
    }
    fn observe_with_limits(
        &self,
        network: &HttpFixture,
        origin: &str,
        fresh: FeedRunClaimLimits,
    ) -> FeedRunObserved {
        let input = block_on(async {
            let c = self.owner.client();
            let run = c
                .plan_next_recurring_feed_run(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    self.plan,
                )
                .await
                .unwrap()
                .unwrap()
                .record;
            let FeedRunClaimDecision::Claimed(claim) = c
                .claim_recurring_feed_run(
                    self.scope.principal,
                    self.scope.library,
                    true,
                    run.id,
                    fresh,
                )
                .await
                .unwrap()
            else {
                panic!("missing managed source lease")
            };
            FeedRunExecutionInput {
                principal: self.scope.principal,
                library: self.scope.library,
                lease: claim.lease,
                limits: fresh,
                on_failure: FeedRunFailureDisposition::Fail,
            }
        });
        let http = HttpSourceOwner::new(
            NetworkPolicy::new(
                &[network.address.port()],
                vec![PinnedOrigin::new(origin, &[network.address.ip()]).unwrap()],
            )
            .unwrap(),
            HttpTrust::bundled().unwrap(),
            HttpLimits::new(
                NonZeroU16::new(2).unwrap(),
                Duration::from_secs(2),
                Duration::from_secs(2),
                Duration::from_secs(10),
                4,
            )
            .unwrap(),
            HttpDns::system(),
        )
        .unwrap();
        let observed = http
            .observe_feed(&self.owner, input, |_| DiscoveryEligibility::Eligible)
            .unwrap();
        http.shutdown().unwrap();
        observed
    }
}
fn body(media_origin: &str) -> Vec<u8> {
    let mut body = String::from("<rss version=\"2.0\"><channel>");
    for item in 0..6 {
        body.push_str(&format!("<item><guid>owned-managed-{item}</guid><enclosure url=\"{media_origin}/media/{item}\" type=\"application/octet-stream\" length=\"4\"/></item>"));
    }
    body.push_str("</channel></rss>");
    body.into_bytes()
}
fn item(observed: &FeedRunObserved, index: usize) -> RecurringSourceHttpItem {
    RecurringSourceHttpItem {
        cycle: observed.run.trigger.cycle.id,
        representation: observed.page.items[index].representations[0],
        request_key: AcquisitionKey::parse(&format!("owned-managed-media-{index}")).unwrap(),
        max_bytes: 1024,
        max_attempts: 2,
    }
}

#[test]
fn completed_owned_feed_admits_four_original_jobs_and_retains_two_without_weakening_the_sdk_guard()
{
    let feed = body("http://owned-managed-media.test");
    let network = HttpFixture::new(move |request| {
        assert!(request.starts_with(b"GET /feed "));
        Reply::Raw(response(200, "", &feed))
    });
    let origin = format!("http://owned-managed-feed.test:{}", network.address.port());
    let f = Setup::new(format!("{origin}/feed"));
    let observed = f.observe(&network, &origin);
    assert_eq!(observed.run.state, JobState::Completed);
    assert_eq!(observed.page.page.observations.len(), 6);
    block_on(async {
        let c = f.owner.client();
        assert_eq!(
            c.admit_recurring_source_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                item(&observed, 0),
                admission_limits()
            )
            .await
            .unwrap_err(),
            RequestError::Operation(AcquisitionError::FeedRunInterface)
        );
        let mut first = None;
        let mut jobs = std::collections::BTreeSet::new();
        for index in 0..4 {
            let saved = c
                .admit_recurring_feed_http_item(
                    f.scope.principal,
                    f.scope.library,
                    true,
                    observed.run.id,
                    item(&observed, index),
                    admission_limits(),
                )
                .await
                .unwrap();
            assert!(!saved.admission.replayed);
            assert_eq!(saved.admission.charge.cycle, observed.run.trigger.cycle.id);
            assert_eq!(saved.admission.charge.ordinal.get(), index as u32 + 1);
            assert_eq!(saved.representation, item(&observed, index).representation);
            assert!(jobs.insert(saved.admission.charge.job.get()));
            if index == 0 {
                first = Some(saved);
            }
        }
        assert!(
            c.admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.id,
                item(&observed, 4),
                admission_limits()
            )
            .await
            .is_err()
        );
        let replay = c
            .admit_recurring_feed_http_item(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.id,
                item(&observed, 0),
                admission_limits(),
            )
            .await
            .unwrap();
        assert!(replay.admission.replayed);
        assert_eq!(replay.admission.charge, first.unwrap().admission.charge);
        let pending = c
            .inspect_recurring_pending(
                f.scope.principal,
                f.scope.library,
                true,
                observed.run.policy.interest.interest.id,
                None,
                NonZeroU16::new(16).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pending.items.len(), 2);
        assert!(
            pending.items.iter().all(|item| item.admission.is_none()
                && item.eligibility == DiscoveryEligibility::Eligible)
        );
        assert_eq!(
            c.list_http_acquisitions(
                f.scope.principal,
                f.scope.library,
                true,
                None,
                NonZeroU8::new(16).unwrap()
            )
            .await
            .unwrap()
            .entries
            .len(),
            4
        );
        let current = c
            .inspect_recurring_feed_run(f.scope.principal, f.scope.library, true, observed.run.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.state, JobState::Completed);
        assert_eq!(current.attempts, 1);
        assert_eq!(current.trigger.cycle.admitted, 4);
    });
    assert_eq!(network.requests().len(), 1);
    network.close();
    block_on(f.owner.shutdown()).unwrap();
}
