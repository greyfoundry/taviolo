use super::*;
use crate::{
    adapters::sources::feeds::FeedEntry,
    persistence::acquisitions::{
        DiscoveryEligibility, FeedRunClaimDecision, FeedRunClaimLimits, FeedRunMode,
        FeedRunReadyQuery, RecurringFeedRunInput,
    },
    sources::http::{FeedRunExecutionInput, FeedRunFailureDisposition},
};

use taviolo_core::jobs::JobState;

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
            let event = self.observe_feed_run(run, limits, on_failure, &mut eligibility);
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

    /// Plans at most one explicit anchored occurrence, then observes that exact run.
    /// Complete originals recover their native receipt without another source request.
    /// `None` means no due plan. `Some` retains its acknowledged plan even when its
    /// subsequent outcome is an error. Receipt cycle counts remain current SDK metadata.
    /// This never selects an unrelated ready run or admits media.
    /// # Errors
    /// Refuses invalid/stopped contexts or retry time before planning. A failed planning
    /// acknowledgement stops this instance and requires exact inspection/reconciliation.
    pub fn plan_and_observe_feed<F>(
        &mut self,
        input: RecurringFeedRunInput,
        limits: FeedRunClaimLimits,
        on_failure: FeedRunFailureDisposition,
        mut eligibility: F,
    ) -> Result<Option<PlannedFeedObservation>, SourceObservationError>
    where
        F: FnMut(&FeedEntry) -> DiscoveryEligibility,
    {
        self.ensure_ready()?;
        if matches!(on_failure, FeedRunFailureDisposition::RetryAt { not_before } if not_before < 0)
        {
            return Err(SourceObservationError::InvalidFailureDisposition);
        }
        self.halted = true;
        let plan = match self
            .runtime
            .block_on(self.client.plan_next_recurring_feed_run(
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
                .block_on(self.client.inspect_recurring_feed_run_observation(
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
            Ok(PlannedObservationOutcome::Attempted(self.observe_feed_run(
                plan.record.id,
                limits,
                on_failure,
                &mut eligibility,
            )))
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
    pub fn observe_original_feed<F>(
        &mut self,
        run: RecurringFeedRunId,
        limits: FeedRunClaimLimits,
        on_failure: FeedRunFailureDisposition,
        mut eligibility: F,
    ) -> Result<Option<OriginalFeedObservation>, SourceObservationError>
    where
        F: FnMut(&FeedEntry) -> DiscoveryEligibility,
    {
        self.ensure_ready()?;
        if matches!(on_failure, FeedRunFailureDisposition::RetryAt { not_before } if not_before < 0)
        {
            return Err(SourceObservationError::InvalidFailureDisposition);
        }
        self.halted = true;
        let record = match self
            .runtime
            .block_on(self.client.inspect_recurring_feed_run(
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
        if record.mode != FeedRunMode::Observe {
            self.halted = false;
            return Err(SourceObservationError::InvalidMode);
        }
        if record.state == JobState::Completed {
            return match self
                .runtime
                .block_on(self.client.inspect_recurring_feed_run_observation(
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
            self.observe_feed_run(run, limits, on_failure, &mut eligibility),
        )))
    }

    fn observe_feed_run<F>(
        &mut self,
        run: RecurringFeedRunId,
        limits: FeedRunClaimLimits,
        on_failure: FeedRunFailureDisposition,
        eligibility: &mut F,
    ) -> FeedObservationEvent
    where
        F: FnMut(&FeedEntry) -> DiscoveryEligibility,
    {
        // Keep admission stopped through any possibly committing call or unwind.
        self.halted = true;
        match self.runtime.block_on(self.client.claim_recurring_feed_run(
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
                    &mut *eligibility,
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
