//! Complete owned document observations and stopped attempts share one transaction.
use super::*;
use crate::sources::http::{HttpCompletion, opds12::StoppedOpds12Run};
use taviolo_core::jobs::StoppedOutcome;

/// One bounded configured document observation, distinct from provider exhaustion or acquisition success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opds12RunObserved {
    pub run: RecurringOpds12RunRecord,
    pub generation: NonZeroU32,
    pub document: Opds12DocumentRecord,
    pub http: HttpCompletion,
    pub recorded_at: i64,
}
impl StoreClient {
    pub(crate) fn known_opds12_run_observation_blocking(
        &self,
        input: crate::sources::http::opds12::Opds12RunExecutionInput,
    ) -> Result<Option<Opds12RunObserved>, RequestError<AcquisitionError>> {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self.acquisition_blocking(AcquisitionOperation::Cycle(CycleOperation::Opds12Run(
            Opds12RunOperation::KnownObservation { scope, input },
        )))? {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds12Run(Opds12RunOutcome::Observed(v))) => {
                Ok(v.map(|v| *v))
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    #[cfg(test)]
    pub(crate) async fn record_opds12_run_stopped_for_test(
        &self,
        proof: StoppedOpds12Run,
    ) -> Result<(), RequestError<AcquisitionError>> {
        self.opds12_run(Opds12RunOperation::Stopped(Box::new(proof)))
            .await?;
        Ok(())
    }

    pub(crate) fn record_opds12_run_stopped(
        &self,
        proof: StoppedOpds12Run,
    ) -> Result<(Option<Opds12RunObserved>, Opds12RunStoppedRecord), RequestError<AcquisitionError>>
    {
        match self.acquisition_blocking(AcquisitionOperation::Cycle(CycleOperation::Opds12Run(
            Opds12RunOperation::Stopped(Box::new(proof)),
        )))? {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds12Run(Opds12RunOutcome::Observed(
                Some(v),
            ))) => {
                let record = Opds12RunStoppedRecord {
                    id: v.run.id,
                    attempts: v.run.attempts,
                    max_attempts: v.run.max_attempts,
                    state: v.run.state,
                };
                Ok((Some(*v), record))
            }
            AcquisitionOutcome::Cycle(CycleOutcome::Opds12Run(Opds12RunOutcome::Stopped(v))) => {
                Ok((None, v))
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Reads an original complete bounded document receipt without its private material or source key.
    /// # Errors
    /// Requires current scoped grants and consistent native result/document/attempt companions.
    pub async fn inspect_recurring_opds12_run_observation(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        id: RecurringOpds12RunId,
    ) -> Result<Option<Opds12RunObserved>, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        match self
            .opds12_run(Opds12RunOperation::Observation { scope, id })
            .await?
        {
            Opds12RunOutcome::Observed(v) => Ok(v.map(|v| *v)),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn read(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    id: RecurringOpds12RunId,
) -> Result<Option<Opds12RunObserved>, AcquisitionError> {
    let Some(run) = planning::read(c, runtime, scope, id).await? else {
        return Ok(None);
    };
    if run.mode == Opds12RunMode::PendingDrain {
        if run.state == JobState::Completed {
            pending::read_result(c, runtime, scope, id)
                .await?
                .ok_or(AcquisitionError::Integrity)?;
        }
        return Ok(None);
    }
    type Row = (i64, i64, i64, i64, i64, i64, i64, i64);
    let row:Option<Row>=sqlx::query_as("SELECT o.generation,o.document_source,o.document_revision,o.byte_length,o.status,o.redirects,o.recorded_at,a.result_phase FROM recurring_opds12_observations o JOIN recurring_opds12_attempts a ON a.run_id=o.run_id AND a.generation=o.generation WHERE o.run_id=? AND a.stopped_at IS NOT NULL").bind(id.0).fetch_optional(&mut *c).await?;
    let Some((
        generation,
        document_source,
        document_revision,
        bytes,
        status,
        redirects,
        recorded_at,
        result,
    )) = row
    else {
        if run.state == JobState::Completed {
            return Err(AcquisitionError::Integrity);
        }
        return Ok(None);
    };
    if run.state != JobState::Completed
        || result != 4
        || generation != i64::from(run.attempts)
        || document_source != run.configuration.reference.source.get() as i64
        || bytes <= 0
        || document_revision <= 0
        || bytes > i64::from(run.configuration.limits.bounds().bytes)
        || !(200..=299).contains(&status)
        || !(0..=10).contains(&redirects)
        || recorded_at < 0
    {
        return Err(AcquisitionError::Integrity);
    }
    let reference = Opds12DocumentRef {
        source: DiscoverySourceId::from_u64(document_source as u64)?,
        revision: NonZeroU64::new(document_revision as u64).ok_or(AcquisitionError::Integrity)?,
    };
    use super::super::sources::opds12_document::{
        self as custody, DocumentOperation, DocumentOutcome,
    };
    let document =
        match custody::apply(c, runtime, DocumentOperation::Inspect { scope, reference }).await? {
            DocumentOutcome::Record(Some(value)) => value,
            _ => return Err(AcquisitionError::Integrity),
        };
    if document.configuration != run.configuration.reference
        || u64::from(document.byte_count) != bytes as u64
    {
        return Err(AcquisitionError::Integrity);
    }
    Ok(Some(Opds12RunObserved {
        run,
        generation: NonZeroU32::new(generation as u32).ok_or(AcquisitionError::Integrity)?,
        document,
        http: HttpCompletion {
            byte_length: bytes as u64,
            status: status as u16,
            redirects: redirects as u8,
        },
        recorded_at,
    }))
}
pub(super) async fn known(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    input: crate::sources::http::opds12::Opds12RunExecutionInput,
) -> Result<Option<Opds12RunObserved>, AcquisitionError> {
    let Some(record) = read(c, runtime, scope, input.lease.attempt.run).await? else {
        return Ok(None);
    };
    if record.generation != input.lease.attempt.generation
        || leases::incarnation(c).await? != input.lease.attempt.incarnation
    {
        return Err(AcquisitionError::StaleAttempt);
    }
    type Row = (Option<Vec<u8>>, Option<Vec<u8>>, i64, Option<i64>);
    let (owner,incarnation,failure,retry):Row=sqlx::query_as("SELECT CASE WHEN length(a.owner)=16 THEN a.owner END,CASE WHEN length(a.incarnation)=16 THEN a.incarnation END,d.failure,d.retry_at FROM recurring_opds12_attempts a JOIN recurring_opds12_dispatches d ON d.run_id=a.run_id AND d.generation=a.generation WHERE a.run_id=? AND a.generation=? AND a.stopped_at IS NOT NULL AND a.result_phase=4")
        .bind(input.lease.attempt.run.0).bind(input.lease.attempt.generation.get()).fetch_one(c).await?;
    if owner.as_deref() != Some(input.lease.owner.get().to_be_bytes().as_slice())
        || incarnation.as_deref()
            != Some(
                input
                    .lease
                    .attempt
                    .incarnation
                    .get()
                    .to_be_bytes()
                    .as_slice(),
            )
    {
        return Err(AcquisitionError::StaleAttempt);
    }
    let expected = match input.on_failure {
        Opds12RunFailureDisposition::Fail => (0, None),
        Opds12RunFailureDisposition::RetryAt { not_before } if not_before >= 0 => {
            (1, Some(not_before))
        }
        _ => return Err(AcquisitionError::InvalidOpds12Run),
    };
    if (failure, retry) != expected {
        return Err(AcquisitionError::Opds12RunConflict);
    }
    Ok(Some(record))
}
pub(super) async fn stopped(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    proof: StoppedOpds12Run,
) -> Result<Opds12RunOutcome, AcquisitionError> {
    let (input, result) = proof.into_parts();
    let scope = Scope {
        principal: input.principal,
        library: input.library,
        permits: true,
    };
    if runtime.run()? != input.lease.owner {
        return Err(AcquisitionError::StaleAttempt);
    }
    type Raw = (
        i64,
        i64,
        i64,
        bool,
        i64,
        i64,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        i64,
        i64,
    );
    let row:Option<Raw>=sqlx::query_as("SELECT r.attempts,r.max_attempts,r.phase,r.cancel_requested,r.not_before,r.cycle_id,CASE WHEN length(a.owner)=16 THEN a.owner END,CASE WHEN length(a.incarnation)=16 THEN a.incarnation END,a.observed_at,a.lease_until FROM recurring_opds12_runs r JOIN discovery_cycles d ON d.id=r.cycle_id JOIN recurring_opds12_attempts a ON a.active_run_id=r.id AND a.generation=r.attempts WHERE r.id=? AND d.principal_id=? AND d.library_id=? AND a.generation=? AND a.dispatched_at IS NOT NULL AND a.stopped_at IS NULL")
        .bind(input.lease.attempt.run.0).bind(scope.principal.0 as i64).bind(scope.library.0 as i64).bind(input.lease.attempt.generation.get()).fetch_optional(&mut *c).await?;
    let (
        attempts,
        max_attempts,
        phase,
        cancel,
        prior_due,
        cycle,
        owner,
        incarnation,
        observed_at,
        lease_until,
    ) = row.ok_or(AcquisitionError::StaleAttempt)?;
    if owner.as_deref() != Some(input.lease.owner.get().to_be_bytes().as_slice())
        || incarnation.as_deref()
            != Some(
                input
                    .lease
                    .attempt
                    .incarnation
                    .get()
                    .to_be_bytes()
                    .as_slice(),
            )
        || leases::incarnation(c).await? != input.lease.attempt.incarnation
    {
        return Err(AcquisitionError::StaleAttempt);
    }
    let max_attempts = u32::try_from(max_attempts)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(AcquisitionError::Integrity)?;
    let attempts = u32::try_from(attempts).map_err(|_| AcquisitionError::Integrity)?;
    let current_state = leases::state(phase, cancel, prior_due)?;
    let mut job = taviolo_core::jobs::Job::from_snapshot(taviolo_core::jobs::JobSnapshot {
        id: NonZeroU128::new(u128::from(input.lease.attempt.run.get()))
            .ok_or(AcquisitionError::Integrity)?,
        incarnation: input.lease.attempt.incarnation,
        attempts,
        max_attempts,
        state: current_state,
    })
    .map_err(|_| AcquisitionError::Integrity)?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let authorized = match authorize(c, scope.principal, scope.library, true).await {
        Ok(()) => true,
        Err(AcquisitionError::Denied) => false,
        Err(e) => return Err(e),
    };
    let record = if authorized {
        Some(
            planning::read(c, runtime, scope, input.lease.attempt.run)
                .await?
                .ok_or(AcquisitionError::Integrity)?,
        )
    } else {
        None
    };
    let enabled = if let Some(record) = &record {
        match leases::enabled(c, scope, record).await {
            Ok(()) => true,
            Err(AcquisitionError::RecurringInterestDisabled | AcquisitionError::Denied) => false,
            Err(e) => return Err(e),
        }
    } else {
        false
    };
    let can_record = matches!(current_state, JobState::Running)
        && authorized
        && enabled
        && now >= observed_at
        && now < lease_until;
    let completed = if let (true, Ok(document)) = (can_record, result) {
        let record = record.ok_or(AcquisitionError::Integrity)?;
        if record.trigger.cycle.id.get() != cycle as u64
            || document.http.byte_length == 0
            || document.http.byte_length > u64::from(record.configuration.limits.bounds().bytes)
        {
            return Err(AcquisitionError::Integrity);
        }
        use super::super::sources::opds12_document::{
            self as custody, DocumentOperation, DocumentOutcome,
        };
        let expected = match custody::apply(
            c,
            runtime,
            DocumentOperation::Head {
                scope,
                source: record.configuration.reference.source,
            },
        )
        .await?
        {
            DocumentOutcome::Record(v) => v.map_or(0, |v| v.reference.revision.get()),
            _ => return Err(AcquisitionError::Integrity),
        };
        let saved = match custody::apply(
            c,
            runtime,
            DocumentOperation::Record {
                scope,
                expected,
                input: document.document,
            },
        )
        .await?
        {
            DocumentOutcome::Saved(v) => v,
            _ => return Err(AcquisitionError::Integrity),
        };
        if saved.replayed
            || saved.document.configuration != record.configuration.reference
            || u64::from(saved.document.byte_count) != document.http.byte_length
        {
            return Err(AcquisitionError::Integrity);
        }
        let inserted=sqlx::query("INSERT INTO recurring_opds12_observations(run_id,generation,document_source,document_revision,byte_length,status,redirects,recorded_at) VALUES(?,?,?,?,?,?,?,?)")
            .bind(record.id.0).bind(input.lease.attempt.generation.get()).bind(saved.document.reference.source.get() as i64).bind(saved.document.reference.revision.get() as i64).bind(document.http.byte_length as i64).bind(document.http.status).bind(document.http.redirects).bind(now).execute(&mut *c).await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
        true
    } else {
        false
    };
    let outcome = if completed {
        StoppedOutcome::Completed
    } else if matches!(
        current_state,
        JobState::Cancelling
            | JobState::Reconciling {
                cancel_requested: true
            }
    ) {
        StoppedOutcome::Cancelled
    } else {
        match input.on_failure {
            Opds12RunFailureDisposition::Fail => StoppedOutcome::Failed,
            Opds12RunFailureDisposition::RetryAt { not_before } => {
                StoppedOutcome::RetrySafe { not_before }
            }
        }
    };
    job.record_stopped(
        job.active_attempt().ok_or(AcquisitionError::StaleAttempt)?,
        outcome,
    )
    .map_err(|_| AcquisitionError::Integrity)?;
    let (phase, cancel, not_before) = match job.snapshot().state {
        JobState::Completed => (4, false, prior_due),
        JobState::Failed => (6, false, prior_due),
        JobState::Cancelled => (5, true, prior_due),
        JobState::Ready { not_before } => (0, false, not_before),
        _ => return Err(AcquisitionError::Integrity),
    };
    let changed=sqlx::query("UPDATE recurring_opds12_attempts SET stopped_at=?,result_phase=?,retry_at=? WHERE run_id=? AND generation=? AND owner=? AND stopped_at IS NULL AND dispatched_at IS NOT NULL")
        .bind(now).bind(phase).bind(not_before).bind(input.lease.attempt.run.0).bind(input.lease.attempt.generation.get()).bind(input.lease.owner.get().to_be_bytes().as_slice()).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let changed=sqlx::query("UPDATE recurring_opds12_runs SET phase=?,cancel_requested=?,not_before=?,active_generation=NULL WHERE id=? AND attempts=?")
        .bind(phase).bind(cancel).bind(not_before).bind(input.lease.attempt.run.0).bind(attempts).execute(&mut *c).await?;
    if changed.rows_affected() != 1 {
        return Err(AcquisitionError::Integrity);
    }
    let actual:(i64,bool,i64,Option<i64>,i64,i64)=sqlx::query_as("SELECT r.phase,r.cancel_requested,r.not_before,r.active_generation,a.result_phase,a.stopped_at FROM recurring_opds12_runs r JOIN recurring_opds12_attempts a ON a.run_id=r.id AND a.generation=r.attempts WHERE r.id=?").bind(input.lease.attempt.run.0).fetch_one(&mut *c).await?;
    if actual != (phase, cancel, not_before, None, phase, now) {
        return Err(AcquisitionError::Integrity);
    }
    if completed {
        Ok(Opds12RunOutcome::Observed(Some(Box::new(
            read(c, runtime, scope, input.lease.attempt.run)
                .await?
                .ok_or(AcquisitionError::Integrity)?,
        ))))
    } else {
        Ok(Opds12RunOutcome::Stopped(Opds12RunStoppedRecord {
            id: input.lease.attempt.run,
            attempts,
            max_attempts,
            state: job.snapshot().state,
        }))
    }
}
