//! Bounded, finite admission sweeps with private, scoped durable cooldown gates.

use super::{
    AcquisitionCapacity, AcquisitionClaim, AcquisitionError, AcquisitionId, SourceRuntime,
    SourceUri, attempts, authorize, load_record, load_source, read_state,
};
use sqlx::SqliteConnection;
use std::{
    fmt,
    net::IpAddr,
    num::{NonZeroU8, NonZeroU16, NonZeroU128},
};
use taviolo_core::security::{LibraryId, PrincipalId};
use zeroize::Zeroizing;

/// Redacted original-URL host group, not DNS identity or a remote credential.
#[derive(Clone, PartialEq, Eq)]
pub struct SourceHost(Zeroizing<String>);
impl SourceHost {
    /// Groups HTTP(S) hosts across scheme, port, userinfo, path and query.
    ///
    /// # Errors
    /// Invalid or oversized hosts fail without network I/O or value-bearing diagnostics.
    pub fn from_source(source: &SourceUri) -> Result<Self, AcquisitionError> {
        let parsed =
            url::Url::parse(source.expose_secret()).map_err(|_| AcquisitionError::InvalidSource)?;
        Self::from_url(&parsed)
    }
    pub(crate) fn from_url(parsed: &url::Url) -> Result<Self, AcquisitionError> {
        let host = match parsed.host().ok_or(AcquisitionError::InvalidSource)? {
            url::Host::Domain(name) => name.strip_suffix('.').unwrap_or(name).to_owned(),
            url::Host::Ipv4(ip) => ip.to_string(),
            url::Host::Ipv6(ip) => IpAddr::V6(ip).to_canonical().to_string(),
        };
        let host = Zeroizing::new(host);
        if host.is_empty() || host.len() > 253 {
            return Err(AcquisitionError::InvalidSource);
        }
        Ok(Self(host))
    }
    pub(super) fn identity_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}
impl fmt::Debug for SourceHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SourceHost([REDACTED])")
    }
}

/// Opaque position in a finite sweep; not an authorization or execution fence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcquisitionScanCursor {
    due: i64,
    id: AcquisitionId,
    through: AcquisitionId,
    due_through: i64,
    incarnation: NonZeroU128,
}
impl AcquisitionScanCursor {
    #[must_use]
    pub fn last_examined(self) -> AcquisitionId {
        self.id
    }
}

/// Trusted dispatcher input. Host exclusions are hints for its owned work, not global quotas.
#[derive(Debug)]
pub struct HttpClaimWindow {
    capacity: AcquisitionCapacity,
    lease_seconds: NonZeroU16,
    cursor: Option<AcquisitionScanCursor>,
    limit: NonZeroU8,
    excluded_hosts: Vec<SourceHost>,
    only_job: Option<AcquisitionId>,
}
impl HttpClaimWindow {
    /// # Errors
    /// Rejects more than256 host exclusions. The scan examines at most limit rows.
    pub fn new(
        capacity: AcquisitionCapacity,
        lease_seconds: NonZeroU16,
        cursor: Option<AcquisitionScanCursor>,
        limit: NonZeroU8,
        excluded_hosts: Vec<SourceHost>,
    ) -> Result<Self, AcquisitionError> {
        if excluded_hosts.len() > 256 {
            return Err(AcquisitionError::InvalidLimits);
        }
        Ok(Self {
            capacity,
            lease_seconds,
            cursor,
            limit,
            excluded_hosts,
            only_job: None,
        })
    }
    /// Restricts selection to one exact installation-local job. No fallback.
    /// Clears pagination; this trusted hint does not authenticate its caller.
    #[must_use]
    pub fn only_job(mut self, job: AcquisitionId) -> Self {
        self.only_job = Some(job);
        self.cursor = None;
        self.limit = NonZeroU8::MIN;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionPressure {
    None,
    Slots,
    Bytes,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcquisitionSelectionFailure {
    pub job: AcquisitionId,
    pub error: AcquisitionError,
}
/// One bounded admission result. A source appears only in a committed claim.
#[derive(Debug)]
pub struct AcquisitionSelection {
    pub claim: Option<AcquisitionClaim>,
    pub examined: u8,
    pub deferred_hosts: u8,
    pub deferred_cooldowns: u8,
    pub deferred_bytes: u8,
    pub blocked: Vec<AcquisitionSelectionFailure>,
    pub next_cursor: Option<AcquisitionScanCursor>,
    pub exhausted: bool,
    pub pressure: SelectionPressure,
}
impl AcquisitionSelection {
    fn empty(cursor: Option<AcquisitionScanCursor>) -> Self {
        Self {
            claim: None,
            examined: 0,
            deferred_hosts: 0,
            deferred_cooldowns: 0,
            deferred_bytes: 0,
            blocked: Vec::new(),
            next_cursor: cursor,
            exhausted: false,
            pressure: SelectionPressure::None,
        }
    }
    fn exhausted(mut self) -> Self {
        self.exhausted = true;
        self.next_cursor = None;
        self
    }
}

// Ordered by the existing due index; no OFFSET, unbounded row collection or grant
// join that could scan an unbounded revoked prefix before LIMIT is applied.
const CANDIDATES: &str = "SELECT j.id,j.principal_id,j.library_id,j.not_before,CASE WHEN length(CAST(j.request_key AS BLOB)) BETWEEN 1 AND 64 THEN j.request_key END FROM acquisition_jobs j WHERE j.phase=0 AND j.not_before<=? AND j.id<=? AND (j.not_before,j.id)>(?,?) ORDER BY j.not_before,j.id LIMIT ?";

pub(super) async fn select(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operator_permits: bool,
    window: HttpClaimWindow,
    now: i64,
) -> Result<AcquisitionSelection, AcquisitionError> {
    if !operator_permits {
        return Err(AcquisitionError::Denied);
    }
    let until = attempts::deadline(now, window.lease_seconds)?;
    let mut result = AcquisitionSelection::empty(window.cursor);
    let Some(state) = read_state(c).await? else {
        return Ok(result.exhausted());
    };
    if window
        .cursor
        .is_some_and(|cursor| cursor.incarnation != state.incarnation)
    {
        return Err(AcquisitionError::Conflict);
    }
    let (pressure, headroom) = attempts::headroom(c, runtime, window.capacity).await?;
    result.pressure = pressure;
    if pressure != SelectionPressure::None {
        return Ok(result);
    }
    let (through, due_through, after_due, after_id) = if let Some(cursor) = window.cursor {
        (
            cursor.through,
            cursor.due_through,
            cursor.due,
            cursor.id.get() as i64,
        )
    } else {
        let maximum: Option<i64> = if let Some(job) = window.only_job {
            Some(job.get() as i64)
        } else {
            sqlx::query_scalar("SELECT max(id) FROM acquisition_jobs")
                .fetch_one(&mut *c)
                .await?
        };
        let Some(maximum) = maximum else {
            return Ok(result.exhausted());
        };
        (
            AcquisitionId::from_u64(
                u64::try_from(maximum).map_err(|_| AcquisitionError::Integrity)?,
            )?,
            now,
            -1,
            0,
        )
    };
    type Raw = (i64, i64, i64, i64, Option<String>);
    let rows: Vec<Raw> = if let Some(job) = window.only_job {
        sqlx::query_as("SELECT j.id,j.principal_id,j.library_id,j.not_before,CASE WHEN length(CAST(j.request_key AS BLOB)) BETWEEN 1 AND 64 THEN j.request_key END FROM acquisition_jobs j WHERE j.id=? AND j.phase=0 AND j.not_before<=?")
            .bind(job.get() as i64).bind(now).fetch_all(&mut *c).await?
    } else {
        sqlx::query_as(CANDIDATES)
            .bind(now.min(due_through))
            .bind(through.get() as i64)
            .bind(after_due)
            .bind(after_id)
            .bind(window.limit.get())
            .fetch_all(&mut *c)
            .await?
    };
    let count = rows.len();
    let mut material = None;
    for (id, p, l, due, key) in rows {
        let job =
            AcquisitionId::from_u64(u64::try_from(id).map_err(|_| AcquisitionError::Integrity)?)?;
        result.examined += 1;
        result.next_cursor = Some(AcquisitionScanCursor {
            due,
            id: job,
            through,
            due_through,
            incarnation: state.incarnation,
        });
        let prepared = async {
            let key = key.ok_or(AcquisitionError::Integrity)?;
            super::AcquisitionKey::parse(&key).map_err(|_| AcquisitionError::Integrity)?;
            let record = load_record(c, PrincipalId(p as u128), LibraryId(l as u128), job)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
            authorize(c, record.principal, record.library, true).await?;
            Ok::<_, AcquisitionError>((record, key))
        }
        .await;
        let (record, key) = match prepared {
            Ok(value) => value,
            Err(error) if row_error(error) => {
                result
                    .blocked
                    .push(AcquisitionSelectionFailure { job, error });
                continue;
            }
            Err(error) => return Err(error),
        };
        if record.max_bytes > headroom as u64 {
            result.deferred_bytes += 1;
            continue;
        }
        if material.is_none() {
            material = Some(runtime.ensure(c).await?);
        }
        let state = material.as_ref().ok_or(AcquisitionError::Integrity)?;
        let source = match load_source(c, runtime, state, &record, &key).await {
            Ok(source) => source,
            Err(error) if row_error(error) => {
                result
                    .blocked
                    .push(AcquisitionSelectionFailure { job, error });
                continue;
            }
            Err(error) => return Err(error),
        };
        let host = match SourceHost::from_source(&source) {
            Ok(host) => host,
            Err(error) => {
                result
                    .blocked
                    .push(AcquisitionSelectionFailure { job, error });
                continue;
            }
        };
        if window.excluded_hosts.contains(&host) {
            result.deferred_hosts += 1;
            continue;
        }
        if super::cooldowns::eligibility(c, runtime, &record, &host, now)
            .await?
            .is_some()
        {
            result.deferred_cooldowns += 1;
            continue;
        }
        result.claim = Some(attempts::commit_claim(c, runtime, record, source, now, until).await?);
        // A subsequent empty continuation closes the finite sweep. The frontier
        // is fixed even if new jobs with earlier deadlines keep arriving.
        return Ok(result);
    }
    if window.only_job.is_some() || count < usize::from(window.limit.get()) {
        return Ok(result.exhausted());
    }
    Ok(result)
}
fn row_error(error: AcquisitionError) -> bool {
    matches!(
        error,
        AcquisitionError::Integrity | AcquisitionError::InvalidSource | AcquisitionError::Denied
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{
        StateAuthority,
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    };
    use sqlx::{ConnectOptions, Connection};
    use std::num::NonZeroU32;
    use taviolo_core::security::Action;
    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }
    fn seed() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let scope = provision_local_scope(
            root.path(),
            &ProvisioningKey::parse("selection-clock").unwrap(),
        )
        .unwrap();
        let owner = StoreOwner::open(root.path(), NonZeroU16::new(8).unwrap()).unwrap();
        block_on(async {
            owner
                .client()
                .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                .await
                .unwrap();
            for key in ["a", "b", "c"] {
                owner
                    .client()
                    .admit_http_acquisition(
                        scope.principal,
                        scope.library,
                        true,
                        &super::super::AcquisitionKey::parse(key).unwrap(),
                        super::super::HttpAcquisitionRequest::new(
                            SourceUri::from_owned("https://busy.test/private".into()).unwrap(),
                            100,
                            3,
                        )
                        .unwrap(),
                        NonZeroU32::new(8).unwrap(),
                    )
                    .await
                    .unwrap();
            }
            owner.shutdown().await.unwrap();
        });
        root
    }
    fn window(cursor: Option<AcquisitionScanCursor>, limit: u8) -> HttpClaimWindow {
        HttpClaimWindow::new(
            AcquisitionCapacity::new(NonZeroU16::new(4).unwrap(), 400).unwrap(),
            NonZeroU16::new(10).unwrap(),
            cursor,
            NonZeroU8::new(limit).unwrap(),
            vec![
                SourceHost::from_source(
                    &SourceUri::from_owned("https://busy.test/".into()).unwrap(),
                )
                .unwrap(),
            ],
        )
        .unwrap()
    }
    async fn at(
        c: &mut SqliteConnection,
        runtime: &mut SourceRuntime<'_>,
        window: HttpClaimWindow,
        now: i64,
    ) -> Result<AcquisitionSelection, AcquisitionError> {
        let mut tx = c.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let result = attempts::apply(
            &mut tx,
            runtime,
            super::super::AcquisitionOperation::Select {
                operator_permits: true,
                window,
            },
            now,
        )
        .await;
        match result {
            Ok(super::super::AcquisitionOutcome::Selected(value)) => {
                tx.commit().await.unwrap();
                Ok(value)
            }
            Err(e) => {
                tx.rollback().await.unwrap();
                Err(e)
            }
            _ => panic!("selection outcome"),
        }
    }
    #[test]
    fn selection_clock_bounds_freeze_due_work_and_reject_invalid_deadlines() {
        let root = seed();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .foreign_keys(true)
                .connect()
                .await
                .unwrap();
            sqlx::query("UPDATE acquisition_jobs SET not_before=id*10")
                .execute(&mut c)
                .await
                .unwrap();
            let mut runtime = SourceRuntime::new(guard.root());
            let first = at(&mut c, &mut runtime, window(None, 1), 20).await.unwrap();
            assert_eq!(first.examined, 1);
            let cursor = first.next_cursor;
            let backward = at(&mut c, &mut runtime, window(cursor, 8), 15)
                .await
                .unwrap();
            assert_eq!(backward.examined, 0);
            assert!(backward.exhausted);
            let later = at(&mut c, &mut runtime, window(cursor, 8), 100)
                .await
                .unwrap();
            assert_eq!(later.examined, 1);
            assert_eq!(later.deferred_hosts, 1);
            assert!(later.exhausted, "future due30 remains for another sweep");
            assert!(matches!(
                at(&mut c, &mut runtime, window(None, 1), -1).await,
                Err(AcquisitionError::Clock)
            ));
            assert!(matches!(
                at(&mut c, &mut runtime, window(None, 1), i64::MAX).await,
                Err(AcquisitionError::Clock)
            ));
            let counts: (i64, i64) =
                sqlx::query_as("SELECT active_attempts,reserved_bytes FROM acquisition_state")
                    .fetch_one(&mut c)
                    .await
                    .unwrap();
            assert_eq!(counts, (0, 0));
            c.close().await.unwrap();
        });
    }
    #[test]
    fn actual_selection_query_uses_the_pinned_due_index_without_sorting() {
        let root = seed();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        block_on(async {
            let mut c = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(guard.root().join("state.sqlite3"))
                .connect()
                .await
                .unwrap();
            // Only a trusted static statement is prefixed; all data stays bound.
            // Diagnostic evidence for pinned SQLite, never a production EQP parser.
            let query = sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {CANDIDATES}"));
            let rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(query)
                .bind(100)
                .bind(3)
                .bind(10)
                .bind(1)
                .bind(8)
                .fetch_all(&mut c)
                .await
                .unwrap();
            let details: Vec<_> = rows.into_iter().map(|r| r.3).collect();
            println!("Pinned selection query plan: {details:?}");
            assert!(
                details
                    .iter()
                    .any(|d| d.contains("SEARCH j USING INDEX acquisition_jobs_due"))
            );
            assert!(!details.iter().any(|d| d.contains("TEMP B-TREE")));
            c.close().await.unwrap();
        });
    }
}
