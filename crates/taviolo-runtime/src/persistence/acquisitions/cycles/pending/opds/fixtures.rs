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

/// Constructs actual published format-30 projection/charge data before later ownership tables exist.
/// The caller holds a genuine first-30 manifest and its transaction; published native guards apply.
pub(in crate::persistence) async fn opds_projection_30_fixture_on_connection(
    c: &mut SqliteConnection,
    root: &std::path::Path,
    principal: PrincipalId,
    library: LibraryId,
    catalog: Opds2CatalogRef,
    existing_cycle: DiscoveryCycleId,
) -> Result<RecurringOpds2ItemAdmission, AcquisitionError> {
    use super::super::super::{recurring_policy, sources::opds_catalog as catalogs};
    use crate::adapters::sources::opds::{OpdsIdentity, OpdsPublicationState};
    use crate::persistence::recurring_interests::{self, InterestOperation, InterestOutcome};
    let scope = Scope::new(principal, library, true).map_err(|_| AcquisitionError::Denied)?;
    let mut runtime = SourceRuntime::new(root);
    let old = recurring_policy::read(c, scope, existing_cycle)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let op = InterestOperation::revise(
        principal,
        library,
        true,
        &RecurringInterestKey::parse("genuine30-original-opds-interest")
            .map_err(recurring_policy::interest_error)?,
        0,
        &RecurringInterestInput {
            source: catalog.source,
            profile: old.interest.profile.clone(),
            enabled: true,
            discovery: old.interest.discovery,
        },
    )
    .map_err(recurring_policy::interest_error)?;
    let interest = match recurring_interests::apply_on_connection(c, op)
        .await
        .map_err(recurring_policy::interest_error)?
    {
        InterestOutcome::Revised(v) => v.snapshot,
        _ => return Err(AcquisitionError::Integrity),
    };
    let cycle = super::super::super::open_cycle(
        c,
        scope,
        &DiscoveryCycleKey::parse("genuine30-original-opds-cycle")?,
        old.explanation.policy.recurring_item_limit,
    )
    .await?
    .cycle
    .id;
    recurring_policy::apply(
        c,
        recurring_policy::RecurringOperation::Bind {
            scope,
            input: Box::new(RecurringCyclePolicyInput {
                cycle,
                interest: interest.interest.id,
                revision: interest.revision,
                purpose: RecurringCyclePurpose::Recurring,
                alias: None,
                context: old.context,
            }),
        },
    )
    .await?;
    let original = catalogs::resolve(c, &mut runtime, scope, catalog)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if !original.catalog().groups().is_empty() || original.catalog().publications().len() != 2 {
        return Err(AcquisitionError::Integrity);
    }
    let mut items = Vec::new();
    for p in original.catalog().publications() {
        let identifier = match p.identity() {
            OpdsIdentity::Explicit(v) => v.clone(),
            _ => return Err(AcquisitionError::Integrity),
        };
        items.push(RecurringPageItemInput {
            identifier,
            eligibility: DiscoveryEligibility::Eligible,
            published_at: match p.publication().state() {
                OpdsPublicationState::Known(v) if v >= 0 => Some(v),
                _ => None,
            },
        });
    }
    let page = RecurringPageInput {
        cycle,
        key: DiscoveryPageKey::parse(&format!(
            "opds2-root-{}-{}",
            catalog.source.get(),
            catalog.revision.get()
        ))?,
        expected_previous: 0,
        observed_at: 100,
        end: DiscoveryPageEnd::Exhausted,
        items,
    };
    super::super::pages::preflight_record(c, scope, &page).await?;
    sqlx::query("INSERT INTO recurring_opds2_modes(cycle_id,source_id,kind,projected_cycle_id,recorded_at) VALUES(?,?,0,?,100)").bind(cycle.get()as i64).bind(catalog.source.get()as i64).bind(cycle.get()as i64).execute(&mut *c).await?;
    sqlx::query("INSERT INTO recurring_opds2_pages(cycle_id,sequence,interest_id,catalog_source_id,catalog_revision,observation_count,recorded_at) VALUES(?,1,?,?,?,2,100)").bind(cycle.get()as i64).bind(interest.interest.id.get()as i64).bind(catalog.source.get()as i64).bind(catalog.revision.get()as i64).execute(&mut *c).await?;
    for (i, p) in original.catalog().publications().iter().enumerate() {
        let status = match pages::publication(p.publication().state()) {
            Opds2PublicationStatus::Missing => 0,
            Opds2PublicationStatus::Unrecognized => 1,
            Opds2PublicationStatus::KnownNative => 2,
            Opds2PublicationStatus::KnownOutsideNative => 3,
            Opds2PublicationStatus::DateOnly => 4,
        };
        sqlx::query("INSERT INTO recurring_opds2_items(cycle_id,sequence,ordinal,representation_count,publication_status) VALUES(?,1,?,?,?)").bind(cycle.get()as i64).bind((i+1)as i64).bind(p.links().len()as i64).bind(status).execute(&mut *c).await?;
    }
    let saved = super::super::pages::record(c, scope, page).await?;
    if saved.replayed {
        return Err(AcquisitionError::Integrity);
    }
    let record = pages::metadata(c, scope, cycle)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let representation = record.items[0].representations[0];
    let link = original.catalog().publications()[0]
        .links()
        .first()
        .ok_or(AcquisitionError::Integrity)?;
    if link.kind() != OpdsLinkKind::DirectDownload {
        return Err(AcquisitionError::Integrity);
    }
    let source = SourceUri::from_owned(
        link.address()
            .ok_or(AcquisitionError::Integrity)?
            .expose_address()
            .to_owned(),
    )?;
    let admission = super::super::admission::admit_with_source(
        c,
        &mut runtime,
        scope,
        RecurringHttpItem {
            cycle,
            item: record.page.observations[0].item,
            identity: record.page.observations[0].identity,
            request_key: AcquisitionKey::parse("genuine30-original-opds-charge")?,
            request: HttpAcquisitionRequest::new(source, 128, 2)?,
        },
        RecurringAdmissionLimits {
            max_pending: NonZeroU32::new(64).unwrap(),
            discovery_bounds: old.context.discovery_bounds,
            parallelism_ceiling: NonZeroU16::new(old.context.parallelism.operator_ceiling)
                .ok_or(AcquisitionError::Integrity)?,
        },
        Some(CanonicalSource::Opds2(representation)),
    )
    .await?;
    Ok(RecurringOpds2ItemAdmission {
        admission,
        representation,
    })
}
