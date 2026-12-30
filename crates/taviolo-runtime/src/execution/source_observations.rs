//! Finite native composition of explicit plans, due pages, claims and joined reads.
//! The caller retains its runtime and both owners; no scheduler or worker is created.
mod feed;
mod opds12;
mod opds2;

use crate::{
    persistence::{
        acquisitions::{
            AcquisitionError, FeedRunDeferReason, FeedRunObserved, FeedRunReadyCursor,
            Opds2RunDeferReason, Opds2RunObserved, Opds2RunReadyCursor, Opds12RunDeferReason,
            Opds12RunObserved, Opds12RunReadyCursor, RecurringFeedRunId, RecurringFeedRunPlanned,
            RecurringOpds2RunId, RecurringOpds2RunPlanned, RecurringOpds12RunId,
            RecurringOpds12RunPlanned,
        },
        store::{RequestError, StoreClient, StoreOwner},
    },
    sources::http::{
        FeedRunExecutionError, HttpSourceOwner, Opds2RunExecutionError, Opds12RunExecutionError,
    },
};
use std::fmt;
use taviolo_core::security::{LibraryId, PrincipalId};
use tokio::runtime::Runtime;

/// Original typed outcomes, without exposing a resolved private claim input.
#[derive(Debug)]
pub enum ObservationEvent<R, O, D, E> {
    Observed {
        run: R,
        observation: O,
    },
    Deferred {
        run: R,
        reason: D,
    },
    ClaimFailed {
        run: R,
        error: RequestError<AcquisitionError>,
    },
    ExecutionFailed {
        run: R,
        error: E,
    },
}

/// This context has stopped admitting work. It does not certify physical closure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationHalt {
    ClaimFailed,
    ExecutionFailed,
    SourceUnavailable,
}

/// At most one requested live page. A halted partial page has no continuation;
/// inspect/reconcile before restarting rather than skipping unattempted rows.
#[derive(Debug)]
pub struct ObservationPage<C, E> {
    pub events: Vec<E>,
    pub next: Option<C>,
    pub halted: Option<ObservationHalt>,
}

pub type FeedObservationEvent = ObservationEvent<
    RecurringFeedRunId,
    FeedRunObserved,
    FeedRunDeferReason,
    FeedRunExecutionError,
>;
pub type FeedObservationPage = ObservationPage<FeedRunReadyCursor, FeedObservationEvent>;
pub type Opds2ObservationEvent = ObservationEvent<
    RecurringOpds2RunId,
    Opds2RunObserved,
    Opds2RunDeferReason,
    Opds2RunExecutionError,
>;
pub type Opds2ObservationPage = ObservationPage<Opds2RunReadyCursor, Opds2ObservationEvent>;
pub type Opds12ObservationEvent = ObservationEvent<
    RecurringOpds12RunId,
    Opds12RunObserved,
    Opds12RunDeferReason,
    Opds12RunExecutionError,
>;
pub type Opds12ObservationPage = ObservationPage<Opds12RunReadyCursor, Opds12ObservationEvent>;

/// Distinguishes a new exact-run attempt from recovery of an already complete receipt.
#[derive(Debug)]
pub enum PlannedObservationOutcome<E, O> {
    Attempted(E),
    Replayed(O),
}

/// Original feed attempt or completed receipt, selected by an existing run handle.
pub type OriginalFeedObservation = PlannedObservationOutcome<FeedObservationEvent, FeedRunObserved>;
/// Original OPDS2 attempt or completed receipt, selected by an existing run handle.
pub type OriginalOpds2Observation =
    PlannedObservationOutcome<Opds2ObservationEvent, Opds2RunObserved>;
/// Original OPDS 1.2 attempt or completed receipt, selected by an existing run handle.
pub type OriginalOpds12Observation =
    PlannedObservationOutcome<Opds12ObservationEvent, Opds12RunObserved>;

/// Retains an acknowledged original plan even when the later observation cannot proceed.
/// Planning and HTTP observation are separate existing effects, never one atomic transaction.
#[derive(Debug)]
pub struct PlannedObservation<P, E, O> {
    pub plan: P,
    pub outcome: Result<PlannedObservationOutcome<E, O>, SourceObservationError>,
}

pub type PlannedFeedObservation =
    PlannedObservation<RecurringFeedRunPlanned, FeedObservationEvent, FeedRunObserved>;
pub type PlannedOpds2Observation =
    PlannedObservation<RecurringOpds2RunPlanned, Opds2ObservationEvent, Opds2RunObserved>;
pub type PlannedOpds12Observation =
    PlannedObservation<RecurringOpds12RunPlanned, Opds12ObservationEvent, Opds12RunObserved>;

/// Fixed startup/pre-admission errors. Acknowledged plans and attempted effects remain
/// in their typed results; a missing acknowledgement still requires reconciliation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceObservationError {
    InvalidContext,
    SourceUnavailable,
    Halted,
    InvalidMode,
    InvalidFailureDisposition,
    Request(RequestError<AcquisitionError>),
}
impl fmt::Display for SourceObservationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidContext => {
                f.write_str("source observation requires an owned blocking context")
            }
            Self::SourceUnavailable => f.write_str("source observation worker is unavailable"),
            Self::Halted => f.write_str("source observation admission has stopped"),
            Self::InvalidMode => f.write_str("source observation requires observe mode"),
            Self::InvalidFailureDisposition => {
                f.write_str("source observation retry time is invalid")
            }
            Self::Request(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for SourceObservationError {}

/// Reuses the caller's one runtime, acquisition owner and joined HTTP worker.
/// Methods are synchronous and exclusive. Feed eligibility stays explicit caller
/// policy. Explicit anchored planning uses existing SDK rules; no method admits media.
///
/// Failed claims/reads and unwind stop this instance conservatively. Stopping it
/// is not cancellation, a positive stop receipt or permission to release capacity.
/// Use the original typed outcome and existing recovery APIs. In-flight network
/// cancellation and actual shutdown remain with the borrowed source/store owners.
///
/// The store cannot be consumed before the context's last use:
/// ```compile_fail
/// use taviolo_runtime::{execution::source_observations::SourceObservationContext,
///     persistence::store::StoreOwner, sources::http::HttpSourceOwner};
/// use taviolo_core::security::{PrincipalId, LibraryId};
/// fn premature(store: StoreOwner, source: &HttpSourceOwner, runtime: &tokio::runtime::Runtime,
///              principal: PrincipalId, library: LibraryId) {
///     let mut context = SourceObservationContext::new(&store, source, runtime, principal, library, true).unwrap();
///     drop(store.shutdown());
///     context.stop();
/// }
/// ```
/// The joined source owner also remains borrowed:
/// ```compile_fail
/// use taviolo_runtime::{execution::source_observations::SourceObservationContext,
///     persistence::store::StoreOwner, sources::http::HttpSourceOwner};
/// use taviolo_core::security::{PrincipalId, LibraryId};
/// fn premature(store: &StoreOwner, source: HttpSourceOwner, runtime: &tokio::runtime::Runtime,
///              principal: PrincipalId, library: LibraryId) {
///     let mut context = SourceObservationContext::new(store, &source, runtime, principal, library, true).unwrap();
///     source.shutdown().unwrap();
///     context.stop();
/// }
/// ```
/// The caller's reusable runtime cannot be dropped early:
/// ```compile_fail
/// use taviolo_runtime::{execution::source_observations::SourceObservationContext,
///     persistence::store::StoreOwner, sources::http::HttpSourceOwner};
/// use taviolo_core::security::{PrincipalId, LibraryId};
/// fn premature(store: &StoreOwner, source: &HttpSourceOwner, runtime: tokio::runtime::Runtime,
///              principal: PrincipalId, library: LibraryId) {
///     let mut context = SourceObservationContext::new(store, source, &runtime, principal, library, true).unwrap();
///     drop(runtime);
///     context.stop();
/// }
/// ```
pub struct SourceObservationContext<'a> {
    owner: &'a StoreOwner,
    source: &'a HttpSourceOwner,
    runtime: &'a Runtime,
    client: StoreClient,
    principal: PrincipalId,
    library: LibraryId,
    operator_permits: bool,
    halted: bool,
}
impl fmt::Debug for SourceObservationContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceObservationContext")
            .field("halted", &self.halted)
            .finish_non_exhaustive()
    }
}
impl<'a> SourceObservationContext<'a> {
    /// Borrows existing capabilities without opening state or starting a worker.
    /// # Errors
    /// Requires an owned blocking context and an accepting live HTTP worker.
    pub fn new(
        owner: &'a StoreOwner,
        source: &'a HttpSourceOwner,
        runtime: &'a Runtime,
        principal: PrincipalId,
        library: LibraryId,
        operator_permits: bool,
    ) -> Result<Self, SourceObservationError> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(SourceObservationError::InvalidContext);
        }
        let health = source.health();
        if !health.accepting || !health.worker_running {
            return Err(SourceObservationError::SourceUnavailable);
        }
        Ok(Self {
            owner,
            source,
            runtime,
            client: owner.client(),
            principal,
            library,
            operator_permits,
            halted: false,
        })
    }
    /// Stops admission between synchronous calls. Durable jobs and owners remain.
    pub fn stop(&mut self) {
        self.halted = true;
    }
    #[must_use]
    pub fn is_halted(&self) -> bool {
        self.halted
    }
    fn ensure_ready(&mut self) -> Result<(), SourceObservationError> {
        if self.halted {
            return Err(SourceObservationError::Halted);
        }
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(SourceObservationError::InvalidContext);
        }
        if !self.source_available() {
            self.halted = true;
            return Err(SourceObservationError::SourceUnavailable);
        }
        Ok(())
    }
    fn source_available(&self) -> bool {
        let health = self.source.health();
        health.accepting && health.worker_running
    }
}
