//! Pure discovery-cycle budgets and anchored interval/calendar planning.
//!
//! This is no scheduler, deduplication registry, grant or durable receipt store.
//! A trusted adapter must bind each logical item to its original committed
//! receipt and job, and persist the transition atomically before dispatch.

use std::{
    fmt,
    num::{NonZeroU32, NonZeroU128},
};

pub mod calendars;
pub mod intervals;

/// Fixed-size recorded policy state, not a stable wire or database encoding.
/// The adapter owns globally distinct cycle identities and immutable limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CycleBudgetSnapshot {
    pub cycle: NonZeroU128,
    pub limit: NonZeroU32,
    pub admitted: u32,
    pub closed: bool,
}

/// Internal charge identity, not permission, job completion or item identity.
/// Replay requires the adapter's exact original item/input binding as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CycleAdmissionReceipt {
    pub cycle: NonZeroU128,
    pub ordinal: NonZeroU32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CycleBudgetError {
    InvalidSnapshot,
    Exhausted,
    Closed,
    StaleReceipt,
}
impl fmt::Display for CycleBudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidSnapshot => "inconsistent discovery cycle budget",
            Self::Exhausted => "discovery cycle item budget exhausted",
            Self::Closed => "discovery cycle is closed",
            Self::StaleReceipt => "discovery cycle receipt is inconsistent",
        })
    }
}
impl std::error::Error for CycleBudgetError {}

/// One validated policy value. No IO, timers, item set or executable effects.
/// It never refunds a charge for retries, cancellation or an unknown outcome.
#[derive(Debug)]
pub struct CycleBudget {
    snapshot: CycleBudgetSnapshot,
}
impl CycleBudget {
    /// Opens a new cycle; never use this to restore an existing cycle.
    /// The trusted adapter must establish a distinct, scoped durable identity.
    #[must_use]
    pub fn new(cycle: NonZeroU128, limit: NonZeroU32) -> Self {
        Self {
            snapshot: CycleBudgetSnapshot {
                cycle,
                limit,
                admitted: 0,
                closed: false,
            },
        }
    }

    /// Restores the recorded charge count and closure without resetting either.
    ///
    /// # Errors
    /// Rejects consumed counts above the frozen limit, without clamping.
    pub fn from_snapshot(snapshot: CycleBudgetSnapshot) -> Result<Self, CycleBudgetError> {
        if snapshot.admitted > snapshot.limit.get() {
            return Err(CycleBudgetError::InvalidSnapshot);
        }
        Ok(Self { snapshot })
    }

    #[must_use]
    pub fn snapshot(&self) -> CycleBudgetSnapshot {
        self.snapshot
    }

    /// Charges one distinct, newly admitted logical item, not each member,
    /// representation, transfer attempt or re-observation of the same item.
    /// The adapter must establish newness and commit item/job/count together.
    ///
    /// # Errors
    /// Closed or exhausted cycles reject without changing their snapshot.
    pub fn admit_new(&mut self) -> Result<CycleAdmissionReceipt, CycleBudgetError> {
        if self.snapshot.closed {
            return Err(CycleBudgetError::Closed);
        }
        if self.snapshot.admitted == self.snapshot.limit.get() {
            return Err(CycleBudgetError::Exhausted);
        }
        // Validated admitted < limit <= u32::MAX, so the successor exists.
        self.snapshot.admitted += 1;
        Ok(CycleAdmissionReceipt {
            cycle: self.snapshot.cycle,
            ordinal: NonZeroU32::new(self.snapshot.admitted).expect("positive admitted count"),
        })
    }

    /// Validates recorded charge membership without consuming another slot.
    /// Exhaustion/closure cannot prevent recovery of an original receipt.
    /// This checks cycle/count only; the adapter must match exact item/input
    /// and current authorization. Fabricated metadata grants no authority.
    ///
    /// # Errors
    /// Rejects a foreign cycle or an ordinal not yet charged in recorded state.
    pub fn replay(
        &self,
        receipt: CycleAdmissionReceipt,
    ) -> Result<CycleAdmissionReceipt, CycleBudgetError> {
        if receipt.cycle != self.snapshot.cycle || receipt.ordinal.get() > self.snapshot.admitted {
            return Err(CycleBudgetError::StaleReceipt);
        }
        Ok(receipt)
    }

    /// Closes new admissions idempotently, without refunds or effect claims.
    /// Closure alone proves neither complete discovery nor stopped execution.
    pub fn close(&mut self) {
        self.snapshot.closed = true;
    }
}
