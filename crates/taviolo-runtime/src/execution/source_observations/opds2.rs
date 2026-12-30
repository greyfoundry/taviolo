use super::*;
use crate::{
    persistence::acquisitions::{
        Opds2RunClaimDecision, Opds2RunClaimLimits, Opds2RunFailureDisposition, Opds2RunMode,
        Opds2RunReadyQuery, RecurringOpds2RunInput,
    },
    sources::http::Opds2RunExecutionInput,
};

use taviolo_core::jobs::JobState;

impl SourceObservationContext<'_> {
    /// Processes at most the supplied source's one finite live observe page.
    /// Every claim rechecks current authority, intent, capacity, cooldowns and bounds.
    /// No deferred candidate falls back to another source or pending-drain mode.
    /// # Errors
    /// Refuses stopped/async contexts, other modes and negative retry time before
    /// any claim. Metadata errors halt this instance; attempted effects are events.
    pub fn observe_opds2_page(
        &mut self,
        query: Opds2RunReadyQuery,
        limits: Opds2RunClaimLimits,
        on_failure: Opds2RunFailureDisposition,
    ) -> Result<Opds2ObservationPage, SourceObservationError> {
        self.ensure_ready()?;
        if query.mode != Opds2RunMode::Observe {
            return Err(SourceObservationError::InvalidMode);
        }
        if matches!(on_failure, Opds2RunFailureDisposition::RetryAt { not_before } if not_before < 0)
        {
            return Err(SourceObservationError::InvalidFailureDisposition);
        }
        let page = match self
            .runtime
            .block_on(self.client.list_ready_recurring_opds2_runs(
                self.principal,
                self.library,
                self.operator_permits,
                query,
            )) {
            Ok(page) => page,
            Err(error) => {
                self.halted = true;
                return Err(SourceObservationError::Request(error));
            }
        };
        let mut report = ObservationPage {
            events: Vec::with_capacity(page.entries.len()),
            next: page.next,
            halted: None,
        };
        for record in page.entries {
            if !self.source_available() {
                self.halted = true;
                report.halted = Some(ObservationHalt::SourceUnavailable);
                report.next = None;
                break;
            }
            let run = record.id;
            let event = self.observe_opds2_run(run, limits, on_failure);
            report.halted = match &event {
                ObservationEvent::ClaimFailed { .. } => Some(ObservationHalt::ClaimFailed),
                ObservationEvent::ExecutionFailed { .. } => Some(ObservationHalt::ExecutionFailed),
                _ => None,
            };
            report.events.push(event);
            if self.halted {
                report.next = None;
                break;
            }
        }
        Ok(report)
    }

    /// Plans one explicit anchored occurrence and observes only that original run.
    /// `None` means no due plan. Acknowledged plans remain available with any later
    /// outcome error; complete originals return their native receipt without HTTP.
    /// Document custody implies no media eligibility or admission. Cycle counts
    /// retain their current canonical SDK meaning across later admissions.
    /// # Errors
    /// Refuses invalid/stopped contexts or retry time before planning. A failed
    /// planning acknowledgement stops admission and requires exact reconciliation.
    pub fn plan_and_observe_opds2(
        &mut self,
        input: RecurringOpds2RunInput,
        limits: Opds2RunClaimLimits,
        on_failure: Opds2RunFailureDisposition,
    ) -> Result<Option<PlannedOpds2Observation>, SourceObservationError> {
        self.ensure_ready()?;
        if matches!(on_failure, Opds2RunFailureDisposition::RetryAt { not_before } if not_before < 0)
        {
            return Err(SourceObservationError::InvalidFailureDisposition);
        }
        self.halted = true;
        let plan = match self
            .runtime
            .block_on(self.client.plan_next_recurring_opds2_run(
                self.principal,
                self.library,
                self.operator_permits,
                input,
            )) {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                self.halted = false;
                return Ok(None);
            }
            Err(error) => return Err(SourceObservationError::Request(error)),
        };
        let outcome = if plan.record.state == JobState::Completed {
            match self
                .runtime
                .block_on(self.client.inspect_recurring_opds2_run_observation(
                    self.principal,
                    self.library,
                    self.operator_permits,
                    plan.record.id,
                )) {
                Ok(Some(observation)) => {
                    self.halted = false;
                    Ok(PlannedObservationOutcome::Replayed(observation))
                }
                Ok(None) => Err(SourceObservationError::Request(RequestError::Operation(
                    AcquisitionError::Integrity,
                ))),
                Err(error) => Err(SourceObservationError::Request(error)),
            }
        } else if !self.source_available() {
            Err(SourceObservationError::SourceUnavailable)
        } else {
            Ok(PlannedObservationOutcome::Attempted(
                self.observe_opds2_run(plan.record.id, limits, on_failure),
            ))
        };
        Ok(Some(PlannedObservation { plan, outcome }))
    }

    /// Observes only an already planned original handle; never replans or scans a page.
    /// Missing handles return `None`. Completed originals replay their retained receipt
    /// without a claim, source request or admission charge. Current grants still apply.
    /// # Errors
    /// Refuses stopped/async contexts, pending-drain mode and invalid retry time.
    /// Metadata or acknowledgement errors halt admission for exact reconciliation.
    /// Attempt failures remain typed events and leave this instance stopped.
    pub fn observe_original_opds2(
        &mut self,
        run: RecurringOpds2RunId,
        limits: Opds2RunClaimLimits,
        on_failure: Opds2RunFailureDisposition,
    ) -> Result<Option<OriginalOpds2Observation>, SourceObservationError> {
        self.ensure_ready()?;
        if matches!(on_failure, Opds2RunFailureDisposition::RetryAt { not_before } if not_before < 0)
        {
            return Err(SourceObservationError::InvalidFailureDisposition);
        }
        self.halted = true;
        let record = match self
            .runtime
            .block_on(self.client.inspect_recurring_opds2_run(
                self.principal,
                self.library,
                self.operator_permits,
                run,
            )) {
            Ok(Some(record)) => record,
            Ok(None) => {
                self.halted = false;
                return Ok(None);
            }
            Err(error) => return Err(SourceObservationError::Request(error)),
        };
        if record.mode != Opds2RunMode::Observe {
            self.halted = false;
            return Err(SourceObservationError::InvalidMode);
        }
        if record.state == JobState::Completed {
            return match self
                .runtime
                .block_on(self.client.inspect_recurring_opds2_run_observation(
                    self.principal,
                    self.library,
                    self.operator_permits,
                    run,
                )) {
                Ok(Some(observation)) => {
                    self.halted = false;
                    Ok(Some(PlannedObservationOutcome::Replayed(observation)))
                }
                Ok(None) => Err(SourceObservationError::Request(RequestError::Operation(
                    AcquisitionError::Integrity,
                ))),
                Err(error) => Err(SourceObservationError::Request(error)),
            };
        }
        if !self.source_available() {
            return Err(SourceObservationError::SourceUnavailable);
        }
        Ok(Some(PlannedObservationOutcome::Attempted(
            self.observe_opds2_run(run, limits, on_failure),
        )))
    }

    fn observe_opds2_run(
        &mut self,
        run: RecurringOpds2RunId,
        limits: Opds2RunClaimLimits,
        on_failure: Opds2RunFailureDisposition,
    ) -> Opds2ObservationEvent {
        // Keep admission stopped through any possibly committing call or unwind.
        self.halted = true;
        match self.runtime.block_on(self.client.claim_recurring_opds2_run(
            self.principal,
            self.library,
            self.operator_permits,
            run,
            limits,
        )) {
            Ok(Opds2RunClaimDecision::Deferred(reason)) => {
                self.halted = false;
                ObservationEvent::Deferred { run, reason }
            }
            Ok(Opds2RunClaimDecision::Claimed(claim)) => {
                let lease = claim.lease;
                drop(claim);
                match self.source.observe_opds2_run(
                    self.owner,
                    Opds2RunExecutionInput {
                        principal: self.principal,
                        library: self.library,
                        lease,
                        limits,
                        on_failure,
                    },
                ) {
                    Ok(observation) => {
                        self.halted = false;
                        ObservationEvent::Observed { run, observation }
                    }
                    Err(error) => ObservationEvent::ExecutionFailed { run, error },
                }
            }
            Err(error) => ObservationEvent::ClaimFailed { run, error },
        }
    }
}
