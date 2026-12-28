//! Complete raw observations and existing base progress share the caller's transaction.
use super::super::pages as base;
use super::*;
use crate::persistence::catalogue::{self, CatalogueError};
use std::collections::{BTreeMap, BTreeSet};
pub(super) fn validate(input: &RecurringPageInput) -> Result<(), AcquisitionError> {
    if input.expected_previous >= i64::MAX as u64 {
        return Err(AcquisitionError::InvalidId);
    }
    if input.observed_at < 0
        || input
            .items
            .iter()
            .any(|i| i.published_at.is_some_and(|t| t < 0))
    {
        return Err(AcquisitionError::Clock);
    }
    if input.items.len() > 256 {
        return Err(AcquisitionError::InvalidDiscoveryPage);
    }
    let mut seen = BTreeSet::new();
    for item in &input.items {
        if !seen.insert(item.identifier.expose_identifier()) {
            return Err(AcquisitionError::InvalidDiscoveryPage);
        }
    }
    Ok(())
}
fn catalogue_error(e: CatalogueError) -> AcquisitionError {
    match e {
        CatalogueError::Denied => AcquisitionError::Denied,
        CatalogueError::NotFound => AcquisitionError::RecurringPolicyNotFound,
        CatalogueError::Storage => AcquisitionError::Storage,
        CatalogueError::Clock => AcquisitionError::Clock,
        CatalogueError::OutcomeUnknown => AcquisitionError::OutcomeUnknown,
        _ => AcquisitionError::Integrity,
    }
}
fn same(page: &RecurringPageRecord, input: &RecurringPageInput) -> bool {
    page.key == input.key
        && page.observed_at == input.observed_at
        && page.end == input.end
        && page.observations.len() == input.items.len()
        && page.observations.iter().zip(&input.items).all(|(o, i)| {
            o.identifier == i.identifier
                && o.eligibility == i.eligibility
                && o.published_at == i.published_at
        })
}
type RawObservation = (i64, i64, i64, Option<String>, i64, Option<i64>, i64);
async fn read(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: DiscoveryPageRef,
) -> Result<Option<RecurringPageRecord>, AcquisitionError> {
    let policy = policy(c, scope, reference.cycle).await?;
    let Some(page) = base::read(c, scope, reference).await? else {
        return Ok(None);
    };
    let (count, recorded_at): (i64, i64) = sqlx::query_as(
        "SELECT observation_count,recorded_at FROM recurring_pages WHERE cycle_id=? AND sequence=?",
    )
    .bind(reference.cycle.get() as i64)
    .bind(reference.sequence.get() as i64)
    .fetch_optional(&mut *c)
    .await?
    .ok_or(AcquisitionError::Integrity)?;
    if !(0..=256).contains(&count) || recorded_at < 0 {
        return Err(AcquisitionError::Integrity);
    }
    let rows:Vec<RawObservation>=sqlx::query_as("SELECT o.ordinal,o.item_id,o.identity_id,CASE WHEN length(CAST(i.identifier AS BLOB)) BETWEEN 1 AND 1024 THEN i.identifier END,o.eligibility,o.published_at,o.interest_id FROM recurring_observations o JOIN catalogue_item_identities i ON i.id=o.identity_id AND i.item_id=o.item_id JOIN catalogue_source_items si ON si.identity_id=i.id AND si.source_id=? WHERE o.cycle_id=? AND o.sequence=? ORDER BY o.ordinal LIMIT 257").bind(policy.binding.source.get() as i64).bind(reference.cycle.get() as i64).bind(reference.sequence.get() as i64).fetch_all(&mut *c).await?;
    if rows.len() != count as usize {
        return Err(AcquisitionError::Integrity);
    }
    let mut observations = Vec::with_capacity(rows.len());
    let mut logical = BTreeMap::new();
    for (index, (ordinal, item, identity, identifier, eligibility, published_at, interest)) in
        rows.into_iter().enumerate()
    {
        if ordinal != (index + 1) as i64
            || published_at.is_some_and(|t| t < 0)
            || interest != policy.interest.interest.id.get() as i64
        {
            return Err(AcquisitionError::Integrity);
        }
        let item = ContentItemId::from_u64(item as u64).map_err(|_| AcquisitionError::Integrity)?;
        logical.insert(key(item)?.0, item);
        observations.push(RecurringPageObservation {
            ordinal: NonZeroU16::new(ordinal as u16).ok_or(AcquisitionError::Integrity)?,
            item,
            identity: SourceItemIdentityId::from_u64(identity as u64)
                .map_err(|_| AcquisitionError::Integrity)?,
            identifier: SourceItemIdentifier::parse(
                &identifier.ok_or(AcquisitionError::Integrity)?,
            )
            .map_err(|_| AcquisitionError::Integrity)?,
            eligibility: DiscoveryEligibility::load(eligibility)?,
            published_at,
        });
    }
    if logical.len() != page.items.len() {
        return Err(AcquisitionError::Integrity);
    }
    let mut candidates = Vec::with_capacity(page.items.len());
    for entry in page.items {
        let item = logical
            .remove(&entry.item.0)
            .ok_or(AcquisitionError::Integrity)?;
        let permanent = admission::read_charge(c, scope, policy.interest.interest.id, item).await?;
        let cycle_admission = permanent.filter(|v| v.cycle == reference.cycle);
        if cycle_admission.map(|v| (v.job, v.ordinal))
            != entry.admission.map(|v| (v.job, v.ordinal))
        {
            return Err(AcquisitionError::Integrity);
        }
        candidates.push(RecurringPageCandidate {
            ordinal: entry.ordinal,
            item,
            eligibility: entry.eligibility,
            cycle_admission,
        });
    }
    Ok(Some(RecurringPageRecord {
        reference,
        key: page.key,
        observed_at: page.observed_at,
        recorded_at,
        end: page.end,
        policy,
        cycle: page.cycle,
        observations,
        candidates,
        current: page.current,
    }))
}
pub(super) async fn inspect(
    c: &mut SqliteConnection,
    scope: Scope,
    reference: DiscoveryPageRef,
) -> Result<Option<RecurringPageRecord>, AcquisitionError> {
    policy(c, scope, reference.cycle).await?;
    if let Some(head) = base::head_position(c, scope, reference.cycle).await?
        && head != reference.sequence.get() as i64
    {
        read(c, scope, base::reference(reference.cycle, head)?)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
    }
    read(c, scope, reference).await
}
pub(super) async fn head(
    c: &mut SqliteConnection,
    scope: Scope,
    cycle: DiscoveryCycleId,
) -> Result<Option<RecurringPageRecord>, AcquisitionError> {
    policy(c, scope, cycle).await?;
    match base::head_position(c, scope, cycle).await? {
        Some(h) => Ok(Some(
            read(c, scope, base::reference(cycle, h)?)
                .await?
                .ok_or(AcquisitionError::Integrity)?,
        )),
        None => Ok(None),
    }
}
pub(super) async fn preflight_record(
    c: &mut SqliteConnection,
    scope: Scope,
    input: &RecurringPageInput,
) -> Result<Option<RecurringPageRecord>, AcquisitionError> {
    validate(input)?;
    policy(c, scope, input.cycle).await?;
    let next = input.expected_previous as i64 + 1;
    let reference = base::reference(input.cycle, next)?;
    if let Some(page) = inspect(c, scope, reference).await? {
        return if same(&page, input) {
            Ok(Some(page))
        } else {
            Err(AcquisitionError::DiscoveryPageConflict)
        };
    }
    let cycle = super::super::read(c, scope, input.cycle)
        .await?
        .ok_or(AcquisitionError::CycleNotFound)?;
    if cycle.closed {
        return Err(AcquisitionError::CycleClosed);
    }
    let selected: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM recurring_selections WHERE cycle_id=?)")
            .bind(input.cycle.get() as i64)
            .fetch_one(&mut *c)
            .await?;
    if selected {
        return Err(AcquisitionError::RecurringPolicyConflict);
    }
    let position = base::head_position(c, scope, input.cycle).await?;
    if position.unwrap_or(0) != input.expected_previous as i64 {
        return Err(AcquisitionError::DiscoveryPageConflict);
    }
    if let Some(p) = position {
        let tip = read(c, scope, base::reference(input.cycle, p)?)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
        if tip.end == DiscoveryPageEnd::Exhausted {
            return Err(AcquisitionError::DiscoveryPageConflict);
        }
    }
    let reused: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM discovery_pages WHERE cycle_id=? AND page_key=?)",
    )
    .bind(input.cycle.get() as i64)
    .bind(input.key.storage_key())
    .fetch_one(&mut *c)
    .await?;
    if reused {
        return Err(AcquisitionError::DiscoveryPageConflict);
    }
    Ok(None)
}
pub(super) async fn record(
    c: &mut SqliteConnection,
    scope: Scope,
    input: RecurringPageInput,
) -> Result<RecurringPageSaved, AcquisitionError> {
    if let Some(page) = preflight_record(c, scope, &input).await? {
        return Ok(RecurringPageSaved {
            page,
            replayed: true,
        });
    }
    let policy = policy(c, scope, input.cycle).await?;
    let next = input.expected_previous as i64 + 1;
    let reference = base::reference(input.cycle, next)?;
    let position = base::head_position(c, scope, input.cycle).await?;
    if position.is_none() {
        let inserted = sqlx::query("INSERT INTO discovery_page_heads(cycle_id) VALUES(?)")
            .bind(input.cycle.get() as i64)
            .execute(&mut *c)
            .await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let inserted=sqlx::query("INSERT INTO recurring_pages(cycle_id,sequence,observation_count,recorded_at) VALUES(?,?,?,?)").bind(input.cycle.get() as i64).bind(next).bind(input.items.len() as i64).bind(now).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let mut logical = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, item) in input.items.iter().enumerate() {
        let registered = catalogue::register_on_connection(
            c,
            scope.principal,
            scope.library,
            scope.permits,
            policy.binding.source,
            &item.identifier,
        )
        .await
        .map_err(catalogue_error)?;
        let observed:Option<i64>=sqlx::query_scalar("INSERT INTO recurring_observations(cycle_id,sequence,ordinal,interest_id,item_id,identity_id,eligibility,published_at) VALUES(?,?,?,?,?,?,?,?) RETURNING id").bind(input.cycle.get() as i64).bind(next).bind((index+1) as i64).bind(policy.interest.interest.id.get() as i64).bind(registered.item.id.get() as i64).bind(registered.identity.id.get() as i64).bind(item.eligibility.stored()).bind(item.published_at).fetch_optional(&mut *c).await?;
        let observed = observed.ok_or(AcquisitionError::Integrity)?;
        let actual:Option<i64>=sqlx::query_scalar("SELECT observation_id FROM recurring_identity_heads WHERE interest_id=? AND identity_id=? AND item_id=?").bind(policy.interest.interest.id.get() as i64).bind(registered.identity.id.get() as i64).bind(registered.item.id.get() as i64).fetch_optional(&mut *c).await?;
        if actual != Some(observed) {
            return Err(AcquisitionError::Integrity);
        }
        let last:Option<i64>=sqlx::query_scalar("SELECT last_observation_id FROM recurring_candidates WHERE interest_id=? AND item_id=?").bind(policy.interest.interest.id.get() as i64).bind(registered.item.id.get() as i64).fetch_optional(&mut *c).await?;
        if last != Some(observed) {
            return Err(AcquisitionError::Integrity);
        }
        if seen.insert(registered.item.id.get()) {
            logical.push(registered.item.id)
        }
    }
    let mut items = Vec::with_capacity(logical.len());
    for item in logical {
        let candidate = candidate(c, scope, policy.interest.interest.id, item)
            .await?
            .ok_or(AcquisitionError::Integrity)?;
        items.push(super::super::DiscoveryPageItemInput {
            item: key(item)?,
            eligibility: candidate.eligibility,
        });
    }
    base::append(
        c,
        scope,
        super::super::DiscoveryPageInput {
            cycle: input.cycle,
            key: input.key.clone(),
            expected_previous: input.expected_previous,
            observed_at: input.observed_at,
            end: input.end,
            items,
        },
        next,
        false,
    )
    .await?;
    let page = read(c, scope, reference)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    if !page.current || !same(&page, &input) || page.recorded_at != now {
        return Err(AcquisitionError::Integrity);
    }
    Ok(RecurringPageSaved {
        page,
        replayed: false,
    })
}
