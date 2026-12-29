//! Native single-dispatch transitions for the existing joined HTTP owner.
use super::*;
use crate::sources::http::opds2::Opds2RunExecutionInput;

pub(crate) struct Opds2RunDispatch {
    pub(crate) claim: Opds2RunClaim,
}
impl StoreClient {
    pub(crate) fn begin_opds2_run_blocking(
        &self,
        input: Opds2RunExecutionInput,
    ) -> Result<Opds2RunDispatch, RequestError<AcquisitionError>> {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self.acquisition_blocking(AcquisitionOperation::Cycle(CycleOperation::Opds2Run(
            Opds2RunOperation::Begin { scope, input },
        )))? {
            AcquisitionOutcome::Cycle(CycleOutcome::Opds2Run(Opds2RunOutcome::Dispatch(v))) => {
                Ok(*v)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) async fn current_opds2_run_claim(
        &self,
        input: Opds2RunExecutionInput,
    ) -> Result<Opds2RunClaim, RequestError<AcquisitionError>> {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self
            .opds2_run(Opds2RunOperation::Current { scope, input })
            .await?
        {
            Opds2RunOutcome::Claimed(Opds2RunClaimDecision::Claimed(v)) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    pub(crate) async fn opds2_run_source_gate(
        &self,
        input: Opds2RunExecutionInput,
        host: super::super::super::SourceHost,
    ) -> Result<Option<super::super::super::SourceCooldownDelay>, RequestError<AcquisitionError>>
    {
        let scope = Scope::new(input.principal, input.library, true)?;
        match self
            .opds2_run(Opds2RunOperation::SourceGate { scope, input, host })
            .await?
        {
            Opds2RunOutcome::SourceGate(v) => Ok(v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
pub(super) async fn apply(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    operation: Opds2RunOperation,
) -> Result<Opds2RunOutcome, AcquisitionError> {
    let (scope, input, begin, host) = match operation {
        Opds2RunOperation::Begin { scope, input } => (scope, input, true, None),
        Opds2RunOperation::Current { scope, input } => (scope, input, false, None),
        Opds2RunOperation::SourceGate { scope, input, host } => (scope, input, false, Some(host)),
        _ => return Err(AcquisitionError::Integrity),
    };
    let (failure, retry) = match input.on_failure {
        Opds2RunFailureDisposition::Fail => (0, None),
        Opds2RunFailureDisposition::RetryAt { not_before } if not_before >= 0 => {
            (1, Some(not_before))
        }
        _ => return Err(AcquisitionError::InvalidOpds2Run),
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if now < 0 {
        return Err(AcquisitionError::Clock);
    }
    let lease = input.lease;
    let (status, observed) = leases::exact(c, runtime, scope, lease).await?;
    if status.record.mode != Opds2RunMode::Observe {
        return Err(AcquisitionError::Opds2RunInterface);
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
        "SELECT dispatched_at,dispatch_failure,dispatch_retry_at FROM recurring_opds2_attempts WHERE run_id=? AND generation=?",
    ).bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).fetch_one(&mut *c).await?;
    if begin == dispatched.is_some() {
        return Err(AcquisitionError::StaleAttempt);
    }
    if !begin && (original_failure != Some(failure) || original_retry != retry) {
        return Err(AcquisitionError::Opds2RunConflict);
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
        return Ok(Opds2RunOutcome::SourceGate(
            super::super::super::cooldowns::combine(source_delay, host_delay),
        ));
    }
    use super::super::sources::opds_configuration::{
        self as configuration, Opds2Operation, Opds2Outcome,
    };
    let configuration = match configuration::apply(
        c,
        runtime,
        Opds2Operation::Resolve {
            scope,
            reference: status.record.configuration.reference,
        },
    )
    .await?
    {
        Opds2Outcome::Resolved(Some(v)) => v,
        _ => return Err(AcquisitionError::Integrity),
    };
    if begin {
        let inserted=sqlx::query("INSERT INTO recurring_opds2_dispatches(run_id,generation,began_at,failure,retry_at) VALUES(?,?,?,?,?)")
            .bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).bind(now).bind(failure).bind(retry).execute(&mut *c).await?;
        if inserted.rows_affected() != 1 {
            return Err(AcquisitionError::Integrity);
        }
        let changed=sqlx::query("UPDATE recurring_opds2_attempts SET dispatched_at=?,observed_at=?,dispatch_failure=?,dispatch_retry_at=? WHERE run_id=? AND generation=? AND dispatched_at IS NULL AND stopped_at IS NULL")
            .bind(now).bind(now).bind(failure).bind(retry).bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).execute(&mut *c).await?;
        let actual:(Option<i64>,Option<i64>,Option<i64>,i64)=sqlx::query_as("SELECT a.dispatched_at,a.dispatch_failure,a.dispatch_retry_at,(SELECT count(*) FROM recurring_opds2_dispatch_links d WHERE d.run_id=a.run_id AND d.generation=a.generation AND d.began_at=a.dispatched_at) FROM recurring_opds2_attempts a WHERE run_id=? AND generation=?").bind(lease.attempt.run.0).bind(lease.attempt.generation.get()).fetch_one(&mut *c).await?;
        if changed.rows_affected() != 1 || actual != (Some(now), Some(failure), retry, 1) {
            return Err(AcquisitionError::Integrity);
        }
    }
    let claim = Opds2RunClaim {
        record: status.record,
        lease,
        lease_until: status.lease_until,
        configuration,
    };
    if begin {
        Ok(Opds2RunOutcome::Dispatch(Box::new(Opds2RunDispatch {
            claim,
        })))
    } else {
        Ok(Opds2RunOutcome::Claimed(Opds2RunClaimDecision::Claimed(
            Box::new(claim),
        )))
    }
}
