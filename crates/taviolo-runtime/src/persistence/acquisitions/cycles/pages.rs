//! Bounded immutable observations with current original-charge joins.
use super::{
    AcquisitionError, AcquisitionId, AcquisitionKey, AcquisitionOperation, AcquisitionOutcome,
    CycleOperation, CycleOutcome, DiscoveryCycleId, DiscoveryCycleRecord,
    DiscoveryCycleSourceRecord, DiscoveryItemKey, Scope,
};
use crate::persistence::store::{RequestError, StoreClient};
use sqlx::SqliteConnection;
use std::{
    collections::BTreeSet,
    fmt,
    num::{NonZeroU16, NonZeroU32, NonZeroU64},
};
use taviolo_core::security::{LibraryId, PrincipalId};

/// Noncredential scoped page retry key, never a provider resume token.
#[derive(Clone, PartialEq, Eq)]
pub struct DiscoveryPageKey(String);
impl DiscoveryPageKey {
    pub(super) fn storage_key(&self) -> &str {
        &self.0
    }
    /// # Errors
    /// Requires 1..64 case-sensitive ASCII letters/digits/dot/underscore/hyphen.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        AcquisitionKey::parse(value).map(|v| Self(v.0))
    }
}
impl fmt::Debug for DiscoveryPageKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiscoveryPageKey([REDACTED])")
    }
}
/// Historical caller observation, not effect permission or profile enforcement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryEligibility {
    Undetermined,
    Eligible,
    Ineligible,
}
impl DiscoveryEligibility {
    pub(super) fn stored(self) -> i64 {
        match self {
            Self::Undetermined => 0,
            Self::Eligible => 1,
            Self::Ineligible => 2,
        }
    }
    pub(super) fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            0 => Ok(Self::Undetermined),
            1 => Ok(Self::Eligible),
            2 => Ok(Self::Ineligible),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}
/// Explicit adapter observation; Exhausted is not permanent source withdrawal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscoveryPageEnd {
    More,
    Exhausted,
}
impl DiscoveryPageEnd {
    pub(super) fn stored(self) -> i64 {
        match self {
            Self::More => 0,
            Self::Exhausted => 1,
        }
    }
    pub(super) fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            0 => Ok(Self::More),
            1 => Ok(Self::Exhausted),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryPageItemInput {
    pub item: DiscoveryItemKey,
    pub eligibility: DiscoveryEligibility,
}
/// Complete bounded retry body; previous0 starts the local receipt sequence.
#[derive(Clone, Debug)]
pub struct DiscoveryPageInput {
    pub cycle: DiscoveryCycleId,
    pub key: DiscoveryPageKey,
    pub expected_previous: u64,
    pub observed_at: i64,
    pub end: DiscoveryPageEnd,
    pub items: Vec<DiscoveryPageItemInput>,
}
/// Positive installation-local sequence, not a provider cursor or restore ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryPageRef {
    pub cycle: DiscoveryCycleId,
    pub sequence: NonZeroU64,
}
/// Existing original charge, not another queue or a completion claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryPageAdmission {
    pub job: AcquisitionId,
    pub ordinal: NonZeroU32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryPageItemRecord {
    pub ordinal: NonZeroU16,
    pub item: DiscoveryItemKey,
    pub eligibility: DiscoveryEligibility,
    /// Current existing immutable item/job charge, independent of eligibility.
    pub admission: Option<DiscoveryPageAdmission>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryPageRecord {
    pub reference: DiscoveryPageRef,
    pub key: DiscoveryPageKey,
    pub observed_at: i64,
    pub end: DiscoveryPageEnd,
    pub binding: DiscoveryCycleSourceRecord,
    /// Current cycle metadata; original page observations remain immutable.
    pub cycle: DiscoveryCycleRecord,
    pub items: Vec<DiscoveryPageItemRecord>,
    pub current: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryPageSaved {
    pub page: DiscoveryPageRecord,
    pub replayed: bool,
}

pub(in crate::persistence) enum PageOperation {
    Record {
        scope: Scope,
        input: DiscoveryPageInput,
    },
    Inspect {
        scope: Scope,
        reference: DiscoveryPageRef,
    },
    Head {
        scope: Scope,
        cycle: DiscoveryCycleId,
    },
}
impl PageOperation {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Record { scope, .. } | Self::Inspect { scope, .. } | Self::Head { scope, .. } => {
                *scope
            }
        }
    }
}
pub(in crate::persistence) enum PageOutcome {
    Saved(DiscoveryPageSaved),
    Record(Option<DiscoveryPageRecord>),
}
impl StoreClient {
    async fn discovery_page(
        &self,
        operation: PageOperation,
    ) -> Result<PageOutcome, RequestError<AcquisitionError>> {
        match self
            .acquisition(AcquisitionOperation::Cycle(CycleOperation::Page(operation)))
            .await?
        {
            AcquisitionOutcome::Cycle(CycleOutcome::Page(value)) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Records one bounded page without creating work, spending/refunding charges or resolving aliases.
    ///
    /// # Errors
    /// Requires current permission, pinned source, exact retry body and valid local predecessor.
    pub async fn record_discovery_page(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        input: DiscoveryPageInput,
    ) -> Result<DiscoveryPageSaved, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        validate_input(&input).map_err(RequestError::Operation)?;
        match self
            .discovery_page(PageOperation::Record { scope, input })
            .await?
        {
            PageOutcome::Saved(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads immutable observations and current original-charge metadata, without source-key access.
    ///
    /// # Errors
    /// Requires current scope/operator permission and valid prepared metadata.
    pub async fn inspect_discovery_page(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        reference: DiscoveryPageRef,
    ) -> Result<Option<DiscoveryPageRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        sequence(reference.sequence.get()).map_err(RequestError::Operation)?;
        match self
            .discovery_page(PageOperation::Inspect { scope, reference })
            .await?
        {
            PageOutcome::Record(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads the last complete local page, not a provider continuation or permission to advance.
    ///
    /// # Errors
    /// Requires current permission and a consistent stored head/body.
    pub async fn inspect_discovery_page_head(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        cycle: DiscoveryCycleId,
    ) -> Result<Option<DiscoveryPageRecord>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .discovery_page(PageOperation::Head { scope, cycle })
            .await?
        {
            PageOutcome::Record(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
fn sequence(value: u64) -> Result<i64, AcquisitionError> {
    i64::try_from(value)
        .ok()
        .filter(|v| *v > 0)
        .ok_or(AcquisitionError::InvalidId)
}
pub(super) fn reference(
    cycle: DiscoveryCycleId,
    value: i64,
) -> Result<DiscoveryPageRef, AcquisitionError> {
    let sequence = u64::try_from(value)
        .ok()
        .and_then(NonZeroU64::new)
        .ok_or(AcquisitionError::Integrity)?;
    Ok(DiscoveryPageRef { cycle, sequence })
}
fn validate_input(input: &DiscoveryPageInput) -> Result<(), AcquisitionError> {
    if input.expected_previous >= i64::MAX as u64 {
        return Err(AcquisitionError::InvalidId);
    }
    if input.observed_at < 0 {
        return Err(AcquisitionError::Clock);
    }
    if input.items.len() > 256 {
        return Err(AcquisitionError::InvalidDiscoveryPage);
    }
    let mut keys = BTreeSet::new();
    for v in &input.items {
        if !keys.insert(&v.item.0) {
            return Err(AcquisitionError::InvalidDiscoveryPage);
        }
    }
    Ok(())
}

pub(super) async fn head_position(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<i64>, AcquisitionError> {
    let raw:Option<(i64,bool)>=sqlx::query_as("SELECT h.last_sequence,EXISTS(SELECT 1 FROM discovery_pages p WHERE p.cycle_id=h.cycle_id AND p.sequence=h.last_sequence) FROM discovery_page_heads h JOIN discovery_cycles c ON c.id=h.cycle_id WHERE c.id=? AND c.principal_id=? AND c.library_id=?")
        .bind(cycle.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).fetch_optional(c).await?;
    match raw {
        None => Ok(None),
        Some((value, exists)) if value > 0 && exists => Ok(Some(value)),
        _ => Err(AcquisitionError::Integrity),
    }
}
type StoredPage = (String, i64, i64, i64);
type StoredEntry = (i64, String, i64, Option<i64>, Option<i64>);
pub(super) async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: DiscoveryPageRef,
) -> Result<Option<DiscoveryPageRecord>, AcquisitionError> {
    let seq = sequence(reference.sequence.get())?;
    let Some(cycle) = super::read(c, scope, reference.cycle).await? else {
        return Ok(None);
    };
    let Some(head) = head_position(c, scope, reference.cycle).await? else {
        return Ok(None);
    };
    let raw:Option<StoredPage>=sqlx::query_as("SELECT page_key,observed_at,page_end,item_count FROM discovery_pages WHERE cycle_id=? AND sequence=?")
        .bind(reference.cycle.0).bind(seq).fetch_optional(&mut *c).await?;
    let Some((key, observed_at, end, count)) = raw else {
        return if seq <= head {
            Err(AcquisitionError::Integrity)
        } else {
            Ok(None)
        };
    };
    if seq > head || observed_at < 0 || !(0..=256).contains(&count) {
        return Err(AcquisitionError::Integrity);
    }
    let binding = super::sources::read_cycle_binding(c, scope, reference.cycle)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let key = DiscoveryPageKey::parse(&key).map_err(|_| AcquisitionError::Integrity)?;
    let end = DiscoveryPageEnd::load(end)?;
    let rows:Vec<StoredEntry>=sqlx::query_as("SELECT e.ordinal,e.item_key,e.eligibility,i.job_id,i.ordinal FROM discovery_page_entries e LEFT JOIN discovery_cycle_items i ON i.cycle_id=e.cycle_id AND i.item_key=e.item_key WHERE e.cycle_id=? AND e.sequence=? ORDER BY e.ordinal LIMIT 257")
        .bind(reference.cycle.0).bind(seq).fetch_all(&mut *c).await?;
    if rows.len() != count as usize {
        return Err(AcquisitionError::Integrity);
    }
    let mut items = Vec::with_capacity(rows.len());
    for (index, (ordinal, item, eligibility, job, charge)) in rows.into_iter().enumerate() {
        if ordinal != (index + 1) as i64 {
            return Err(AcquisitionError::Integrity);
        }
        let ordinal = u16::try_from(ordinal)
            .ok()
            .and_then(NonZeroU16::new)
            .ok_or(AcquisitionError::Integrity)?;
        let item = DiscoveryItemKey::parse(&item).map_err(|_| AcquisitionError::Integrity)?;
        let eligibility = DiscoveryEligibility::load(eligibility)?;
        let admission = match (job, charge) {
            (None, None) => None,
            (Some(job), Some(charge)) => {
                let job = AcquisitionId::from_u64(
                    u64::try_from(job).map_err(|_| AcquisitionError::Integrity)?,
                )
                .map_err(|_| AcquisitionError::Integrity)?;
                let ordinal = u32::try_from(charge)
                    .ok()
                    .and_then(NonZeroU32::new)
                    .ok_or(AcquisitionError::Integrity)?;
                if ordinal.get() > cycle.admitted {
                    return Err(AcquisitionError::Integrity);
                }
                Some(DiscoveryPageAdmission { job, ordinal })
            }
            _ => return Err(AcquisitionError::Integrity),
        };
        items.push(DiscoveryPageItemRecord {
            ordinal,
            item,
            eligibility,
            admission,
        });
    }
    Ok(Some(DiscoveryPageRecord {
        reference,
        key,
        observed_at,
        end,
        binding,
        cycle,
        items,
        current: seq == head,
    }))
}
fn same_body(page: &DiscoveryPageRecord, input: &DiscoveryPageInput) -> bool {
    page.key == input.key
        && page.observed_at == input.observed_at
        && page.end == input.end
        && page.items.len() == input.items.len()
        && page
            .items
            .iter()
            .zip(&input.items)
            .all(|(a, b)| a.item == b.item && a.eligibility == b.eligibility)
}
pub(super) async fn record(
    c: &mut SqliteConnection,
    scope: Scope,
    input: DiscoveryPageInput,
) -> Result<DiscoveryPageSaved, AcquisitionError> {
    let cycle = super::read(c, scope, input.cycle)
        .await?
        .ok_or(AcquisitionError::CycleNotFound)?;
    super::sources::read_cycle_binding(c, scope, input.cycle)
        .await?
        .ok_or(AcquisitionError::DiscoveryPageUnbound)?;
    let previous =
        i64::try_from(input.expected_previous).map_err(|_| AcquisitionError::InvalidId)?;
    let next = previous.checked_add(1).ok_or(AcquisitionError::InvalidId)?;
    let head = head_position(c, scope, input.cycle).await?;
    // Check one indexed current receipt, not an unbounded history walk.
    let tip = match head {
        Some(head) => Some(
            read(c, scope, reference(input.cycle, head)?)
                .await?
                .ok_or(AcquisitionError::Integrity)?,
        ),
        None => None,
    };
    if let Some(page) = read(c, scope, reference(input.cycle, next)?).await? {
        if !same_body(&page, &input) {
            return Err(AcquisitionError::DiscoveryPageConflict);
        }
        return Ok(DiscoveryPageSaved {
            page,
            replayed: true,
        });
    }
    if cycle.closed {
        return Err(AcquisitionError::CycleClosed);
    }
    if head.unwrap_or(0) != previous
        || tip
            .as_ref()
            .is_some_and(|v| v.end == DiscoveryPageEnd::Exhausted)
    {
        return Err(AcquisitionError::DiscoveryPageConflict);
    }
    let reused: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=? AND page_key=?)",
    )
    .bind(input.cycle.0)
    .bind(&input.key.0)
    .fetch_one(&mut *c)
    .await?;
    if reused {
        return Err(AcquisitionError::DiscoveryPageConflict);
    }
    append(c, scope, input, next, head.is_none()).await
}
/// Internal complete body append; callers own the transaction and prior phase checks.
pub(super) async fn append(
    c: &mut SqliteConnection,
    scope: Scope,
    input: DiscoveryPageInput,
    next: i64,
    initialize_head: bool,
) -> Result<DiscoveryPageSaved, AcquisitionError> {
    if initialize_head {
        let id: Option<i64> = sqlx::query_scalar(
            "INSERT INTO discovery_page_heads(cycle_id) VALUES(?) RETURNING cycle_id",
        )
        .bind(input.cycle.0)
        .fetch_optional(&mut *c)
        .await?;
        if id != Some(input.cycle.0) {
            return Err(AcquisitionError::Integrity);
        }
    }
    for (index, item) in input.items.iter().enumerate() {
        let inserted=sqlx::query("INSERT INTO discovery_page_entries(cycle_id,sequence,ordinal,item_key,eligibility) VALUES(?,?,?,?,?)")
            .bind(input.cycle.0).bind(next).bind((index+1) as i64).bind(&item.item.0).bind(item.eligibility.stored()).execute(&mut *c).await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
    }
    let inserted=sqlx::query("INSERT INTO discovery_pages(cycle_id,sequence,page_key,observed_at,page_end,item_count) VALUES(?,?,?,?,?,?)")
        .bind(input.cycle.0).bind(next).bind(&input.key.0).bind(input.observed_at).bind(input.end.stored()).bind(input.items.len() as i64).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let page = read(c, scope, reference(input.cycle, next)?)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if !page.current || !same_body(&page, &input) {
        return Err(AcquisitionError::Integrity);
    }
    Ok(DiscoveryPageSaved {
        page,
        replayed: false,
    })
}
// Historical observations also require a complete current local tip.
async fn inspect(
    c: &mut SqliteConnection,
    scope: Scope,
    selected: DiscoveryPageRef,
) -> Result<Option<DiscoveryPageRecord>, AcquisitionError> {
    if let Some(head) = head_position(c, scope, selected.cycle).await?
        && head != sequence(selected.sequence.get())?
    {
        read(c, scope, reference(selected.cycle, head)?)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
    }
    read(c, scope, selected).await
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    operation: PageOperation,
) -> Result<PageOutcome, AcquisitionError> {
    let scope = operation.scope();
    let cycle = match &operation {
        PageOperation::Record { input, .. } => input.cycle,
        PageOperation::Inspect { reference, .. } => reference.cycle,
        PageOperation::Head { cycle, .. } => *cycle,
    };
    super::recurring_policy::require_manual_cycle(c, scope, cycle).await?;

    match operation {
        PageOperation::Record { scope, input } => {
            record(c, scope, input).await.map(PageOutcome::Saved)
        }
        PageOperation::Inspect { scope, reference } => {
            inspect(c, scope, reference).await.map(PageOutcome::Record)
        }
        PageOperation::Head { scope, cycle } => {
            let head = head_position(c, scope, cycle).await?;
            let page = match head {
                Some(head) => Some(
                    read(c, scope, reference(cycle, head)?)
                        .await?
                        .ok_or(AcquisitionError::Integrity)?,
                ),
                None => None,
            };
            Ok(PageOutcome::Record(page))
        }
    }
}
