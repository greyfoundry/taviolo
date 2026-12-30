//! Compound source observations and logical pending/admission through one owner.
mod admission;
pub(in crate::persistence) use admission::{
    drained as native_window_drained, window as native_window,
};
pub(super) mod material;
pub use material::{
    RecurringSourceHttpItem, RecurringSourceItemAdmission, RecurringSourcePageInput,
    RecurringSourcePageRecord, RecurringSourcePageSaved, ResolvedSourceDocument,
    ResolvedSourceRepresentation, SourceAdapterTag, SourceItemMaterialInput,
    SourceItemMaterialRecord, SourcePublicationInput, SourcePublicationStatus,
    SourceRepresentationInput, SourceRepresentationRef,
};
pub(super) mod opds;
pub(super) mod opds12;
#[cfg(test)]
pub(in crate::persistence) use opds::{
    opds_admission_fixture, opds_projection_30_fixture_on_connection,
};
#[cfg(test)]
pub(in crate::persistence) use opds::{opds_collection_fixture, opds_review_fixture};
pub use opds12::{
    Opds12IdentityReviewInput, Opds12IdentityReviewRecord, Opds12IdentityReviewSaved,
    Opds12OriginalIdentityKind, Opds12ProjectedIdentityResolution, Opds12ProjectedItem,
    Opds12ProjectionInput, Opds12ProjectionRecord, Opds12ProjectionSaved, Opds12PublicationStatus,
    Opds12RepresentationRef, RecurringOpds12HttpItem, RecurringOpds12ItemAdmission,
    ResolvedOpds12Representation,
};
mod pages;
#[cfg(test)]
pub(in crate::persistence) use material::source_material_24_fixture_on_connection;
pub use opds::{
    Opds2Collection, Opds2IdentityReviewInput, Opds2IdentityReviewRecord, Opds2IdentityReviewSaved,
    Opds2OriginalIdentityKind, Opds2ProjectedIdentityResolution, Opds2ProjectedItem,
    Opds2ProjectionInput, Opds2ProjectionRecord, Opds2ProjectionSaved, Opds2PublicationStatus,
    Opds2RepresentationRef, RecurringOpds2HttpItem, RecurringOpds2ItemAdmission,
    ResolvedOpds2SourceRepresentation,
};

use super::{
    AcquisitionError, AcquisitionId, AcquisitionKey, AcquisitionOperation, AcquisitionOutcome,
    AcquisitionRecord, CycleOperation, CycleOutcome, DiscoveryCycleId, DiscoveryCycleRecord,
    DiscoveryEligibility, DiscoveryPageEnd, DiscoveryPageKey, DiscoveryPageRef,
    HttpAcquisitionRequest, Scope, SourceRuntime, recurring_policy,
};
use crate::persistence::{
    catalogue::{ContentItemId, SourceItemIdentifier, SourceItemIdentityId},
    recurring_interests::{
        self, InterestOperation, InterestOutcome, RecurringInterestId, RecurringInterestSnapshot,
    },
    store::{RequestError, StoreClient},
};
use sqlx::SqliteConnection;
use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use taviolo_core::{
    policy::discovery::DiscoveryBounds,
    security::{LibraryId, PrincipalId},
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringPageItemInput {
    pub identifier: SourceItemIdentifier,
    pub eligibility: DiscoveryEligibility,
    pub published_at: Option<i64>,
}
#[derive(Clone, Debug)]
pub struct RecurringPageInput {
    pub cycle: DiscoveryCycleId,
    pub key: DiscoveryPageKey,
    pub expected_previous: u64,
    pub observed_at: i64,
    pub end: DiscoveryPageEnd,
    pub items: Vec<RecurringPageItemInput>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringObservationRef {
    pub page: DiscoveryPageRef,
    pub ordinal: NonZeroU16,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringPageObservation {
    pub ordinal: NonZeroU16,
    pub item: ContentItemId,
    pub identity: SourceItemIdentityId,
    pub identifier: SourceItemIdentifier,
    pub eligibility: DiscoveryEligibility,
    pub published_at: Option<i64>,
}
/// Original immutable interest/item charge, never a completion or custody claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringItemCharge {
    pub interest: RecurringInterestId,
    pub item: ContentItemId,
    pub identity: SourceItemIdentityId,
    pub observation: RecurringObservationRef,
    pub cycle: DiscoveryCycleId,
    pub ordinal: NonZeroU32,
    pub job: AcquisitionId,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringPageCandidate {
    pub ordinal: NonZeroU16,
    pub item: ContentItemId,
    /// Logical aggregate at this page's commit, distinct from each identity's observation.
    pub eligibility: DiscoveryEligibility,
    /// Charge in this page's cycle; later-cycle charges belong to candidate history.
    pub cycle_admission: Option<RecurringItemCharge>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringPageRecord {
    pub reference: DiscoveryPageRef,
    pub key: DiscoveryPageKey,
    pub observed_at: i64,
    pub recorded_at: i64,
    pub end: DiscoveryPageEnd,
    pub policy: super::RecurringCyclePolicySnapshot,
    pub cycle: DiscoveryCycleRecord,
    pub observations: Vec<RecurringPageObservation>,
    pub candidates: Vec<RecurringPageCandidate>,
    pub current: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringPageSaved {
    pub page: RecurringPageRecord,
    pub replayed: bool,
}
/// Opaque finite native keyset position, unrelated to provider continuation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringPendingCursor {
    interest: RecurringInterestId,
    after: u64,
    upper: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringCandidateRecord {
    pub position: NonZeroU64,
    pub interest: RecurringInterestId,
    pub item: ContentItemId,
    pub first_observation: RecurringObservationRef,
    pub last_observation: RecurringObservationRef,
    pub eligibility: DiscoveryEligibility,
    pub admission: Option<RecurringItemCharge>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringPendingPage {
    pub items: Vec<RecurringCandidateRecord>,
    pub next: Option<RecurringPendingCursor>,
}
/// Fresh hard limits for a new effect; preferences stay pinned by the cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringAdmissionLimits {
    pub max_pending: NonZeroU32,
    pub discovery_bounds: DiscoveryBounds,
    pub parallelism_ceiling: NonZeroU16,
}
#[derive(Debug)]
pub struct RecurringHttpItem {
    pub cycle: DiscoveryCycleId,
    pub item: ContentItemId,
    pub identity: SourceItemIdentityId,
    pub request_key: AcquisitionKey,
    pub request: HttpAcquisitionRequest,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringItemAdmission {
    pub charge: RecurringItemCharge,
    pub record: AcquisitionRecord,
    pub replayed: bool,
}
pub(in crate::persistence) enum PendingOperation {
    Opds2(opds::OpdsOperation),
    Opds12(opds12::Opds12Operation),
    Source(material::SourceOperation),
    Record {
        scope: Scope,
        input: RecurringPageInput,
    },
    Inspect {
        scope: Scope,
        reference: DiscoveryPageRef,
    },
    Head {
        scope: Scope,
        cycle: DiscoveryCycleId,
    },
    Pending {
        scope: Scope,
        interest: RecurringInterestId,
        cursor: Option<RecurringPendingCursor>,
        limit: NonZeroU16,
    },
    Candidate {
        scope: Scope,
        interest: RecurringInterestId,
        item: ContentItemId,
    },
    Admit {
        scope: Scope,
        input: Box<RecurringHttpItem>,
        limits: RecurringAdmissionLimits,
    },
}
impl PendingOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Opds2(op) => op.scope(),
            Self::Opds12(op) => op.scope(),
            Self::Source(op) => op.scope(),
            Self::Record { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Head { scope, .. }
            | Self::Pending { scope, .. }
            | Self::Candidate { scope, .. }
            | Self::Admit { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum PendingOutcome {
    Opds2(opds::OpdsOutcome),
    Opds12(opds12::Opds12Outcome),
    Source(material::SourceOutcome),
    Saved(Box<RecurringPageSaved>),
    Page(Option<Box<RecurringPageRecord>>),
    Pending(Box<RecurringPendingPage>),
    Candidate(Option<RecurringCandidateRecord>),
    Admitted(RecurringItemAdmission),
}
impl StoreClient {
    async fn recurring_pending(
        &self,
        op: PendingOperation,
    ) -> Result<PendingOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Pending(op)))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Pending(v)) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Records bounded raw identities, canonical observations and pending progress together.
    /// # Errors
    /// Requires current grants, an open unselected policy cycle and exact complete retries.
    pub async fn record_recurring_discovery_page(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringPageInput,
    ) -> Result<RecurringPageSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        pages::validate(&input).map_err(RequestError::Operation)?;
        match self
            .recurring_pending(PendingOperation::Record { scope, input })
            .await?
        {
            PendingOutcome::Saved(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads original raw observations and current charges in the page's cycle.
    /// # Errors
    /// Requires current scope/grants and complete compatible native history.
    pub async fn inspect_recurring_discovery_page(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: DiscoveryPageRef,
    ) -> Result<Option<RecurringPageRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if reference.sequence.get() > i64::MAX as u64 {
            return Err(RequestError::Operation(AcquisitionError::InvalidId));
        }
        match self
            .recurring_pending(PendingOperation::Inspect { scope, reference })
            .await?
        {
            PendingOutcome::Page(v) => Ok(v.map(|p| *p)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the complete last compound page without provider or key access.
    /// # Errors
    /// Requires current scope/grants and an interest-bound cycle.
    pub async fn inspect_recurring_discovery_page_head(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        cycle: DiscoveryCycleId,
    ) -> Result<Option<RecurringPageRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .recurring_pending(PendingOperation::Head { scope, cycle })
            .await?
        {
            PendingOutcome::Page(v) => Ok(v.map(|p| *p)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Inspects uncharged candidates, including unknown/ineligible ones, in finite native order.
    /// # Errors
    /// Requires current grants, matching opaque cursor and a 1..256 page limit.
    pub async fn inspect_recurring_pending(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
        cursor: Option<RecurringPendingCursor>,
        limit: NonZeroU16,
    ) -> Result<RecurringPendingPage, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        if limit.get() > 256
            || cursor.is_some_and(|c| {
                c.interest != interest || c.after > c.upper || c.upper > i64::MAX as u64
            })
        {
            return Err(RequestError::Operation(AcquisitionError::InvalidLimits));
        }
        match self
            .recurring_pending(PendingOperation::Pending {
                scope,
                interest,
                cursor,
                limit,
            })
            .await?
        {
            PendingOutcome::Pending(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads canonical candidate history and its original permanent admission receipt.
    /// # Errors
    /// Requires current scope/grants and compatible immutable observation references.
    pub async fn inspect_recurring_candidate(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        interest: RecurringInterestId,
        item: ContentItemId,
    ) -> Result<Option<RecurringCandidateRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .recurring_pending(PendingOperation::Candidate {
                scope,
                interest,
                item,
            })
            .await?
        {
            PendingOutcome::Candidate(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Admits the next eligible canonical candidate under a fixed cycle window and fresh limits.
    /// # Errors
    /// Uses existing HTTP intent/capacity checks; current disable prevents new work, not old receipts.
    pub async fn admit_recurring_http_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringHttpItem,
        limits: RecurringAdmissionLimits,
    ) -> Result<RecurringItemAdmission, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .recurring_pending(PendingOperation::Admit {
                scope,
                input: Box::new(input),
                limits,
            })
            .await?
        {
            PendingOutcome::Admitted(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) fn key(item: ContentItemId) -> Result<super::DiscoveryItemKey, AcquisitionError> {
    super::DiscoveryItemKey::parse(&format!("canonical-{}", item.get()))
        .map_err(|_| AcquisitionError::Integrity)
}
async fn interest(
    c: &mut SqliteConnection,
    scope: Scope,
    id: RecurringInterestId,
) -> Result<RecurringInterestSnapshot, AcquisitionError> {
    match recurring_interests::apply_on_connection(
        c,
        InterestOperation::current(scope.principal, scope.library, scope.permits, id)
            .map_err(recurring_policy::interest_error)?,
    )
    .await
    .map_err(recurring_policy::interest_error)?
    {
        InterestOutcome::Snapshot(Some(v)) => Ok(v),
        _ => Err(AcquisitionError::RecurringPolicyNotFound),
    }
}
async fn policy(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<super::RecurringCyclePolicySnapshot, AcquisitionError> {
    recurring_policy::read(c, scope, cycle)
        .await?
        .ok_or(AcquisitionError::RecurringPolicyNotFound)
}
async fn observation_ref(
    c: &mut SqliteConnection,
    id: i64,
    interest: RecurringInterestId,
    item: ContentItemId,
) -> Result<RecurringObservationRef, AcquisitionError> {
    let (cycle,sequence,ordinal):(i64,i64,i64)=sqlx::query_as("SELECT cycle_id,sequence,ordinal FROM recurring_observations WHERE id=? AND interest_id=? AND item_id=?").bind(id).bind(interest.get() as i64).bind(item.get() as i64).fetch_optional(c).await?.ok_or(AcquisitionError::Integrity)?;
    Ok(RecurringObservationRef {
        page: super::pages::reference(
            DiscoveryCycleId::from_u64(cycle as u64).map_err(|_| AcquisitionError::Integrity)?,
            sequence,
        )?,
        ordinal: NonZeroU16::new(u16::try_from(ordinal).map_err(|_| AcquisitionError::Integrity)?)
            .ok_or(AcquisitionError::Integrity)?,
    })
}
async fn candidate(
    c: &mut SqliteConnection,
    scope: Scope,
    interest: RecurringInterestId,
    item: ContentItemId,
) -> Result<Option<RecurringCandidateRecord>, AcquisitionError> {
    let row:Option<(i64,i64,i64,i64)>=sqlx::query_as("SELECT id,first_observation_id,last_observation_id,eligibility FROM recurring_candidates WHERE interest_id=? AND item_id=?").bind(interest.get() as i64).bind(item.get() as i64).fetch_optional(&mut *c).await?;
    let Some((position, first, last, eligibility)) = row else {
        return Ok(None);
    };
    if first > last {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(RecurringCandidateRecord {
        position: NonZeroU64::new(
            u64::try_from(position).map_err(|_| AcquisitionError::Integrity)?,
        )
        .ok_or(AcquisitionError::Integrity)?,
        interest,
        item,
        first_observation: observation_ref(c, first, interest, item).await?,
        last_observation: observation_ref(c, last, interest, item).await?,
        eligibility: DiscoveryEligibility::load(eligibility)?,
        admission: admission::read_charge(c, scope, interest, item).await?,
    }))
}
async fn pending(
    c: &mut SqliteConnection,
    scope: Scope,
    id: RecurringInterestId,
    cursor: Option<RecurringPendingCursor>,
    limit: NonZeroU16,
) -> Result<RecurringPendingPage, AcquisitionError> {
    interest(c, scope, id).await?;
    let upper = if let Some(v) = cursor {
        v.upper as i64
    } else {
        sqlx::query_scalar(
            "SELECT coalesce(max(id),0) FROM recurring_candidates WHERE interest_id=?",
        )
        .bind(id.get() as i64)
        .fetch_one(&mut *c)
        .await?
    };
    let after = cursor.map_or(0, |v| v.after as i64);
    let mut rows:Vec<(i64,i64)>=sqlx::query_as("SELECT k.id,k.item_id FROM recurring_candidates k WHERE k.interest_id=? AND k.id>? AND k.id<=? AND NOT EXISTS(SELECT 1 FROM recurring_item_charges a WHERE a.interest_id=k.interest_id AND a.item_id=k.item_id) ORDER BY k.id LIMIT ?").bind(id.get() as i64).bind(after).bind(upper).bind(i64::from(limit.get())+1).fetch_all(&mut *c).await?;
    let more = rows.len() > usize::from(limit.get());
    rows.truncate(usize::from(limit.get()));
    let mut items = Vec::with_capacity(rows.len());
    for (_, item) in rows {
        let item = ContentItemId::from_u64(item as u64).map_err(|_| AcquisitionError::Integrity)?;
        let v = candidate(c, scope, id, item)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
        if v.admission.is_some() {
            return Err(AcquisitionError::Integrity);
        }
        items.push(v);
    }
    let next = if more {
        Some(RecurringPendingCursor {
            interest: id,
            after: items
                .last()
                .ok_or(AcquisitionError::Integrity)?
                .position
                .get(),
            upper: upper as u64,
        })
    } else {
        None
    };
    Ok(RecurringPendingPage { items, next })
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    op: PendingOperation,
) -> Result<PendingOutcome, AcquisitionError> {
    match op {
        PendingOperation::Opds12(op) => opds12::apply(c, runtime, op)
            .await
            .map(PendingOutcome::Opds12),
        PendingOperation::Opds2(op) => opds::apply(c, runtime, op).await.map(PendingOutcome::Opds2),
        PendingOperation::Source(op) => material::apply(c, runtime, op)
            .await
            .map(PendingOutcome::Source),
        PendingOperation::Record { scope, input } => {
            super::feed_runs::require_unowned_cycle(c, scope, input.cycle).await?;
            material::require_plain(c, scope, input.cycle).await?;
            pages::record(c, scope, input)
                .await
                .map(|v| PendingOutcome::Saved(Box::new(v)))
        }
        PendingOperation::Inspect { scope, reference } => pages::inspect(c, scope, reference)
            .await
            .map(|v| PendingOutcome::Page(v.map(Box::new))),
        PendingOperation::Head { scope, cycle } => pages::head(c, scope, cycle)
            .await
            .map(|v| PendingOutcome::Page(v.map(Box::new))),
        PendingOperation::Pending {
            scope,
            interest,
            cursor,
            limit,
        } => pending(c, scope, interest, cursor, limit)
            .await
            .map(|v| PendingOutcome::Pending(Box::new(v))),
        PendingOperation::Candidate {
            scope,
            interest: id,
            item,
        } => {
            interest(c, scope, id).await?;
            candidate(c, scope, id, item)
                .await
                .map(PendingOutcome::Candidate)
        }
        PendingOperation::Admit {
            scope,
            input,
            limits,
        } => {
            super::feed_runs::require_unowned_cycle(c, scope, input.cycle).await?;
            material::require_plain(c, scope, input.cycle).await?;
            admission::admit(c, runtime, scope, *input, limits)
                .await
                .map(PendingOutcome::Admitted)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum CanonicalSource {
    Material(SourceRepresentationRef),
    Opds2(Opds2RepresentationRef),
    Opds12(Opds12RepresentationRef),
}
#[derive(Clone, Copy)]
pub(super) struct CanonicalChargeInput {
    pub(super) interest: RecurringInterestId,
    pub(super) item: ContentItemId,
    pub(super) identity: SourceItemIdentityId,
    pub(super) observation: i64,
    pub(super) source: Option<CanonicalSource>,
}
pub(super) async fn insert_charge(
    c: &mut SqliteConnection,
    input: CanonicalChargeInput,
    cycle: DiscoveryCycleId,
    ordinal: NonZeroU32,
    job: AcquisitionId,
) -> Result<(), AcquisitionError> {
    opds12::insert_charge(c, input, cycle, job).await?;
    opds::insert_charge(c, input, cycle, job).await?;
    material::insert_charge(c, input, cycle, job).await?;
    admission::insert(c, input, cycle, ordinal, job).await
}

#[cfg(test)]
mod transaction_tests {
    use super::*;
    use crate::persistence::{
        StateAuthority,
        acquisitions::{self, RecurringPendingFixture},
        store::StoreOwner,
    };
    use sqlx::{ConnectOptions, Connection};
    #[test]
    fn compound_page_and_all_canonical_projections_use_the_callers_held_transaction_and_rollback_with_it()
     {
        let RecurringPendingFixture {
            root,
            scope,
            policy,
            page,
        } = acquisitions::recurring_pending_fixture();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(async{let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();let context=Scope::new(scope.principal,scope.library,true).unwrap();let saved=pages::record(&mut tx,context,page.clone()).await.unwrap();assert!(!saved.replayed);let copied=pages::inspect(&mut tx,context,saved.page.reference).await.unwrap().unwrap();assert_eq!(copied,saved.page);let counts:(i64,i64,i64,i64,i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM catalogue_items),(SELECT count(*) FROM catalogue_source_items),(SELECT count(*) FROM recurring_pages),(SELECT count(*) FROM recurring_observations),(SELECT count(*) FROM recurring_identity_heads),(SELECT count(*) FROM recurring_candidates),(SELECT count(*) FROM recurring_selections),(SELECT count(*) FROM recurring_item_charges)").fetch_one(&mut *tx).await.unwrap();assert_eq!(counts,(2,2,1,2,2,2,0,0));assert!(StateAuthority::try_acquire(root.path()).is_err());assert!(sqlx::query("PRAGMA foreign_key_check").fetch_all(&mut *tx).await.unwrap().is_empty());tx.rollback().await.unwrap();c.close().await.unwrap();});
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        rt.block_on(async {
            let c = owner.client();
            assert!(
                c.inspect_recurring_discovery_page_head(
                    scope.principal,
                    scope.library,
                    true,
                    policy.cycle
                )
                .await
                .unwrap()
                .is_none()
            );
            assert!(
                c.inspect_recurring_pending(
                    scope.principal,
                    scope.library,
                    true,
                    policy.interest,
                    None,
                    NonZeroU16::new(16).unwrap()
                )
                .await
                .unwrap()
                .items
                .is_empty()
            );
            let saved = c
                .record_recurring_discovery_page(scope.principal, scope.library, true, page)
                .await
                .unwrap();
            assert!(!saved.replayed);
            assert_eq!(saved.page.observations[0].item.get(), 1);
            assert_eq!(saved.page.observations[1].item.get(), 2);
            owner.shutdown().await.unwrap();
        });
        assert!(!root.path().join("acquisition.key").exists());
    }
    #[test]
    fn compound_admission_window_job_input_original_charge_and_cycle_count_share_the_callers_held_transaction()
     {
        let RecurringPendingFixture {
            root,
            scope,
            policy,
            page,
        } = acquisitions::recurring_pending_fixture();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        let observed = rt.block_on(async {
            let page = owner
                .client()
                .record_recurring_discovery_page(scope.principal, scope.library, true, page)
                .await
                .unwrap()
                .page;
            owner.shutdown().await.unwrap();
            page.observations[0].clone()
        });
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        rt.block_on(async{let mut c=sqlx::sqlite::SqliteConnectOptions::new().filename(guard.root().join("state.sqlite3")).foreign_keys(true).pragma("trusted_schema","OFF").connect().await.unwrap();let mut tx=c.begin_with("BEGIN IMMEDIATE").await.unwrap();let mut runtime=SourceRuntime::new(guard.root());let saved=admission::admit(&mut tx,&mut runtime,Scope::new(scope.principal,scope.library,true).unwrap(),RecurringHttpItem{cycle:policy.cycle,item:observed.item,identity:observed.identity,request_key:AcquisitionKey::parse("held-compound-admission").unwrap(),request:HttpAcquisitionRequest::new(acquisitions::SourceUri::from_owned("https://fixture.invalid/held-pending".into()).unwrap(),100,2).unwrap()},RecurringAdmissionLimits{max_pending:NonZeroU32::new(16).unwrap(),discovery_bounds:policy.context.discovery_bounds,parallelism_ceiling:NonZeroU16::new(8).unwrap()}).await.unwrap();assert!(!saved.replayed);assert_eq!(saved.charge.ordinal.get(),1);let counts:(i64,i64,i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM recurring_selections),(SELECT count(*) FROM recurring_item_charges),(SELECT count(*) FROM discovery_cycle_items),(SELECT count(*) FROM acquisition_jobs),(SELECT count(*) FROM acquisition_inputs),(SELECT admitted FROM discovery_cycles WHERE id=?)").bind(policy.cycle.get() as i64).fetch_one(&mut *tx).await.unwrap();assert_eq!(counts,(1,1,1,1,1,1));assert!(StateAuthority::try_acquire(root.path()).is_err());tx.rollback().await.unwrap();drop(runtime);c.close().await.unwrap();});
        drop(guard);
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        rt.block_on(async {
            let c = owner.client();
            assert_eq!(
                c.inspect_discovery_cycle(scope.principal, scope.library, true, policy.cycle)
                    .await
                    .unwrap()
                    .unwrap()
                    .admitted,
                0
            );
            let candidate = c
                .inspect_recurring_candidate(
                    scope.principal,
                    scope.library,
                    true,
                    policy.interest,
                    observed.item,
                )
                .await
                .unwrap()
                .unwrap();
            assert!(candidate.admission.is_none());
            assert_eq!(
                c.inspect_recurring_pending(
                    scope.principal,
                    scope.library,
                    true,
                    policy.interest,
                    None,
                    NonZeroU16::new(16).unwrap()
                )
                .await
                .unwrap()
                .items
                .len(),
                2
            );
            owner.shutdown().await.unwrap();
        });
    }
}
