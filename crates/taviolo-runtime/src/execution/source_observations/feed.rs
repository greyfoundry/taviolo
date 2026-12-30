use super::*;
use crate::{
    adapters::sources::feeds::FeedEntry,
    persistence::acquisitions::{
        DiscoveryEligibility, FeedRunClaimDecision, FeedRunClaimLimits, FeedRunMode,
        FeedRunReadyQuery,
    },
    sources::http::{FeedRunExecutionInput, FeedRunFailureDisposition},
};

impl SourceObservationContext<'_> {
    /// Processes at most the supplied source's one finite live observe page.
    /// Every claim rechecks current authority, intent, capacity, cooldowns and bounds.
    /// No deferred candidate falls back to another source or pending-drain mode.
    /// # Errors
    /// Refuses stopped/async contexts, other modes and negative retry time before
    /// any claim. Metadata errors halt this instance; attempted effects are events.
    pub fn observe_feed_page<F>(
        &mut self,
        query: FeedRunReadyQuery,
        limits: FeedRunClaimLimits,
        on_failure: FeedRunFailureDisposition,
        mut eligibility: F,
    ) -> Result<FeedObservationPage, SourceObservationError>
    where
        F: FnMut(&FeedEntry) -> DiscoveryEligibility,
    {
        self.ensure_ready()?;
        if query.mode != FeedRunMode::Observe {
            return Err(SourceObservationError::InvalidMode);
        }
        if matches!(on_failure, FeedRunFailureDisposition::RetryAt { not_before } if not_before < 0)
        {
            return Err(SourceObservationError::InvalidFailureDisposition);
        }
        let page = match self
            .runtime
            .block_on(self.client.list_ready_recurring_feed_runs(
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
            let event = match self.runtime.block_on(self.client.claim_recurring_feed_run(
                self.principal,
                self.library,
                self.operator_permits,
                run,
                limits,
            )) {
                Ok(FeedRunClaimDecision::Deferred(reason)) => {
                    self.halted = false;
                    ObservationEvent::Deferred { run, reason }
                }
                Ok(FeedRunClaimDecision::Claimed(claim)) => {
                    let lease = claim.lease;
                    drop(claim);
                    match self.source.observe_feed(
                        self.owner,
                        FeedRunExecutionInput {
                            principal: self.principal,
                            library: self.library,
                            lease,
                            limits,
                            on_failure,
                        },
                        &mut eligibility,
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
