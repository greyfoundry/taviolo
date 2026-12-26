//! Pure rules for a job's bounded, fenced execution attempts.
//!
//! The runtime must authorize commands and persist transitions transactionally
//! before dispatch. These values neither authenticate callers nor prove that an
//! effect stopped. Job-specific results, assets and resource reservations have
//! separate owners; completion here is not a byte-verification receipt.

use std::fmt;
use std::num::{NonZeroU32, NonZeroU128};

/// Trusted internal attempt identity, not a credential or identifier generator.
///
/// Persistence/adapters must retain all three components. Changing an
/// incarnation fences observations; it does not stop old native/remote work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptKey {
    pub job: NonZeroU128,
    pub incarnation: NonZeroU128,
    pub generation: NonZeroU32,
}

/// Operation lifecycle, separate from provider phases and effect receipts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    Ready { not_before: i64 },
    Running,
    Cancelling,
    Reconciling { cancel_requested: bool },
    Completed,
    Cancelled,
    Failed,
}

/// Fixed-size policy state for a trusted persistence adapter to validate.
///
/// Numeric handles are internal inputs, not a wire or durable encoding. Reading
/// a snapshot does not grant dispatch authority or establish a new incarnation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobSnapshot {
    pub id: NonZeroU128,
    pub incarnation: NonZeroU128,
    pub attempts: u32,
    pub max_attempts: NonZeroU32,
    pub state: JobState,
}

/// Definitive outcome after relevant effects have stopped and been reconciled.
///
/// A process exit, elapsed lease or missing response alone is insufficient.
/// The caller must validate job-specific evidence, including any remote effects.
/// `RetrySafe` means repetition is known safe, not merely that a worker died.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoppedOutcome {
    Completed,
    Failed,
    Cancelled,
    RetrySafe { not_before: i64 },
}

/// Value-free transition failures. Rejected operations do not mutate the job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionError {
    InvalidTime,
    InvalidSnapshot,
    NotDue,
    NotRunnable,
    StaleAttempt,
    InvalidTransition,
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidTime => "invalid job time",
            Self::InvalidSnapshot => "inconsistent job state",
            Self::NotDue => "job is not due",
            Self::NotRunnable => "job is not runnable",
            Self::StaleAttempt => "job attempt is stale or inactive",
            Self::InvalidTransition => "job transition is not allowed",
        })
    }
}
impl std::error::Error for TransitionError {}

/// One validated job policy value; no clock, database, queue or native handles.
#[derive(Debug)]
pub struct Job {
    snapshot: JobSnapshot,
}

impl Job {
    /// Creates unattempted work. Times use the runtime's nonnegative time domain.
    ///
    /// # Errors
    /// Returns `InvalidTime` for a negative due time.
    pub fn new(
        id: NonZeroU128,
        incarnation: NonZeroU128,
        max_attempts: NonZeroU32,
        not_before: i64,
    ) -> Result<Self, TransitionError> {
        if not_before < 0 {
            return Err(TransitionError::InvalidTime);
        }
        Ok(Self {
            snapshot: JobSnapshot {
                id,
                incarnation,
                attempts: 0,
                max_attempts,
                state: JobState::Ready { not_before },
            },
        })
    }

    /// Validates recorded state without resetting its budget or active attempt.
    ///
    /// Rehydrating active/unknown work never makes it runnable. Startup recovery
    /// must persist reconciliation and obtain definitive outcome evidence.
    ///
    /// # Errors
    /// Rejects inconsistent state, consumed budget or due time.
    pub fn from_snapshot(snapshot: JobSnapshot) -> Result<Self, TransitionError> {
        let consistent = snapshot.attempts <= snapshot.max_attempts.get()
            && match snapshot.state {
                JobState::Ready { not_before } => {
                    not_before >= 0 && snapshot.attempts < snapshot.max_attempts.get()
                }
                JobState::Running
                | JobState::Cancelling
                | JobState::Reconciling { .. }
                | JobState::Completed
                | JobState::Failed => snapshot.attempts > 0,
                JobState::Cancelled => true,
            };
        if !consistent {
            return Err(TransitionError::InvalidSnapshot);
        }
        Ok(Self { snapshot })
    }

    #[must_use]
    pub fn snapshot(&self) -> JobSnapshot {
        self.snapshot
    }

    /// Observes the current active attempt, including cancellation/uncertainty.
    #[must_use]
    pub fn active_attempt(&self) -> Option<AttemptKey> {
        if !matches!(
            self.snapshot.state,
            JobState::Running | JobState::Cancelling | JobState::Reconciling { .. }
        ) {
            return None;
        }
        NonZeroU32::new(self.snapshot.attempts).map(|generation| AttemptKey {
            job: self.snapshot.id,
            incarnation: self.snapshot.incarnation,
            generation,
        })
    }

    /// Consumes one attempt only for due runnable work.
    ///
    /// The runtime must commit the updated snapshot before invoking effects.
    ///
    /// # Errors
    /// Rejects invalid time, an early claim or non-runnable work.
    pub fn claim(&mut self, now: i64) -> Result<AttemptKey, TransitionError> {
        if now < 0 {
            return Err(TransitionError::InvalidTime);
        }
        let JobState::Ready { not_before } = self.snapshot.state else {
            return Err(TransitionError::NotRunnable);
        };
        if now < not_before {
            return Err(TransitionError::NotDue);
        }
        let generation = self
            .snapshot
            .attempts
            .checked_add(1)
            .and_then(NonZeroU32::new)
            .filter(|value| value.get() <= self.snapshot.max_attempts.get())
            .ok_or(TransitionError::InvalidSnapshot)?;
        self.snapshot.attempts = generation.get();
        self.snapshot.state = JobState::Running;
        Ok(AttemptKey {
            job: self.snapshot.id,
            incarnation: self.snapshot.incarnation,
            generation,
        })
    }

    /// Records best-effort cancellation, returning whether state changed.
    ///
    /// Active work retains its attempt until a definitive stopped outcome.
    pub fn request_cancel(&mut self) -> bool {
        let state = match self.snapshot.state {
            JobState::Ready { .. } => JobState::Cancelled,
            JobState::Running => JobState::Cancelling,
            JobState::Reconciling {
                cancel_requested: false,
            } => JobState::Reconciling {
                cancel_requested: true,
            },
            _ => return false,
        };
        self.snapshot.state = state;
        true
    }

    /// Marks lost/uncertain outcome without requeueing or releasing authority.
    ///
    /// # Errors
    /// Rejects a foreign, replaced or inactive attempt.
    pub fn require_reconciliation(&mut self, attempt: AttemptKey) -> Result<(), TransitionError> {
        self.require_matching(attempt)?;
        self.snapshot.state = JobState::Reconciling {
            cancel_requested: self.cancel_requested(),
        };
        Ok(())
    }

    /// Resolves an exact active attempt from trusted, definitive stopped evidence.
    ///
    /// Definitive success wins a cancellation race. A safe retry respects both
    /// cancellation and the consumed budget. This does not release resources or
    /// validate asset/provider receipts; those are the runtime's responsibility.
    ///
    /// # Errors
    /// Rejects stale/duplicate outcomes, invalid retry time or unsolicited
    /// cancellation, leaving the prior state unchanged.
    pub fn record_stopped(
        &mut self,
        attempt: AttemptKey,
        outcome: StoppedOutcome,
    ) -> Result<(), TransitionError> {
        self.require_matching(attempt)?;
        let cancel_requested = self.cancel_requested();
        let state = match outcome {
            StoppedOutcome::Completed => JobState::Completed,
            StoppedOutcome::Failed => JobState::Failed,
            StoppedOutcome::Cancelled if cancel_requested => JobState::Cancelled,
            StoppedOutcome::Cancelled => return Err(TransitionError::InvalidTransition),
            StoppedOutcome::RetrySafe { not_before } => {
                if not_before < 0 {
                    return Err(TransitionError::InvalidTime);
                }
                if cancel_requested {
                    JobState::Cancelled
                } else if self.snapshot.attempts < self.snapshot.max_attempts.get() {
                    JobState::Ready { not_before }
                } else {
                    JobState::Failed
                }
            }
        };
        self.snapshot.state = state;
        Ok(())
    }

    fn require_matching(&self, attempt: AttemptKey) -> Result<(), TransitionError> {
        if self.active_attempt() != Some(attempt) {
            return Err(TransitionError::StaleAttempt);
        }
        Ok(())
    }

    fn cancel_requested(&self) -> bool {
        matches!(
            self.snapshot.state,
            JobState::Cancelling
                | JobState::Reconciling {
                    cancel_requested: true
                }
        )
    }
}
