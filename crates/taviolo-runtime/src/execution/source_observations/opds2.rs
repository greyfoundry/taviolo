use super::*;
use crate::{
    persistence::acquisitions::{
        Opds2RunClaimDecision, Opds2RunClaimLimits, Opds2RunFailureDisposition, Opds2RunMode,
        Opds2RunReadyQuery,
    },
    sources::http::Opds2RunExecutionInput,
};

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
            // Keep admission stopped during a possibly committing call or unwind.
            self.halted = true;
            let event = match self.runtime.block_on(self.client.claim_recurring_opds2_run(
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
                        Err(error) => {
                            report.halted = Some(ObservationHalt::ExecutionFailed);
                            ObservationEvent::ExecutionFailed { run, error }
                        }
                    }
                }
                Err(error) => {
                    report.halted = Some(ObservationHalt::ClaimFailed);
                    ObservationEvent::ClaimFailed { run, error }
                }
            };
            report.events.push(event);
            if self.halted {
                report.next = None;
                break;
            }
        }
        Ok(report)
    }
}
