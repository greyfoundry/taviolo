//! Compound source-private document/representation material behind the existing owner.
mod admission;
mod codec;
pub(in crate::persistence) mod pages;
use super::*;
use std::{fmt, num::NonZeroU8};

const MAX_SOURCE_PAGE_BYTES: usize = 1024 * 1024;
/// Exact noncredential adapter/version label, independent of provider identity.
#[derive(Clone, PartialEq, Eq)]
pub struct SourceAdapterTag(String);
impl SourceAdapterTag {
    /// # Errors
    /// Requires 1–64 ASCII letters/digits or `._-/`; no URI or inferred identity.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        {
            return Err(AcquisitionError::InvalidSourceMaterial);
        }
        Ok(Self(value.to_owned()))
    }
    /// Explicit private observation for trusted adapter composition; do not log.
    #[must_use]
    pub fn expose_tag(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for SourceAdapterTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SourceAdapterTag([REDACTED])")
    }
}
/// Original decoded field and independently known signed source timestamp.
/// Native nonnegative publication projection remains separate.
pub struct SourcePublicationInput {
    pub raw: Option<String>,
    pub unix_seconds: Option<i64>,
}
pub struct SourceRepresentationInput {
    pub source: super::super::super::SourceUri,
    pub media_type: Option<String>,
    pub declared_length: Option<u64>,
}
pub struct SourceItemMaterialInput {
    pub publication: SourcePublicationInput,
    pub representations: Vec<SourceRepresentationInput>,
}
/// Complete source material aligned exactly to every raw page observation.
/// Source navigation is unrelated to native page retry/predecessor positions.
pub struct RecurringSourcePageInput {
    pub page: RecurringPageInput,
    pub adapter: SourceAdapterTag,
    pub document: super::super::super::SourceUri,
    pub continuation: Option<super::super::super::SourceUri>,
    pub items: Vec<SourceItemMaterialInput>,
}
macro_rules! private_debug { ($($name:ty),+ $(,)?)=>{$(impl fmt::Debug for $name {fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result {f.write_str(concat!(stringify!($name),"([REDACTED])"))}})+}; }
private_debug!(
    SourcePublicationInput,
    SourceRepresentationInput,
    SourceItemMaterialInput,
    RecurringSourcePageInput
);
/// An immutable native representation position, never an effect permission or URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceRepresentationRef {
    pub observation: RecurringObservationRef,
    pub ordinal: NonZeroU8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourcePublicationStatus {
    Missing,
    Unrecognized,
    KnownNative,
    KnownOutsideNative,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceItemMaterialRecord {
    pub observation: RecurringObservationRef,
    pub representations: Vec<SourceRepresentationRef>,
    pub publication: SourcePublicationStatus,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringSourcePageRecord {
    pub page: RecurringPageRecord,
    pub adapter: SourceAdapterTag,
    pub has_continuation: bool,
    pub items: Vec<SourceItemMaterialRecord>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringSourcePageSaved {
    pub record: RecurringSourcePageRecord,
    pub replayed: bool,
}
pub struct ResolvedSourceDocument {
    pub adapter: SourceAdapterTag,
    pub document: super::super::super::SourceUri,
    pub continuation: Option<super::super::super::SourceUri>,
}
pub struct ResolvedSourceRepresentation {
    pub reference: SourceRepresentationRef,
    pub source: super::super::super::SourceUri,
    pub media_type: Option<String>,
    pub declared_length: Option<u64>,
}
private_debug!(ResolvedSourceDocument, ResolvedSourceRepresentation);

/// Explicit original representation plus immutable existing HTTP intent limits.
#[derive(Debug)]
pub struct RecurringSourceHttpItem {
    pub cycle: DiscoveryCycleId,
    pub representation: SourceRepresentationRef,
    pub request_key: AcquisitionKey,
    pub max_bytes: u64,
    pub max_attempts: u32,
}
/// Original logical charge/job and the exact source representation that supplied it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringSourceItemAdmission {
    pub admission: RecurringItemAdmission,
    pub representation: SourceRepresentationRef,
}

pub(in crate::persistence) enum SourceOperation {
    Admit {
        scope: Scope,
        input: Box<RecurringSourceHttpItem>,
        limits: RecurringAdmissionLimits,
    },
    Record {
        scope: Scope,
        input: Box<RecurringSourcePageInput>,
    },
    Inspect {
        scope: Scope,
        reference: DiscoveryPageRef,
    },
    Document {
        scope: Scope,
        reference: DiscoveryPageRef,
    },
    Representation {
        scope: Scope,
        reference: SourceRepresentationRef,
    },
}
impl SourceOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Admit { scope, .. }
            | Self::Record { scope, .. }
            | Self::Inspect { scope, .. }
            | Self::Document { scope, .. }
            | Self::Representation { scope, .. } => *scope,
        }
    }
}
pub(in crate::persistence) enum SourceOutcome {
    Admitted(RecurringSourceItemAdmission),
    Saved(Box<RecurringSourcePageSaved>),
    Page(Option<Box<RecurringSourcePageRecord>>),
    Document(Option<ResolvedSourceDocument>),
    Representation(Option<ResolvedSourceRepresentation>),
}
impl StoreClient {
    async fn recurring_source_material(
        &self,
        operation: SourceOperation,
    ) -> Result<SourceOutcome, RequestError<AcquisitionError>> {
        match self
            .recurring_pending(PendingOperation::Source(operation))
            .await?
        {
            PendingOutcome::Source(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Admits an explicitly chosen original representation through existing canonical HTTP admission.
    /// # Errors
    /// Fresh effects require current grants, enabled interest, current observation and hard limits.
    /// Replays retain the original full intent, representation and permanent logical charge.
    pub async fn admit_recurring_source_http_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringSourceHttpItem,
        limits: RecurringAdmissionLimits,
    ) -> Result<RecurringSourceItemAdmission, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_admission(&input).map_err(RequestError::Operation)?;
        match self
            .recurring_source_material(SourceOperation::Admit {
                scope,
                input: Box::new(input),
                limits,
            })
            .await?
        {
            SourceOutcome::Admitted(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Commits complete source-private evidence and canonical observations together.
    /// # Errors
    /// Requires current grants and valid bounded complete source/page input.
    pub async fn record_recurring_source_page(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: RecurringSourcePageInput,
    ) -> Result<RecurringSourcePageSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate(&input).map_err(RequestError::Operation)?;
        match self
            .recurring_source_material(SourceOperation::Record {
                scope,
                input: Box::new(input),
            })
            .await?
        {
            SourceOutcome::Saved(value) => Ok(*value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Copies scoped original source references without accessing private material or its key.
    /// # Errors
    /// Requires current grants and consistent native metadata.
    pub async fn inspect_recurring_source_page(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: DiscoveryPageRef,
    ) -> Result<Option<RecurringSourcePageRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_page_reference(reference).map_err(RequestError::Operation)?;
        match self
            .recurring_source_material(SourceOperation::Inspect { scope, reference })
            .await?
        {
            SourceOutcome::Page(value) => Ok(value.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Resolves the original private document/continuation, without starting a request.
    /// # Errors
    /// Requires current grants, original key and complete stored material.
    pub async fn resolve_recurring_source_document(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: DiscoveryPageRef,
    ) -> Result<Option<ResolvedSourceDocument>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_page_reference(reference).map_err(RequestError::Operation)?;
        match self
            .recurring_source_material(SourceOperation::Document { scope, reference })
            .await?
        {
            SourceOutcome::Document(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Resolves one original private representation, without authorizing acquisition.
    /// # Errors
    /// Requires current grants, original key and complete stored material.
    pub async fn resolve_recurring_source_representation(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: SourceRepresentationRef,
    ) -> Result<Option<ResolvedSourceRepresentation>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_reference(reference).map_err(RequestError::Operation)?;
        match self
            .recurring_source_material(SourceOperation::Representation { scope, reference })
            .await?
        {
            SourceOutcome::Representation(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(crate) fn validate(input: &RecurringSourcePageInput) -> Result<(), AcquisitionError> {
    super::pages::validate(&input.page)?;
    if input.items.len() != input.page.items.len() {
        return Err(AcquisitionError::InvalidSourceMaterial);
    }
    let mut bytes = input.document.expose_secret().len()
        + input
            .continuation
            .as_ref()
            .map_or(0, |v| v.expose_secret().len());
    for (observation, item) in input.page.items.iter().zip(&input.items) {
        if item.representations.len() > 16
            || item
                .publication
                .raw
                .as_ref()
                .is_some_and(|s| s.len() > 4096)
            || (item.publication.raw.is_none() && item.publication.unix_seconds.is_some())
            || item.publication.unix_seconds.filter(|v| *v >= 0) != observation.published_at
        {
            return Err(AcquisitionError::InvalidSourceMaterial);
        }
        bytes = bytes
            .checked_add(item.publication.raw.as_ref().map_or(0, String::len))
            .ok_or(AcquisitionError::InvalidSourceMaterial)?;
        for representation in &item.representations {
            if representation
                .media_type
                .as_ref()
                .is_some_and(|s| s.len() > 512 || s.chars().any(char::is_control))
            {
                return Err(AcquisitionError::InvalidSourceMaterial);
            }
            bytes = bytes
                .checked_add(
                    representation.source.expose_secret().len()
                        + representation.media_type.as_ref().map_or(0, String::len),
                )
                .ok_or(AcquisitionError::InvalidSourceMaterial)?;
        }
    }
    if bytes > MAX_SOURCE_PAGE_BYTES {
        return Err(AcquisitionError::InvalidSourceMaterial);
    }
    codec::prepare(input, &codec::Binding::maximum())?;
    Ok(())
}
pub(in crate::persistence) async fn admit_from_feed(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    context: super::super::feed_runs::ManagedFeedCycle,
    input: RecurringSourceHttpItem,
    limits: RecurringAdmissionLimits,
) -> Result<RecurringSourceItemAdmission, AcquisitionError> {
    if input.cycle != context.cycle() {
        return Err(AcquisitionError::CycleConflict);
    }
    let source = pages::metadata(c, scope, input.representation.observation.page)
        .await?
        .ok_or(AcquisitionError::RecurringCandidateUnavailable)?;
    if !matches!(source.adapter.expose_tag(), "rss2/v1" | "atom1/v1") {
        return Err(AcquisitionError::SourceMaterialInterface);
    }
    admission::admit_with_window(
        c,
        runtime,
        scope,
        input,
        limits,
        context.pending(),
        context.replay_only(),
    )
    .await
}

pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: SourceOperation,
) -> Result<SourceOutcome, AcquisitionError> {
    match operation {
        SourceOperation::Admit {
            scope,
            input,
            limits,
        } => {
            super::super::feed_runs::require_unowned_cycle(c, scope, input.cycle).await?;
            super::opds::require_absent(c, scope, input.cycle).await?;
            admission::admit(c, runtime, scope, *input, limits)
                .await
                .map(SourceOutcome::Admitted)
        }
        SourceOperation::Record { scope, input } => {
            super::super::feed_runs::require_unowned_cycle(c, scope, input.page.cycle).await?;
            super::opds::require_absent(c, scope, input.page.cycle).await?;
            pages::record(c, runtime, scope, *input)
                .await
                .map(|v| SourceOutcome::Saved(Box::new(v)))
        }
        SourceOperation::Inspect { scope, reference } => pages::metadata(c, scope, reference)
            .await
            .map(|v| SourceOutcome::Page(v.map(Box::new))),
        SourceOperation::Document { scope, reference } => {
            pages::document(c, runtime, scope, reference)
                .await
                .map(SourceOutcome::Document)
        }
        SourceOperation::Representation { scope, reference } => {
            pages::representation(c, runtime, scope, reference)
                .await
                .map(SourceOutcome::Representation)
        }
    }
}

pub(super) async fn require_plain(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<(), AcquisitionError> {
    pages::require_plain(c, scope, cycle).await
}

fn validate_page_reference(reference: DiscoveryPageRef) -> Result<(), AcquisitionError> {
    if reference.sequence.get() > i64::MAX as u64 {
        return Err(AcquisitionError::InvalidSourceMaterial);
    }
    Ok(())
}
fn validate_reference(reference: SourceRepresentationRef) -> Result<(), AcquisitionError> {
    if reference.observation.page.sequence.get() > i64::MAX as u64
        || reference.observation.ordinal.get() > 256
        || reference.ordinal.get() > 16
    {
        return Err(AcquisitionError::InvalidSourceMaterial);
    }
    Ok(())
}
pub(in crate::persistence) fn validate_admission(
    input: &RecurringSourceHttpItem,
) -> Result<(), AcquisitionError> {
    validate_reference(input.representation)?;
    if input.max_bytes == 0
        || input.max_bytes > i64::MAX as u64
        || input.max_attempts == 0
        || input.max_attempts > 65535
    {
        return Err(AcquisitionError::InvalidLimits);
    }
    Ok(())
}
pub(super) async fn insert_charge(
    c: &mut SqliteConnection,
    input: CanonicalChargeInput,
    cycle: DiscoveryCycleId,
    job: AcquisitionId,
) -> Result<(), AcquisitionError> {
    admission::insert(c, input, cycle, job).await
}
pub(super) async fn check_charge(
    c: &mut SqliteConnection,
    charge: RecurringItemCharge,
) -> Result<bool, AcquisitionError> {
    admission::check(c, charge).await
}

#[cfg(test)]
mod transaction_tests;

#[cfg(test)]
pub(in crate::persistence) async fn source_material_24_fixture_on_connection(
    c: &mut SqliteConnection,
    root: &std::path::Path,
    principal: PrincipalId,
    library: LibraryId,
    cycle: DiscoveryCycleId,
) -> Result<(RecurringSourcePageSaved, RecurringSourceItemAdmission), AcquisitionError> {
    use crate::persistence::acquisitions::SourceUri;
    let scope = Scope::new(principal, library, true).map_err(|_| AcquisitionError::Denied)?;
    crate::persistence::acquisitions::authorize(c, principal, library, true).await?;
    let mut runtime = SourceRuntime::new(root);
    let saved = pages::record(
        c,
        &mut runtime,
        scope,
        RecurringSourcePageInput {
            page: RecurringPageInput {
                cycle,
                key: DiscoveryPageKey::parse("genuine24-owned-source-page")?,
                expected_previous: 0,
                observed_at: 124,
                end: DiscoveryPageEnd::Exhausted,
                items: vec![RecurringPageItemInput {
                    identifier: SourceItemIdentifier::parse("genuine24-owned-source-item")
                        .map_err(|_| AcquisitionError::Integrity)?,
                    eligibility: DiscoveryEligibility::Eligible,
                    published_at: None,
                }],
            },
            adapter: SourceAdapterTag::parse("owned-source24/v1")?,
            document: SourceUri::from_owned("https://owned.example.test/genuine24-feed".into())?,
            continuation: None,
            items: vec![SourceItemMaterialInput {
                publication: SourcePublicationInput {
                    raw: None,
                    unix_seconds: None,
                },
                representations: vec![SourceRepresentationInput {
                    source: SourceUri::from_owned(
                        "https://owned.example.test/genuine24-media".into(),
                    )?,
                    media_type: None,
                    declared_length: Some(7),
                }],
            }],
        },
    )
    .await?;
    let admitted = admission::admit(
        c,
        &mut runtime,
        scope,
        RecurringSourceHttpItem {
            cycle,
            representation: saved.record.items[0].representations[0],
            request_key: AcquisitionKey::parse("genuine24-owned-source-job")?,
            max_bytes: 100,
            max_attempts: 2,
        },
        RecurringAdmissionLimits {
            max_pending: NonZeroU32::new(64).ok_or(AcquisitionError::Integrity)?,
            discovery_bounds: DiscoveryBounds {
                minimum_interval_seconds: NonZeroU32::new(30).ok_or(AcquisitionError::Integrity)?,
                max_recurring_items: 16,
                max_backfill_admissions: 4,
                max_recent_selection: 64,
            },
            parallelism_ceiling: NonZeroU16::new(8).ok_or(AcquisitionError::Integrity)?,
        },
    )
    .await?;
    Ok((saved, admitted))
}
