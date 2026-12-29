//! Durable source safety observations, behind the existing installation owner.

use super::{AcquisitionError, AcquisitionId, AcquisitionLease, SourceHost, SourceRuntime};
use crate::sources::http::SourceCooldownObservation;
use orion::auth;
use sqlx::SqliteConnection;
use std::{
    fmt,
    num::{NonZeroU8, NonZeroU16, NonZeroU64, NonZeroU128},
};
use taviolo_core::jobs::{Job, JobState};
use zeroize::Zeroizing;

const KEY_MAGIC: &[u8] = b"TAVIOLO-SOURCE-COOLDOWN-KEY-V1\0";

macro_rules! eligibility_sql {
    () => {
        "SELECT not_before,observed_at FROM source_cooldowns WHERE job_id=? OR (principal_id=? AND library_id=? AND host_tag=?)"
    };
}
macro_rules! list_sql {
    () => {
        "SELECT CASE WHEN length(selector)=16 THEN selector END FROM source_cooldowns WHERE id>? ORDER BY id LIMIT ?"
    };
}
macro_rules! lookup_sql {
    () => {
        "SELECT id FROM source_cooldowns WHERE selector=?"
    };
}
#[cfg(test)]
pub(crate) const TEST_SOURCE_ELIGIBILITY_PLAN: &str =
    concat!("EXPLAIN QUERY PLAN ", eligibility_sql!());
#[cfg(test)]
pub(crate) const TEST_SOURCE_LIST_PLAN: &str = concat!("EXPLAIN QUERY PLAN ", list_sql!());
#[cfg(test)]
pub(crate) const TEST_SOURCE_LOOKUP_PLAN: &str = concat!("EXPLAIN QUERY PLAN ", lookup_sql!());

/// Installation-local selector, never a network credential or source identity.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceCooldownId(NonZeroU128);
impl SourceCooldownId {
    /// # Errors
    /// Requires 32 lowercase hexadecimal digits encoding a nonzero ID.
    pub fn parse(value: &str) -> Result<Self, AcquisitionError> {
        if value.len() != 32 || !value.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')) {
            return Err(AcquisitionError::InvalidId);
        }
        u128::from_str_radix(value, 16)
            .ok()
            .and_then(NonZeroU128::new)
            .map(Self)
            .ok_or(AcquisitionError::InvalidId)
    }
    fn from_bytes(value: &[u8]) -> Result<Self, AcquisitionError> {
        NonZeroU128::new(u128::from_be_bytes(
            value.try_into().map_err(|_| AcquisitionError::Integrity)?,
        ))
        .map(Self)
        .ok_or(AcquisitionError::Integrity)
    }
    fn bytes(self) -> [u8; 16] {
        self.0.get().to_be_bytes()
    }
}
impl fmt::Display for SourceCooldownId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0.get())
    }
}
impl fmt::Debug for SourceCooldownId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceCooldownScope {
    Host,
    Job,
}
/// A scheduling restriction; it neither stops a worker nor releases a reservation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceCooldownDelay {
    Until(i64),
    Paused,
}
impl SourceCooldownDelay {
    pub(crate) fn not_before(self) -> Option<i64> {
        match self {
            Self::Until(t) => Some(t),
            Self::Paused => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceCooldownMetadata {
    pub id: SourceCooldownId,
    pub scope: SourceCooldownScope,
    pub principal: crate::credentials::PrincipalId,
    pub library: crate::persistence::local_profiles::LibraryId,
    pub revision: NonZeroU64,
    pub observed_at: i64,
    /// None requires operator intervention; zero records an explicit clear.
    pub not_before: Option<i64>,
    pub last_job: AcquisitionId,
    pub last_generation: NonZeroU16,
    pub last_status: u16,
}
#[derive(Debug)]
pub struct SourceCooldownBatch {
    pub entries: Vec<SourceCooldownMetadata>,
    pub last_examined: Option<SourceCooldownId>,
}

async fn policy_key(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    create: bool,
) -> Result<Option<auth::SecretKey>, AcquisitionError> {
    type Raw = (Vec<u8>, Vec<u8>, Option<Vec<u8>>);
    let row:Option<Raw>=sqlx::query_as("SELECT material_id,key_id,CASE WHEN length(sealed_key) BETWEEN 41 AND 256 THEN sealed_key END FROM source_cooldown_keys WHERE id=1")
        .fetch_optional(&mut *c).await?;
    if row.is_none() && !create {
        return Ok(None);
    }
    let material = super::read_state(c)
        .await?
        .ok_or(AcquisitionError::Integrity)?
        .material;
    if let Some((stored_material, id, sealed)) = row {
        if stored_material.as_slice() != material || id.len() != 16 || id.iter().all(|b| *b == 0) {
            return Err(AcquisitionError::Integrity);
        }
        let plaintext = runtime
            .key()?
            .open(&sealed.ok_or(AcquisitionError::Integrity)?)?;
        let prefix = KEY_MAGIC.len() + 32;
        if plaintext.len() != prefix + 32
            || !plaintext.starts_with(KEY_MAGIC)
            || plaintext[KEY_MAGIC.len()..KEY_MAGIC.len() + 16] != material
            || plaintext[KEY_MAGIC.len() + 16..prefix] != id
        {
            return Err(AcquisitionError::Integrity);
        }
        return auth::SecretKey::try_from(&plaintext[prefix..])
            .map(Some)
            .map_err(|_| AcquisitionError::Integrity);
    }
    let key = auth::SecretKey::generate().map_err(|_| AcquisitionError::Storage)?;
    let id = super::random_identity()?;
    let mut plaintext = Zeroizing::new(Vec::with_capacity(KEY_MAGIC.len() + 64));
    plaintext.extend_from_slice(KEY_MAGIC);
    plaintext.extend_from_slice(&material);
    plaintext.extend_from_slice(&id);
    plaintext.extend_from_slice(key.unprotected_as_ref());
    let sealed = runtime.key()?.seal(&plaintext)?;
    let rows = sqlx::query(
        "INSERT INTO source_cooldown_keys(id,material_id,key_id,sealed_key) VALUES(1,?,?,?)",
    )
    .bind(material.as_slice())
    .bind(id.as_slice())
    .bind(sealed)
    .execute(c)
    .await?;
    if rows.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(key))
}
fn host_tag(key: &auth::SecretKey, host: &SourceHost) -> Result<[u8; 32], AcquisitionError> {
    let tag =
        auth::authenticate(key, host.identity_bytes()).map_err(|_| AcquisitionError::Storage)?;
    let bytes: &[u8] = tag.unprotected_as_ref();
    bytes.try_into().map_err(|_| AcquisitionError::Integrity)
}

/// At most one job, one acquisition-host and one feed-host row, each using unique keys.
pub(super) async fn eligibility(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    record: &super::AcquisitionRecord,
    host: &SourceHost,
    now: i64,
) -> Result<Option<SourceCooldownDelay>, AcquisitionError> {
    let tag = match policy_key(c, runtime, false).await? {
        Some(key) => Some(host_tag(&key, host)?),
        None => None,
    };
    let rows: Vec<(Option<i64>, i64)> = sqlx::query_as(eligibility_sql!())
        .bind(record.id.get() as i64)
        .bind(record.principal.0 as i64)
        .bind(record.library.0 as i64)
        .bind(tag.as_ref().map(|v| v.as_slice()))
        .fetch_all(&mut *c)
        .await?;
    let existing = restriction(rows, now)?;
    let feed = super::cycles::feed_host_restriction(
        c,
        record.principal,
        record.library,
        tag.as_ref(),
        now,
    )
    .await?;
    let opds = super::cycles::opds2_host_restriction(
        c,
        record.principal,
        record.library,
        tag.as_ref(),
        now,
    )
    .await?;
    let xml = super::cycles::opds12_host_restriction(
        c,
        record.principal,
        record.library,
        tag.as_ref(),
        now,
    )
    .await?;
    Ok(combine(combine(combine(existing, feed), opds), xml))
}

/// Reuses the existing exact-host policy for configured discovery subjects.
pub(super) async fn host_eligibility(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    principal: taviolo_core::security::PrincipalId,
    library: taviolo_core::security::LibraryId,
    host: &SourceHost,
    now: i64,
) -> Result<Option<SourceCooldownDelay>, AcquisitionError> {
    let Some(key) = policy_key(c, runtime, false).await? else {
        return Ok(None);
    };
    let tag = host_tag(&key, host)?;
    let rows:Vec<(Option<i64>,i64)>=sqlx::query_as("SELECT not_before,observed_at FROM source_cooldowns WHERE principal_id=? AND library_id=? AND host_tag=?").bind(principal.0 as i64).bind(library.0 as i64).bind(tag.as_slice()).fetch_all(&mut *c).await?;
    let existing = restriction(rows, now)?;
    let feed = super::cycles::feed_host_restriction(c, principal, library, Some(&tag), now).await?;
    let opds =
        super::cycles::opds2_host_restriction(c, principal, library, Some(&tag), now).await?;
    let xml =
        super::cycles::opds12_host_restriction(c, principal, library, Some(&tag), now).await?;
    Ok(combine(combine(combine(existing, feed), opds), xml))
}

pub(super) async fn feedback_host_tag(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    host: &SourceHost,
) -> Result<[u8; 32], AcquisitionError> {
    let key = policy_key(c, runtime, true)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    host_tag(&key, host)
}
pub(super) fn combine(
    a: Option<SourceCooldownDelay>,
    b: Option<SourceCooldownDelay>,
) -> Option<SourceCooldownDelay> {
    match (a, b) {
        (Some(SourceCooldownDelay::Paused), _) | (_, Some(SourceCooldownDelay::Paused)) => {
            Some(SourceCooldownDelay::Paused)
        }
        (Some(SourceCooldownDelay::Until(a)), Some(SourceCooldownDelay::Until(b))) => {
            Some(SourceCooldownDelay::Until(a.max(b)))
        }
        (Some(v), None) | (None, Some(v)) => Some(v),
        (None, None) => None,
    }
}

pub(super) fn restriction(
    rows: Vec<(Option<i64>, i64)>,
    now: i64,
) -> Result<Option<SourceCooldownDelay>, AcquisitionError> {
    if rows.len() > 2 {
        return Err(AcquisitionError::Integrity);
    }
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let mut until = 0;
    let mut paused = false;
    for (deadline, observed) in rows {
        if observed < 0 {
            return Err(AcquisitionError::Integrity);
        }
        if now < observed {
            return Err(AcquisitionError::Clock);
        }
        match deadline {
            Some(t) if t >= 0 => until = until.max(t),
            None => paused = true,
            _ => return Err(AcquisitionError::Integrity),
        }
    }
    Ok(if paused {
        Some(SourceCooldownDelay::Paused)
    } else if until > now {
        Some(SourceCooldownDelay::Until(until))
    } else {
        None
    })
}

pub(super) async fn gate(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    lease: AcquisitionLease,
    host: &SourceHost,
    now: i64,
) -> Result<Option<SourceCooldownDelay>, AcquisitionError> {
    let record = observation_attempt(c, runtime, lease, now).await?;
    let (_, _, _, until) = super::attempts::load_attempt(c, lease.attempt.job.get()).await?;
    if record.snapshot.state != JobState::Running || now >= until {
        return Err(AcquisitionError::StaleAttempt);
    }
    super::authorize(c, record.principal, record.library, true).await?;
    eligibility(c, runtime, &record, host, now).await
}

async fn observation_attempt(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    lease: AcquisitionLease,
    now: i64,
) -> Result<super::AcquisitionRecord, AcquisitionError> {
    if runtime.run()? != lease.owner {
        return Err(AcquisitionError::StaleAttempt);
    }
    runtime.audit_leases(c).await?;
    let (record, owner, observed, _) =
        super::attempts::load_attempt(c, lease.attempt.job.get()).await?;
    if owner != lease.owner
        || Job::from_snapshot(record.snapshot)
            .map_err(|_| AcquisitionError::Integrity)?
            .active_attempt()
            != Some(lease.attempt)
    {
        return Err(AcquisitionError::StaleAttempt);
    }
    if now < observed {
        return Err(AcquisitionError::Clock);
    }
    Ok(record)
}

async fn selector_for(
    c: &mut SqliteConnection,
    row: i64,
) -> Result<SourceCooldownId, AcquisitionError> {
    let bytes: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT CASE WHEN length(selector)=16 THEN selector END FROM source_cooldowns WHERE id=?",
    )
    .bind(row)
    .fetch_one(c)
    .await?;
    SourceCooldownId::from_bytes(&bytes.ok_or(AcquisitionError::Integrity)?)
}
async fn row_id(c: &mut SqliteConnection, id: SourceCooldownId) -> Result<i64, AcquisitionError> {
    sqlx::query_scalar(lookup_sql!())
        .bind(id.bytes().as_slice())
        .fetch_optional(c)
        .await?
        .ok_or(AcquisitionError::CooldownNotFound)
}
pub(super) async fn metadata(
    c: &mut SqliteConnection,
    id: SourceCooldownId,
) -> Result<SourceCooldownMetadata, AcquisitionError> {
    type Raw = (i64, i64, i64, Option<i64>, i64, i64, i64, i64, i64);
    let (scope,rev,observed,until,job,generation,status,principal,library):Raw=sqlx::query_as("SELECT scope,revision,observed_at,not_before,last_job,last_generation,last_status,principal_id,library_id FROM source_cooldowns WHERE selector=?")
        .bind(id.bytes().as_slice()).fetch_optional(c).await?.ok_or(AcquisitionError::CooldownNotFound)?;
    let scope = match scope {
        0 => SourceCooldownScope::Host,
        1 => SourceCooldownScope::Job,
        _ => return Err(AcquisitionError::Integrity),
    };
    let revision = u64::try_from(rev)
        .ok()
        .and_then(NonZeroU64::new)
        .ok_or(AcquisitionError::Integrity)?;
    let generation = u16::try_from(generation)
        .ok()
        .and_then(NonZeroU16::new)
        .ok_or(AcquisitionError::Integrity)?;
    if principal <= 0
        || library <= 0
        || observed < 0
        || until.is_some_and(|v| v < 0)
        || !matches!(status, 301 | 302 | 303 | 307 | 308 | 429 | 503)
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(SourceCooldownMetadata {
        id,
        scope,
        principal: super::PrincipalId(principal as u128),
        library: super::LibraryId(library as u128),
        revision,
        observed_at: observed,
        not_before: until,
        last_job: AcquisitionId::from_u64(
            u64::try_from(job).map_err(|_| AcquisitionError::Integrity)?,
        )?,
        last_generation: generation,
        last_status: status as u16,
    })
}
pub(super) async fn list(
    c: &mut SqliteConnection,
    after: Option<SourceCooldownId>,
    limit: NonZeroU8,
) -> Result<SourceCooldownBatch, AcquisitionError> {
    let after = match after {
        Some(id) => row_id(c, id).await?,
        None => 0,
    };
    let ids: Vec<Option<Vec<u8>>> = sqlx::query_scalar(list_sql!())
        .bind(after)
        .bind(limit.get())
        .fetch_all(&mut *c)
        .await?;
    let mut batch = SourceCooldownBatch {
        entries: Vec::with_capacity(ids.len()),
        last_examined: None,
    };
    for id in ids {
        let id = SourceCooldownId::from_bytes(&id.ok_or(AcquisitionError::Integrity)?)?;
        batch.entries.push(metadata(c, id).await?);
        batch.last_examined = Some(id);
    }
    Ok(batch)
}
pub(super) async fn clear(
    c: &mut SqliteConnection,
    id: SourceCooldownId,
    expected: u64,
    now: i64,
) -> Result<SourceCooldownMetadata, AcquisitionError> {
    let expected = i64::try_from(expected)
        .ok()
        .filter(|v| *v > 0 && *v < i64::MAX)
        .ok_or(AcquisitionError::InvalidLimits)?;
    let current = metadata(c, id).await?;
    if current.revision.get() != expected as u64 {
        return Err(AcquisitionError::CooldownConflict);
    }
    if now < current.observed_at {
        return Err(AcquisitionError::Clock);
    }
    let changed=sqlx::query("UPDATE source_cooldowns SET revision=revision+1,observed_at=?,not_before=0 WHERE selector=? AND revision=?")
        .bind(now).bind(id.bytes().as_slice()).bind(expected).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    metadata(c, id).await
}

pub(super) async fn record(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    proof: SourceCooldownObservation,
    now: i64,
) -> Result<SourceCooldownMetadata, AcquisitionError> {
    let lease = proof.lease();
    let record = observation_attempt(c, runtime, lease, now).await?;
    let received = proof.received_at();
    let deadline = proof.delay().not_before();
    if received < 0 || received > now || deadline.is_some_and(|v| v < received) {
        return Err(AcquisitionError::Clock);
    }
    let scope = match proof.status() {
        429 | 503 => 0,
        301 | 302 | 303 | 307 | 308 => 1,
        _ => return Err(AcquisitionError::InvalidLimits),
    };
    runtime.ensure(c).await?;
    let key = policy_key(c, runtime, true)
        .await?
        .ok_or(AcquisitionError::Integrity)?;
    let tag = host_tag(&key, proof.host())?;
    type Prior = (i64, Vec<u8>, Vec<u8>, Vec<u8>, i64, i64, Option<i64>);
    let prior:Option<Prior>=sqlx::query_as("SELECT cooldown_id,incarnation,owner,responding_host_tag,status,received_at,not_before FROM source_cooldown_observations WHERE job_id=? AND generation=? AND hop=?")
        .bind(record.id.get() as i64).bind(lease.attempt.generation.get()).bind(proof.hop()).fetch_optional(&mut *c).await?;
    if let Some((row, inc, owner, host, status, time, until)) = prior {
        if inc.as_slice() != lease.attempt.incarnation.get().to_be_bytes()
            || owner.as_slice() != lease.owner.get().to_be_bytes()
            || host.as_slice() != tag
            || status != i64::from(proof.status())
            || time != received
            || until != deadline
        {
            return Err(AcquisitionError::CooldownConflict);
        }
        let id = selector_for(c, row).await?;
        return metadata(c, id).await;
    }
    let host = if scope == 0 {
        Some(tag.as_slice())
    } else {
        None
    };
    let job = if scope == 1 {
        Some(record.id.get() as i64)
    } else {
        None
    };
    let existing:Option<(i64,Option<i64>,i64,i64)>=sqlx::query_as("SELECT id,not_before,observed_at,revision FROM source_cooldowns WHERE (principal_id=? AND library_id=? AND host_tag=?) OR job_id=?")
        .bind(record.principal.0 as i64).bind(record.library.0 as i64).bind(host).bind(job).fetch_optional(&mut *c).await?;
    let row = if let Some((row, previous, observed, revision)) = existing {
        if now < observed {
            return Err(AcquisitionError::Clock);
        }
        if revision == i64::MAX {
            return Err(AcquisitionError::InvalidLimits);
        }
        let until = match (previous, deadline) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        };
        let changed=sqlx::query("UPDATE source_cooldowns SET revision=revision+1,observed_at=?,not_before=?,last_job=?,last_generation=?,last_status=? WHERE id=? AND revision=?")
            .bind(now).bind(until).bind(record.id.get() as i64).bind(lease.attempt.generation.get()).bind(proof.status()).bind(row).bind(revision).execute(&mut *c).await?;
        if changed.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
        row
    } else {
        let id = super::random_identity()?;
        let rows=sqlx::query("INSERT INTO source_cooldowns(selector,principal_id,library_id,scope,host_tag,job_id,revision,observed_at,not_before,last_job,last_generation,last_status) VALUES(?,?,?,?,?,?,1,?,?,?,?,?)")
            .bind(id.as_slice()).bind(record.principal.0 as i64).bind(record.library.0 as i64).bind(scope).bind(host).bind(job).bind(now).bind(deadline).bind(record.id.get() as i64).bind(lease.attempt.generation.get()).bind(proof.status()).execute(&mut *c).await?;
        if rows.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
        rows.last_insert_rowid()
    };
    let inserted=sqlx::query("INSERT INTO source_cooldown_observations(job_id,generation,hop,incarnation,owner,cooldown_id,responding_host_tag,status,received_at,not_before) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(record.id.get() as i64).bind(lease.attempt.generation.get()).bind(proof.hop())
        .bind(lease.attempt.incarnation.get().to_be_bytes().as_slice()).bind(lease.owner.get().to_be_bytes().as_slice())
        .bind(row).bind(tag.as_slice()).bind(proof.status()).bind(received).bind(deadline).execute(&mut *c).await?;
    if inserted.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let id = selector_for(c, row).await?;
    metadata(c, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restriction_checks_clock_and_exact_expiry_without_overflow() {
        assert_eq!(restriction(vec![], -1), Err(AcquisitionError::Clock));
        assert_eq!(
            restriction(vec![(Some(20), 10)], 9),
            Err(AcquisitionError::Clock)
        );
        assert_eq!(
            restriction(vec![(Some(20), 10)], 19),
            Ok(Some(SourceCooldownDelay::Until(20)))
        );
        assert_eq!(restriction(vec![(Some(20), 10)], 20), Ok(None));
        assert_eq!(restriction(vec![(Some(20), 10)], i64::MAX), Ok(None));
        assert_eq!(
            restriction(vec![(Some(i64::MAX), 10)], i64::MAX - 1),
            Ok(Some(SourceCooldownDelay::Until(i64::MAX)))
        );
        assert_eq!(restriction(vec![(Some(i64::MAX), 10)], i64::MAX), Ok(None));
        assert_eq!(restriction(vec![(Some(0), 10)], 10), Ok(None));
    }

    #[test]
    fn restriction_combines_both_scopes_and_preserves_manual_pause() {
        for rows in [
            vec![(Some(20), 10), (Some(30), 9)],
            vec![(Some(30), 9), (Some(20), 10)],
        ] {
            assert_eq!(
                restriction(rows, 10),
                Ok(Some(SourceCooldownDelay::Until(30)))
            );
        }
        for rows in [
            vec![(None, 10), (Some(30), 9)],
            vec![(Some(30), 9), (None, 10)],
        ] {
            assert_eq!(
                restriction(rows, i64::MAX),
                Ok(Some(SourceCooldownDelay::Paused))
            );
        }
        assert_eq!(
            restriction(vec![(Some(-1), 0)], 1),
            Err(AcquisitionError::Integrity)
        );
        assert_eq!(
            restriction(vec![(Some(1), -1)], 1),
            Err(AcquisitionError::Integrity)
        );
        assert_eq!(
            restriction(vec![(Some(1), 0); 3], 1),
            Err(AcquisitionError::Integrity)
        );
    }
}
