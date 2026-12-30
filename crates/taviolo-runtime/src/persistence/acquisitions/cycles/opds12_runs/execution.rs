//! Native single-dispatch transitions for the existing joined HTTP owner.
use super::*;
use crate::sources::http::opds12::Opds12RunExecutionInput;

pub(crate) struct Opds12RunDispatch {
    pub(crate) claim: Opds12RunClaim,
}
impl StoreClient {
    pub(crate) fn begin_opds12_run_blocking(
        &self,
        input: Opds12RunExecutionInput,
    ) -> Result<Opds12RunDispatch, RequestError<AcquisitionError>> {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self.acquisition_blocking(AcquisitionOperation::Cycle(CycleOperation::Opds12Run(
            Opds12RunOperation::Begin { scope, input },
        )))? {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds12Run(Opds12RunOutcome::Dispatch(v))) => {
                Ok(*v)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) async fn current_opds12_run_claim(
        &self,
        input: Opds12RunExecutionInput,
    ) -> Result<Opds12RunClaim, RequestError<AcquisitionError>> {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self
            .opds12_run(Opds12RunOperation::Current { scope, input })
            .await?
        {
            Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Claimed(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) async fn opds12_run_source_gate(
        &self,
        input: Opds12RunExecutionInput,
        host: super::super::super::SourceHost,
    ) -> Result<Option<super::super::super::SourceCooldownDelay>, RequestError<AcquisitionError>>
    {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self
            .opds12_run(Opds12RunOperation::SourceGate { scope, input, host })
            .await?
        {
            Opds12RunOutcome::SourceGate(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: Opds12RunOperation,
) -> Result<Opds12RunOutcome, AcquisitionError> {
    let (scope, input, begin, host) = match operation {
        Opds12RunOperation::Begin { scope, input } => (scope, input, true, None),
        Opds12RunOperation::Current { scope, input } => (scope, input, false, None),
        Opds12RunOperation::SourceGate { scope, input, host } => (scope, input, false, Some(host)),
        _ => return Err(AcquisitionError::Integrity),
    };
    let (failure, retry) = match input.on_failure {
        Opds12RunFailureDisposition::Fail => (0, None),
        Opds12RunFailureDisposition::RetryAt { not_before } if not_before >= 0 => {
            (1, Some(not_before))
        }
        _ => return Err(AcquisitionError::InvalidOpds12Run),
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let lease = input.lease;
    let (status, observed) = leases::exact(c, runtime, scope, lease).await?;
    if status.record.mode != Opds12RunMode::Observe {
        return Err(AcquisitionError::Opds12RunInterface);
    }
    if status.record.state != JobState::Running || now < observed || now >= status.lease_until {
        return Err(AcquisitionError::StaleAttempt);
    }
    leases::enabled(c, scope, &status.record).await?;
    if !leases::fits(status.record.configuration.limits, input.limits.opds) {
        return Err(AcquisitionError::InvalidLimits);
    }
    let source_delay = super::super::source_restrictions::gate(
        c,
        scope,
        status.record.configuration.reference.source,
        now,
    )
    .await?;
    if begin && source_delay.is_some() {
        return Err(AcquisitionError::SourceCooling);
    }
    let (dispatched, original_failure, original_retry): (Option<i64>,Option<i64>,Option<i64>) = sqlx::query_as(
        "SELECT dispatched_at,dispatch_failure,dispatch_retry_at FROM recurring_opds12_attempts WHERE run_id=? AND generation=?",
    ).bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).fetch_one(&mut *c).await?;
    if begin == dispatched.is_some() {
        return Err(AcquisitionError::StaleAttempt);
    }
    if !begin && (original_failure != Some(failure) || original_retry != retry) {
        return Err(AcquisitionError::Opds12RunConflict);
    }
    if let Some(host) = host {
        let host_delay = super::super::super::cooldowns::host_eligibility(
            c,
            runtime,
            scope.principal,
            scope.library,
            &host,
            now,
        )
        .await?;
        return Ok(Opds12RunOutcome::SourceGate(
            super::super::super::cooldowns::combine(source_delay, host_delay),
        ));
    }
    use super::super::sources::opds12_configuration::{
        self as configuration, Opds12Operation, Opds12Outcome,
    };
    let configuration = match configuration::apply(
        c,
        runtime,
        Opds12Operation::Resolve {
            scope,
            reference: status.record.configuration.reference,
        },
    )
    .await?
    {
        Opds12Outcome::Resolved(Some(v)) => v,
        _ => return Err(AcquisitionError::Integrity),
    };
    if begin {
        let inserted=sqlx::query("INSERT INTO recurring_opds12_dispatches(run_id,generation,began_at,failure,retry_at) VALUES(?,?,?,?,?)")
            .bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).bind(now).bind(failure).bind(retry).execute(&mut *c).await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
        let changed=sqlx::query("UPDATE recurring_opds12_attempts SET dispatched_at=?,observed_at=?,dispatch_failure=?,dispatch_retry_at=? WHERE run_id=? AND generation=? AND dispatched_at IS NULL AND stopped_at IS NULL")
            .bind(now).bind(now).bind(failure).bind(retry).bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).execute(&mut *c).await?;
        let actual:(Option<i64>,Option<i64>,Option<i64>,i64)=sqlx::query_as("SELECT a.dispatched_at,a.dispatch_failure,a.dispatch_retry_at,(SELECT count(*) FROM recurring_opds12_dispatch_links d WHERE d.run_id=a.run_id AND d.generation=a.generation AND d.began_at=a.dispatched_at) FROM recurring_opds12_attempts a WHERE run_id=? AND generation=?").bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).fetch_one(&mut *c).await?;
        if changed.rows_affected() != 1 || actual != (Some(now), Some(failure), retry, 1) {
            return Err(AcquisitionError::Integrity);
        }
    }
    let claim = Opds12RunClaim {
        record: status.record,
        lease,
        lease_until: status.lease_until,
        configuration,
    };
    if begin {
        Ok(Opds12RunOutcome::Dispatch(Box::new(Opds12RunDispatch {
            claim,
        })))
    } else {
        Ok(Opds12RunOutcome::Claimed(Opds12RunClaimDecision::Claimed(
            Box::new(claim),
        )))
    }
}
