//! Owned blocking native pending admission. No feed request, thread or scheduler is created.
use crate::persistence::{
    acquisitions::{
        AcquisitionError, Opds12RunFailureDisposition, Opds12RunStoppedRecord,
        PendingOpds12Command, PendingOpds12Lease, PendingOpds12Reply, RecurringAdmissionLimits,
        RecurringOpds12HttpItem, RecurringOpds12ItemAdmission,
    },
    store::{RequestError, StoreClient, StoreOwner},
};
use std::num::NonZeroU16;
use taviolo_core::security::{LibraryId, PrincipalId};

#[derive(Clone, Copy, Debug)]
pub struct PendingOpds12ExecutionInput {
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub lease: PendingOpds12Lease,
    pub on_failure: Opds12RunFailureDisposition,
}
/// Only the owner can construct stopped evidence, after its synchronous commands return.
pub(crate) struct StoppedPendingOpds12(PendingOpds12ExecutionInput);
impl StoppedPendingOpds12 {
    pub(crate) fn input(&self) -> PendingOpds12ExecutionInput {
        self.0
    }
}
/// One nonclone native context borrowing the store through its stopped boundary.
/// Commands are synchronous and exclusive. Temporary queue pressure leaves the original run open.
/// Losing the reply closes further admission and requires inspection/recovery; neither expiry nor
/// Drop promises success. The store cannot be consumed while this context can still issue commands.
/// ```compile_fail
/// use taviolo_runtime::{execution::opds12_pending::{PendingOpds12Run, PendingOpds12ExecutionInput}, persistence::store::StoreOwner};
/// fn premature_shutdown(owner: StoreOwner, input: PendingOpds12ExecutionInput) {
///     let mut run = PendingOpds12Run::begin(&owner, input).unwrap();
///     drop(owner.shutdown());
///     let _ = run.try_finish();
/// }
/// ```
pub struct PendingOpds12Run<'a> {
    _owner: &'a StoreOwner,
    client: StoreClient,
    input: PendingOpds12ExecutionInput,
    active: bool,
    needs_stop: bool,
}
impl<'a> PendingOpds12Run<'a> {
    /// # Errors
    /// Requires an owned blocking context, exact fresh pending lease and current enabled scope.
    pub fn begin(
        owner: &'a StoreOwner,
        input: PendingOpds12ExecutionInput,
    ) -> Result<Self, RequestError<AcquisitionError>> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(RequestError::Operation(AcquisitionError::InvalidOpds12Run));
        }
        let mut run = Self {
            _owner: owner,
            client: owner.client(),
            input,
            active: false,
            needs_stop: false,
        };
        match run.call(PendingOpds12Command::Begin {
            lease: input.lease,
            on_failure: input.on_failure,
        })? {
            PendingOpds12Reply::Begun => {
                run.active = true;
                run.needs_stop = true;
                Ok(run)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    fn call(
        &self,
        command: PendingOpds12Command,
    ) -> Result<PendingOpds12Reply, RequestError<AcquisitionError>> {
        self.client
            .pending_opds12_blocking(self.input.principal, self.input.library, command)
    }
    fn active_call(
        &mut self,
        command: PendingOpds12Command,
    ) -> Result<PendingOpds12Reply, RequestError<AcquisitionError>> {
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
        input: RecurringOpds12HttpItem,
        limits: RecurringAdmissionLimits,
    ) -> Result<RecurringOpds12ItemAdmission, RequestError<AcquisitionError>> {
        match self.active_call(PendingOpds12Command::Admit {
            lease: self.input.lease,
            input: Box::new(input),
            limits,
        })? {
            PendingOpds12Reply::Admitted(v) => Ok(*v),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Completes only when the native fixed window is drained or its original budget is consumed.
    /// `None` retains ownership and unused budget while other work frees queue capacity.
    /// # Errors
    /// Requires current grants, enabled intent, exact lease and consistent native companions.
    pub fn try_finish(
        &mut self,
    ) -> Result<Option<Opds12RunStoppedRecord>, RequestError<AcquisitionError>> {
        match self.active_call(PendingOpds12Command::Finish {
            lease: self.input.lease,
        })? {
            PendingOpds12Reply::Finished(v) => {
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
        match self.active_call(PendingOpds12Command::Renew {
            lease: self.input.lease,
            seconds,
        })? {
            PendingOpds12Reply::Renewed => Ok(()),
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
    /// Stops admission and records the original negative/cancelled outcome after accepted commands.
    /// # Errors
    /// A missing acknowledgement preserves uncertainty and requires native recovery.
    pub fn stop(&mut self) -> Result<Opds12RunStoppedRecord, RequestError<AcquisitionError>> {
        if !self.needs_stop {
            return Err(RequestError::Operation(AcquisitionError::StaleAttempt));
        }
        self.active = false;
        match self.call(PendingOpds12Command::Stopped(StoppedPendingOpds12(
            self.input,
        )))? {
            PendingOpds12Reply::Finished(Some(v)) => {
                self.needs_stop = false;
                Ok(v)
            }
            _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
        }
    }
}
impl Drop for PendingOpds12Run<'_> {
    fn drop(&mut self) {
        if self.needs_stop {
            self.active = false;
            self.needs_stop = false;
            let _ = self.call(PendingOpds12Command::Stopped(StoppedPendingOpds12(
                self.input,
            )));
        }
    }
}

/// Reconciles known undispatched work or explicitly recovered work of an ended store owner.
/// A current dispatched context cannot be retired by expiry or a caller's stopped assertion.
/// # Errors
/// Requires current scoped grants, exact original pending ownership and compatible recovery state.
pub fn reconcile_pending_opds12_run(
    owner: &StoreOwner,
    principal: PrincipalId,
    library: LibraryId,
    lease: PendingOpds12Lease,
    disposition: Opds12RunFailureDisposition,
) -> Result<Opds12RunStoppedRecord, RequestError<AcquisitionError>> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(RequestError::Operation(AcquisitionError::InvalidOpds12Run));
    }
    match owner.client().pending_opds12_blocking(
        principal,
        library,
        PendingOpds12Command::Reconcile { lease, disposition },
    )? {
        PendingOpds12Reply::Finished(Some(v)) => Ok(v),
        _ => Err(RequestError::Operation(AcquisitionError::Integrity)),
    }
}
