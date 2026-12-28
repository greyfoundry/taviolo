//! Owned blocking native pending admission. No feed request, thread or scheduler is created.
use crate::{
    persistence::{
        acquisitions::{
            AcquisitionError, FeedRunStoppedRecord, PendingFeedCommand, PendingFeedLease,
            PendingFeedReply, RecurringAdmissionLimits, RecurringSourceHttpItem,
            RecurringSourceItemAdmission,
        },
        store::{RequestError, StoreClient, StoreOwner},
    },
    sources::http::FeedRunFailureDisposition,
};
use std::num::NonZeroU16;
use taviolo_core::security::{LibraryId, PrincipalId};

#[derive(Clone, Copy, Debug)]
pub struct PendingFeedExecutionInput {
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub lease: PendingFeedLease,
    pub on_failure: FeedRunFailureDisposition,
}
/// Only the owner can construct stopped evidence, after its synchronous commands return.
pub(crate) struct StoppedPendingFeed(PendingFeedExecutionInput);
impl StoppedPendingFeed {
    pub(crate) fn input(&self) -> PendingFeedExecutionInput {
        self.0
    }
}
/// One nonclone native context borrowing the store through its stopped boundary.
/// Commands are synchronous and exclusive. Temporary queue pressure leaves the original run open.
/// Losing the reply closes further admission and requires inspection/recovery; neither expiry nor
/// Drop promises success. The store cannot be consumed while this context can still issue commands.
/// ```compile_fail
/// use taviolo_runtime::{execution::recurring::{PendingFeedRun, PendingFeedExecutionInput}, persistence::store::StoreOwner};
/// fn premature_shutdown(owner: StoreOwner, input: PendingFeedExecutionInput) {
///     let mut run = PendingFeedRun::begin(&owner, input).unwrap();
///     drop(owner.shutdown());
///     let _ = run.try_finish();
/// }
/// ```
pub struct PendingFeedRun<'a> {
    _owner: &'a StoreOwner,
    client: StoreClient,
    input: PendingFeedExecutionInput,
    active: bool,
    needs_stop: bool,
}
impl<'a> PendingFeedRun<'a> {
    /// # Errors
    /// Requires an owned blocking context, exact fresh pending lease and current enabled scope.
    pub fn begin(
        owner: &'a StoreOwner,
        input: PendingFeedExecutionInput,
    ) -> Result<Self, RequestError<AcquisitionError>> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(RequestError::Operation(AcquisitionError::InvalidFeedRun));
        }
        let mut run = Self {
            _owner: owner,
            client: owner.client(),
            input,
            active: false,
            needs_stop: false,
        };
        match run.call(PendingFeedCommand::Begin {
            lease: input.lease,
            on_failure: input.on_failure,
        })? {
            PendingFeedReply::Begun => {
                run.active = true;
                run.needs_stop = true;
                Ok(run)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    fn call(
        &self,
        command: PendingFeedCommand,
    ) -> Result<PendingFeedReply, RequestError<AcquisitionError>> {
        self.client
            .pending_feed_blocking(self.input.principal, self.input.library, command)
    }
    fn active_call(
        &mut self,
        command: PendingFeedCommand,
    ) -> Result<PendingFeedReply, RequestError<AcquisitionError>> {
        self.ensure_active()?;
        let result = self.call(command);
        if matches!(
            result,
            Err(RequestError::Unavailable
                | RequestError::ShutdownUnconfirmed
                | RequestError::Operation(AcquisitionError::OutcomeUnknown))
        ) {
            self.active = false;
        }
        result
    }
    fn ensure_active(&self) -> Result<(), RequestError<AcquisitionError>> {
        if self.active {
            Ok(())
        } else {
            Err(RequestError::Operation(AcquisitionError::StaleAttempt))
        }
    }
    /// Queues an exact saved representation under the original budget; does not download it.
    /// # Errors
    /// Current grants, intent, lease, canonical order and fresh admission ceilings still apply.
    pub fn admit(
        &mut self,
        input: RecurringSourceHttpItem,
        limits: RecurringAdmissionLimits,
    ) -> Result<RecurringSourceItemAdmission, RequestError<AcquisitionError>> {
        match self.active_call(PendingFeedCommand::Admit {
            lease: self.input.lease,
            input: Box::new(input),
            limits,
        })? {
            PendingFeedReply::Admitted(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Completes only when the native fixed window is drained or its original budget is consumed.
    /// `None` retains ownership and unused budget while other work frees queue capacity.
    /// # Errors
    /// Requires current grants, enabled intent, exact lease and consistent native companions.
    pub fn try_finish(
        &mut self,
    ) -> Result<Option<FeedRunStoppedRecord>, RequestError<AcquisitionError>> {
        match self.active_call(PendingFeedCommand::Finish {
            lease: self.input.lease,
        })? {
            PendingFeedReply::Finished(v) => {
                if v.is_some() {
                    self.active = false;
                    self.needs_stop = false;
                }
                Ok(v)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// # Errors
    /// Renews an exact running enabled lease; never establishes stopped evidence.
    pub fn renew(&mut self, seconds: NonZeroU16) -> Result<(), RequestError<AcquisitionError>> {
        match self.active_call(PendingFeedCommand::Renew {
            lease: self.input.lease,
            seconds,
        })? {
            PendingFeedReply::Renewed => Ok(()),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Stops admission and records the original negative/cancelled outcome after accepted commands.
    /// # Errors
    /// A missing acknowledgement preserves uncertainty and requires native recovery.
    pub fn stop(&mut self) -> Result<FeedRunStoppedRecord, RequestError<AcquisitionError>> {
        if !self.needs_stop {
            return Err(RequestError::Operation(AcquisitionError::StaleAttempt));
        }
        self.active = false;
        match self.call(PendingFeedCommand::Stopped(StoppedPendingFeed(self.input)))? {
            PendingFeedReply::Finished(Some(v)) => {
                self.needs_stop = false;
                Ok(v)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
impl Drop for PendingFeedRun<'_> {
    fn drop(&mut self) {
        if self.needs_stop {
            self.active = false;
            self.needs_stop = false;
            let _ = self.call(PendingFeedCommand::Stopped(StoppedPendingFeed(self.input)));
        }
    }
}

/// Reconciles known undispatched work or explicitly recovered work of an ended store owner.
/// A current dispatched context cannot be retired by expiry or a caller's stopped assertion.
/// # Errors
/// Requires current scoped grants, exact original pending ownership and compatible recovery state.
pub fn reconcile_pending_feed_run(
    owner: &StoreOwner,
    principal: PrincipalId,
    library: LibraryId,
    lease: PendingFeedLease,
    disposition: FeedRunFailureDisposition,
) -> Result<FeedRunStoppedRecord, RequestError<AcquisitionError>> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(RequestError::Operation(AcquisitionError::InvalidFeedRun));
    }
    match owner.client().pending_feed_blocking(
        principal,
        library,
        PendingFeedCommand::Reconcile { lease, disposition },
    )? {
        PendingFeedReply::Finished(Some(v)) => Ok(v),
        _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
    }
}
