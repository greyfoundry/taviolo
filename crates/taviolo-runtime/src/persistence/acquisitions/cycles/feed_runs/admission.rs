//! Original resolved media admission after a complete owned source observation.
use super::*;

// Only this native loader constructs the managed context; callers provide no completion flag.
pub(in crate::persistence) struct ManagedFeedCycle {
    cycle: DiscoveryCycleId,
    pending: bool,
    replay_only: bool,
}
impl ManagedFeedCycle {
    pub(in crate::persistence) fn cycle(&self) -> DiscoveryCycleId {
        self.cycle
    }
    pub(in crate::persistence) fn pending(&self) -> bool {
        self.pending
    }
    pub(in crate::persistence) fn replay_only(&self) -> bool {
        self.replay_only
    }
    pub(super) async fn from_pending(
        c: &mut SqliteConnection,
        runtime: &mut SourceRuntime<'_>,
        scope: Scope,
        lease: PendingFeedLease,
    ) -> Result<Self, AcquisitionError> {
        let record = super::pending::active(c, runtime, scope, lease).await?;
        Ok(Self {
            cycle: record.trigger.cycle.id,
            pending: true,
            replay_only: false,
        })
    }
}

impl StoreClient {
    /// Admits one original representation under a complete managed feed run's pinned cycle.
    /// The existing permanent canonical charge and HTTP intent commit on the same held connection.
    /// This queues a media job; it does not execute or complete that job.
    /// # Errors
    /// Requires current scoped grants and an exact complete stopped source observation or native
    /// pending result. A completed pending result permits only the original full-intent replay;
    /// fresh source admission retains the existing current limits and original canonical charge.
    pub async fn admit_recurring_feed_http_item(
        &self,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
        run: RecurringFeedRunId,
        input: RecurringSourceHttpItem,
        limits: RecurringAdmissionLimits,
    ) -> Result<RecurringSourceItemAdmission, RequestError<AcquisitionError>> {
        let scope = Scope::new(principal, library, operator_permits)?;
        super::super::pending::material::validate_admission(&input)
            .map_err(RequestError::Operation)?;
        match self
            .feed_run(FeedRunOperation::AdmitItem {
                scope,
                run,
                input: Box::new(input),
                limits,
            })
            .await?
        {
            FeedRunOutcome::Admitted(value) => Ok(value),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}

pub(super) async fn admit(
    c: &mut SqliteConnection,
    runtime: &mut SourceRuntime<'_>,
    scope: Scope,
    run: RecurringFeedRunId,
    input: RecurringSourceHttpItem,
    limits: RecurringAdmissionLimits,
) -> Result<RecurringSourceItemAdmission, AcquisitionError> {
    let context = if let Some(observed) = observation::read(c, runtime, scope, run).await? {
        ManagedFeedCycle {
            cycle: observed.run.trigger.cycle.id,
            pending: false,
            replay_only: false,
        }
    } else {
        match planning::read(c, runtime, scope, run).await? {
            None => return Err(AcquisitionError::FeedRunNotFound),
            Some(record) if record.mode == FeedRunMode::PendingDrain => {
                let drained = super::pending::read_result(c, runtime, scope, run)
                    .await?
                    .ok_or(AcquisitionError::FeedRunModeMismatch)?;
                ManagedFeedCycle {
                    cycle: drained.run.trigger.cycle.id,
                    pending: true,
                    replay_only: true,
                }
            }
            Some(_) => return Err(AcquisitionError::FeedRunObservationRequired),
        }
    };
    super::super::pending::material::admit_from_feed(c, runtime, scope, context, input, limits)
        .await
}
