use super::*;
use crate::adapters::sources::opds::OpdsPublicationState;
pub(super) fn publication(value: OpdsPublicationState) -> Opds12PublicationStatus {
    match value {
        OpdsPublicationState::Missing => Opds12PublicationStatus::Missing,
        OpdsPublicationState::Unrecognized => Opds12PublicationStatus::Unrecognized,
        OpdsPublicationState::DateOnly(_) => Opds12PublicationStatus::DateOnly,
        OpdsPublicationState::Known(t) if t >= 0 => Opds12PublicationStatus::KnownNative,
        OpdsPublicationState::Known(_) => Opds12PublicationStatus::KnownOutsideNative,
    }
}
pub(super) fn stored(value: Opds12PublicationStatus) -> i64 {
    match value {
        Opds12PublicationStatus::Missing => 0,
        Opds12PublicationStatus::Unrecognized => 1,
        Opds12PublicationStatus::KnownNative => 2,
        Opds12PublicationStatus::KnownOutsideNative => 3,
        Opds12PublicationStatus::DateOnly => 4,
    }
}
pub(super) fn load(value: i64) -> Result<Opds12PublicationStatus, AcquisitionError> {
    match value {
        0 => Ok(Opds12PublicationStatus::Missing),
        1 => Ok(Opds12PublicationStatus::Unrecognized),
        2 => Ok(Opds12PublicationStatus::KnownNative),
        3 => Ok(Opds12PublicationStatus::KnownOutsideNative),
        4 => Ok(Opds12PublicationStatus::DateOnly),
        _ => Err(AcquisitionError::Integrity),
    }
}
pub(super) fn kind(value: Opds12EntryKind) -> i64 {
    match value {
        Opds12EntryKind::Acquisition => 0,
        Opds12EntryKind::Navigation => 1,
        Opds12EntryKind::Unclassified => 2,
    }
}
pub(super) fn load_kind(value: i64) -> Result<Opds12EntryKind, AcquisitionError> {
    match value {
        0 => Ok(Opds12EntryKind::Acquisition),
        1 => Ok(Opds12EntryKind::Navigation),
        2 => Ok(Opds12EntryKind::Unclassified),
        _ => Err(AcquisitionError::Integrity),
    }
}
