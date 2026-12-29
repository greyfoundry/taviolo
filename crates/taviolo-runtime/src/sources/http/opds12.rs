//! One original configured OPDS 1.2 document on the existing joined HTTP worker.
use super::*;
use crate::{
    adapters::sources::opds::{Opds12Error, parse_opds12},
    persistence::{
        acquisitions::{
            Opds12DocumentInput, Opds12RunClaimLimits, Opds12RunFailureDisposition, Opds12RunLease,
            Opds12RunObserved, Opds12RunStoppedRecord,
        },
        store::StoreOwner,
    },
};
use taviolo_core::security::{LibraryId, PrincipalId};
use zeroize::Zeroizing;

const MAX_NATIVE_DOCUMENT_BYTES: u64 = 4 * 1024 * 1024;
/// Trusted composition input supplies no address or caller HTTP-success flag.
#[derive(Clone, Copy, Debug)]
pub struct Opds12RunExecutionInput {
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub lease: Opds12RunLease,
    pub limits: Opds12RunClaimLimits,
    pub on_failure: Opds12RunFailureDisposition,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds12RunFailure {
    Source(HttpError),
    Document(Opds12Error),
    Authority,
    InvalidLimits,
    UnsupportedMaterial,
    NoLongerCurrent,
}
impl fmt::Display for Opds12RunFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(e) => e.fmt(f),
            Self::Document(e) => e.fmt(f),
            Self::Authority => {
                f.write_str("OPDS 1.2 run authority outcome unavailable; inspect native state")
            }
            Self::InvalidLimits => f.write_str("invalid OPDS 1.2 run execution limits"),
            Self::UnsupportedMaterial => {
                f.write_str("OPDS 1.2 observation exceeds native material bounds")
            }
            Self::NoLongerCurrent => {
                f.write_str("OPDS 1.2 observation no longer has current commit authority")
            }
        }
    }
}
impl std::error::Error for Opds12RunFailure {}
#[derive(Debug)]
pub struct Opds12RunExecutionError {
    pub failure: Opds12RunFailure,
    pub record: Option<Opds12RunStoppedRecord>,
}
impl fmt::Display for Opds12RunExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.failure.fmt(f)
    }
}
impl std::error::Error for Opds12RunExecutionError {}

pub(crate) struct StoppedOpds12Document {
    pub(crate) document: Opds12DocumentInput,
    pub(crate) http: HttpCompletion,
}
// Only this consumer constructs stopped evidence after a positive worker acknowledgement.
pub(crate) struct StoppedOpds12Run {
    input: Opds12RunExecutionInput,
    result: Result<StoppedOpds12Document, Opds12RunFailure>,
}
impl StoppedOpds12Run {
    pub(crate) fn input(&self) -> Opds12RunExecutionInput {
        self.input
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        Opds12RunExecutionInput,
        Result<StoppedOpds12Document, Opds12RunFailure>,
    ) {
        (self.input, self.result)
    }
}
/// Actual accepted response feedback; the constructor stays inside this consumer.
pub(crate) struct Opds12RunCooldownObservation {
    input: Opds12RunExecutionInput,
    host: SourceHost,
    hop: u8,
    status: u16,
    received_at: i64,
    delay: SourceCooldownDelay,
}
impl Opds12RunCooldownObservation {
    pub(crate) fn input(&self) -> Opds12RunExecutionInput {
        self.input
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        Opds12RunExecutionInput,
        SourceHost,
        u8,
        u16,
        i64,
        SourceCooldownDelay,
    ) {
        (
            self.input,
            self.host,
            self.hop,
            self.status,
            self.received_at,
            self.delay,
        )
    }
}
pub(super) struct Opds12Authorization {
    pub(super) client: StoreClient,
    pub(super) input: Opds12RunExecutionInput,
    pub(super) policy_pending: AtomicBool,
}
impl Opds12Authorization {
    pub(super) async fn check(&self) -> Result<(), HttpError> {
        self.client
            .renew_recurring_opds12_run(
                self.input.principal,
                self.input.library,
                true,
                self.input.lease,
                self.input.limits.lease_seconds,
            )
            .await
            .map_err(authorization::authority_error)?;
        self.client
            .current_opds12_run_claim(self.input)
            .await
            .map_err(authorization::authority_error)?;
        Ok(())
    }
    pub(super) async fn source_gate(&self, target: &Target) -> Result<(), HttpError> {
        let host = SourceHost::from_url(&target.url).map_err(|_| HttpError::InvalidSource)?;
        match self.client.opds12_run_source_gate(self.input, host).await {
            Ok(None) => Ok(()),
            Ok(Some(v)) => Err(HttpError::SourceCooldown {
                not_before: v.not_before(),
            }),
            Err(RequestError::Operation(
                AcquisitionError::Denied | AcquisitionError::RecurringInterestDisabled,
            )) => Err(HttpError::PermissionDenied),
            Err(RequestError::Operation(AcquisitionError::StaleAttempt)) => {
                Err(HttpError::StaleAttempt)
            }
            Err(_) => Err(HttpError::SourcePolicyUnavailable),
        }
    }
    pub(super) async fn observe_cooldown(
        &self,
        target: &Target,
        hop: u8,
        status: u16,
        received_at: i64,
        delay: SourceCooldownDelay,
    ) -> Result<(), HttpError> {
        self.policy_pending.store(true, Ordering::Release);
        self.client
            .record_opds12_run_cooldown(Opds12RunCooldownObservation {
                input: self.input,
                host: SourceHost::from_url(&target.url).map_err(|_| HttpError::InvalidSource)?,
                hop,
                status,
                received_at,
                delay,
            })
            .await
            .map_err(|_| HttpError::SourcePolicyUnavailable)?;
        self.policy_pending.store(false, Ordering::Release);
        Ok(())
    }
}
impl HttpSourceOwner {
    #[cfg(test)]
    pub(crate) fn observe_opds12_stopped_for_test(
        &self,
        owner: &StoreOwner,
        input: Opds12RunExecutionInput,
    ) -> Result<StoppedOpds12Run, Opds12RunExecutionError> {
        self.observe_opds12_stopped(owner, input)
    }
    /// Observes one complete original configured OPDS 1.2 document through the existing worker.
    /// Full byte custody alone makes no HTTP claim; a separate native receipt records this
    /// actual stopped read. Catalog navigation is not provider exhaustion or capture permission.
    /// # Errors
    /// Requires the exact current lease, original input, current grants and all pinned bounds.
    /// Unacknowledged networking or native policy outcomes retain uncertainty and capacity.
    pub fn observe_opds12_run(
        &self,
        owner: &StoreOwner,
        input: Opds12RunExecutionInput,
    ) -> Result<Opds12RunObserved, Opds12RunExecutionError> {
        if matches!(input.on_failure,Opds12RunFailureDisposition::RetryAt {not_before} if not_before<0)
        {
            return Err(Opds12RunExecutionError {
                failure: Opds12RunFailure::InvalidLimits,
                record: None,
            });
        }
        match owner.client().known_opds12_run_observation_blocking(input) {
            Ok(Some(original)) => return Ok(original),
            Ok(None) => {}
            Err(_) => {
                return Err(Opds12RunExecutionError {
                    failure: Opds12RunFailure::Authority,
                    record: None,
                });
            }
        }
        let proof = self.observe_opds12_stopped(owner, input)?;
        let failure = proof.result.as_ref().err().copied();
        match owner.client().record_opds12_run_stopped(proof) {
            Ok((Some(v), _)) => Ok(v),
            Ok((None, record)) => Err(Opds12RunExecutionError {
                failure: failure.unwrap_or(Opds12RunFailure::NoLongerCurrent),
                record: Some(record),
            }),
            Err(_) => Err(Opds12RunExecutionError {
                failure: Opds12RunFailure::Authority,
                record: None,
            }),
        }
    }
    fn observe_opds12_stopped(
        &self,
        owner: &StoreOwner,
        input: Opds12RunExecutionInput,
    ) -> Result<StoppedOpds12Run, Opds12RunExecutionError> {
        let unavailable = || Opds12RunExecutionError {
            failure: Opds12RunFailure::Authority,
            record: None,
        };
        if matches!(input.on_failure,Opds12RunFailureDisposition::RetryAt {not_before} if not_before<0)
        {
            return Err(Opds12RunExecutionError {
                failure: Opds12RunFailure::InvalidLimits,
                record: None,
            });
        }
        let client = owner.client();
        let dispatch = client
            .begin_opds12_run_blocking(input)
            .map_err(|_| unavailable())?;
        let reference = dispatch.claim.record.configuration.reference;
        let limits = dispatch.claim.configuration.configuration.limits;
        let max = u64::from(limits.bounds().bytes).min(MAX_NATIVE_DOCUMENT_BYTES);
        let authorization = Authorization::Opds12(Opds12Authorization {
            client: client.clone(),
            input,
            policy_pending: AtomicBool::new(false),
        });
        let (result, stopped) = match self.read_in_checked(
            dispatch.claim.configuration.document,
            max,
            Some(authorization),
        ) {
            Err(failure) => (
                Err(Opds12RunFailure::Source(failure.error)),
                failure.stopped,
            ),
            Ok(mut read) => {
                let result = (|| {
                    let location = read
                        .take_response_location()
                        .ok_or(Opds12RunFailure::Source(HttpError::Protocol))?;
                    let mut bytes = Zeroizing::new(Vec::new());
                    while let Some(chunk) = read.next_chunk().map_err(Opds12RunFailure::Source)? {
                        if chunk.offset() != bytes.len() as u64
                            || bytes
                                .len()
                                .checked_add(chunk.bytes().len())
                                .is_none_or(|n| n as u64 > max)
                        {
                            return Err(Opds12RunFailure::Source(HttpError::TooLarge));
                        }
                        bytes.extend_from_slice(chunk.bytes());
                    }
                    let http = read
                        .result
                        .ok_or(Opds12RunFailure::Source(HttpError::Incomplete))?
                        .map_err(Opds12RunFailure::Source)?;
                    parse_opds12(&bytes, location.expose_secret(), limits)
                        .map_err(Opds12RunFailure::Document)?;
                    let document =
                        Opds12DocumentInput::new(reference, location, std::mem::take(&mut *bytes))
                            .map_err(|_| Opds12RunFailure::UnsupportedMaterial)?;
                    Ok(StoppedOpds12Document { document, http })
                })();
                let _ = read.stop_and_wait();
                let stopped = read.acknowledged;
                drop(read);
                (result, stopped)
            }
        };
        let failure = result.as_ref().err().copied();
        if !stopped || failure == Some(Opds12RunFailure::Source(HttpError::SourcePolicyUnavailable))
        {
            return Err(Opds12RunExecutionError {
                failure: failure.unwrap_or(Opds12RunFailure::Source(HttpError::Unavailable)),
                record: None,
            });
        }
        Ok(StoppedOpds12Run { input, result })
    }
}
