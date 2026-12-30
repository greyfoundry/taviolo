use super::*;
/// Original XML observation and retained-window admission are distinct native modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12RunMode {
    Observe,
    PendingDrain,
}
impl Opds12RunMode {
    pub(super) fn stored(self) -> i64 {
        match self {
            Self::Observe => 0,
            Self::PendingDrain => 1,
        }
    }
    pub(super) fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            0 => Ok(Self::Observe),
            1 => Ok(Self::PendingDrain),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}
/// Actual compiled adapter contract selected for a run, separate from desired input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12RunAdapter {
    Opds12V1,
}
impl Opds12RunAdapter {
    pub(super) fn stored(self) -> i64 {
        match self {
            Self::Opds12V1 => 1,
        }
    }
    pub(super) fn load(value: i64) -> Result<Self, AcquisitionError> {
        match value {
            1 => Ok(Self::Opds12V1),
            _ => Err(AcquisitionError::Integrity),
        }
    }
}
/// Distinct installation-local handle; neither an acquisition ID nor a remote permit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds12RunId(pub(super) i64);
impl RecurringOpds12RunId {
    /// # Errors
    /// Rejects zero and values outside the native signed handle domain.
    pub fn from_u64(value: u64) -> Result<Self, AcquisitionError> {
        i64::try_from(value)
            .ok()
            .filter(|v| *v > 0)
            .map(Self)
            .ok_or(AcquisitionError::InvalidOpds12Run)
    }
    #[must_use]
    pub fn get(self) -> u64 {
        self.0 as u64
    }
}
/// One stable interest owns one schedule identity. Revisions retain anchored history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds12ScheduleBinding {
    pub interest: RecurringInterestId,
    pub schedule: IntervalScheduleId,
    pub source: DiscoverySourceId,
    pub recorded_at: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds12ScheduleBound {
    pub binding: RecurringOpds12ScheduleBinding,
    pub replayed: bool,
}
/// Complete requested adoption for one exact anchored trigger. No URI is supplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecurringOpds12RunInput {
    pub schedule: IntervalScheduleRef,
    pub previous: Option<IntervalSchedulePosition>,
    pub observed_at: i64,
    pub interest_revision: u64,
    pub configuration: Opds12SourceConfigurationRef,
    pub alias: Option<DiscoverySourceAliasRef>,
    pub context: RecurringInterestContext,
    pub adapter: Opds12RunAdapter,
    pub max_attempts: NonZeroU32,
}
/// Original plan and current native lifecycle metadata, never source completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringOpds12RunRecord {
    pub mode: Opds12RunMode,
    pub id: RecurringOpds12RunId,
    pub trigger: IntervalCycleReceipt,
    pub policy: RecurringCyclePolicySnapshot,
    pub configuration: Opds12SourceConfigurationRecord,
    pub adapter: Opds12RunAdapter,
    pub max_attempts: NonZeroU32,
    pub attempts: u32,
    pub state: JobState,
    pub recorded_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringOpds12RunPlanned {
    pub record: RecurringOpds12RunRecord,
    pub replayed: bool,
}

/// Explicit native retirement policy; this does not authorize HTTP dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12RunFailureDisposition {
    Fail,
    RetryAt { not_before: i64 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opds12RunStoppedRecord {
    pub id: RecurringOpds12RunId,
    pub attempts: u32,
    pub max_attempts: NonZeroU32,
    pub state: JobState,
}
