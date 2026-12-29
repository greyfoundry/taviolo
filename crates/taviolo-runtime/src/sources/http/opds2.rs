//! One original configured OPDS2 document on the existing joined HTTP worker.
use super::*;
use crate::{
    adapters::sources::opds::{OpdsError, parse_catalog},
    persistence::{
        acquisitions::{
            Opds2CatalogInput, Opds2RunClaimLimits, Opds2RunFailureDisposition, Opds2RunLease,
            Opds2RunObserved, Opds2RunStoppedRecord,
        },
        store::StoreOwner,
    },
};
use taviolo_core::security::{LibraryId, PrincipalId};
use zeroize::Zeroizing;

const MAX_NATIVE_CATALOG_BYTES: u64 = 4 * 1024 * 1024;
/// Trusted composition input supplies no address or caller HTTP-success flag.
#[derive(Clone, Copy, Debug)]
pub struct Opds2RunExecutionInput {
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub lease: Opds2RunLease,
    pub limits: Opds2RunClaimLimits,
    pub on_failure: Opds2RunFailureDisposition,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opds2RunFailure {
    Source(HttpError),
    Document(OpdsError),
    Authority,
    InvalidLimits,
    UnsupportedMaterial,
    NoLongerCurrent,
}
impl fmt::Display for Opds2RunFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(e) => e.fmt(f),
            Self::Document(e) => e.fmt(f),
            Self::Authority => {
                f.write_str("OPDS2 run authority outcome unavailable; inspect native state")
            }
            Self::InvalidLimits => f.write_str("invalid OPDS2 run execution limits"),
            Self::UnsupportedMaterial => {
                f.write_str("OPDS2 observation exceeds native material bounds")
            }
            Self::NoLongerCurrent => {
                f.write_str("OPDS2 observation no longer has current commit authority")
            }
        }
    }
}
impl std::error::Error for Opds2RunFailure {}
#[derive(Debug)]
pub struct Opds2RunExecutionError {
    pub failure: Opds2RunFailure,
    pub record: Option<Opds2RunStoppedRecord>,
}
impl fmt::Display for Opds2RunExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.failure.fmt(f)
    }
}
impl std::error::Error for Opds2RunExecutionError {}

pub(crate) struct StoppedOpds2Document {
    pub(crate) catalog: Opds2CatalogInput,
    pub(crate) http: HttpCompletion,
}
// Only this consumer constructs stopped evidence after a positive worker acknowledgement.
pub(crate) struct StoppedOpds2Run {
    input: Opds2RunExecutionInput,
    result: Result<StoppedOpds2Document, Opds2RunFailure>,
}
impl StoppedOpds2Run {
    pub(crate) fn input(&self) -> Opds2RunExecutionInput {
        self.input
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        Opds2RunExecutionInput,
        Result<StoppedOpds2Document, Opds2RunFailure>,
    ) {
        (self.input, self.result)
    }
}
/// Actual accepted response feedback; the constructor stays inside this consumer.
pub(crate) struct Opds2RunCooldownObservation {
    input: Opds2RunExecutionInput,
    host: SourceHost,
    hop: u8,
    status: u16,
    received_at: i64,
    delay: SourceCooldownDelay,
}
impl Opds2RunCooldownObservation {
    pub(crate) fn input(&self) -> Opds2RunExecutionInput {
        self.input
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        Opds2RunExecutionInput,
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
pub(super) struct Opds2Authorization {
    pub(super) client: StoreClient,
    pub(super) input: Opds2RunExecutionInput,
    pub(super) policy_pending: AtomicBool,
}
impl Opds2Authorization {
    pub(super) async fn check(&self) -> Result<(), HttpError> {
        self.client
            .renew_recurring_opds2_run(
                self.input.principal,
                self.input.library,
                true,
                self.input.lease,
                self.input.limits.lease_seconds,
            )
            .await
            .map_err(authorization::authority_error)?;
        self.client
            .current_opds2_run_claim(self.input)
            .await
            .map_err(authorization::authority_error)?;
        Ok(())
    }
    pub(super) async fn source_gate(&self, target: &Target) -> Result<(), HttpError> {
        let host = SourceHost::from_url(&target.url).map_err(|_| HttpError::InvalidSource)?;
        match self.client.opds2_run_source_gate(self.input, host).await {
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
            .record_opds2_run_cooldown(Opds2RunCooldownObservation {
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
    pub(crate) fn observe_opds2_stopped_for_test(
        &self,
        owner: &StoreOwner,
        input: Opds2RunExecutionInput,
    ) -> Result<StoppedOpds2Run, Opds2RunExecutionError> {
        self.observe_opds2_stopped(owner, input)
    }
    /// Observes one complete original configured OPDS2 document through the existing worker.
    /// Full byte custody alone makes no HTTP claim; a separate native receipt records this
    /// actual stopped read. Catalog navigation is not provider exhaustion or capture permission.
    /// # Errors
    /// Requires the exact current lease, original input, current grants and all pinned bounds.
    /// Unacknowledged networking or native policy outcomes retain uncertainty and capacity.
    pub fn observe_opds2_run(
        &self,
        owner: &StoreOwner,
        input: Opds2RunExecutionInput,
    ) -> Result<Opds2RunObserved, Opds2RunExecutionError> {
        if matches!(input.on_failure,Opds2RunFailureDisposition::RetryAt {not_before} if not_before<0)
        {
            return Err(Opds2RunExecutionError {
                failure: Opds2RunFailure::InvalidLimits,
                record: None,
            });
        }
        match owner.client().known_opds2_run_observation_blocking(input) {
            Ok(Some(original)) => return Ok(original),
            Ok(None) => {}
            Err(_) => {
                return Err(Opds2RunExecutionError {
                    failure: Opds2RunFailure::Authority,
                    record: None,
                });
            }
        }
        let proof = self.observe_opds2_stopped(owner, input)?;
        let failure = proof.result.as_ref().err().copied();
        match owner.client().record_opds2_run_stopped(proof) {
            Ok((Some(v), _)) => Ok(v),
            Ok((None, record)) => Err(Opds2RunExecutionError {
                failure: failure.unwrap_or(Opds2RunFailure::NoLongerCurrent),
                record: Some(record),
            }),
            Err(_) => Err(Opds2RunExecutionError {
                failure: Opds2RunFailure::Authority,
                record: None,
            }),
        }
    }
    fn observe_opds2_stopped(
        &self,
        owner: &StoreOwner,
        input: Opds2RunExecutionInput,
    ) -> Result<StoppedOpds2Run, Opds2RunExecutionError> {
        let unavailable = || Opds2RunExecutionError {
            failure: Opds2RunFailure::Authority,
            record: None,
        };
        if matches!(input.on_failure,Opds2RunFailureDisposition::RetryAt {not_before} if not_before<0)
        {
            return Err(Opds2RunExecutionError {
                failure: Opds2RunFailure::InvalidLimits,
                record: None,
            });
        }
        let client = owner.client();
        let dispatch = client
            .begin_opds2_run_blocking(input)
            .map_err(|_| unavailable())?;
        let reference = dispatch.claim.record.configuration.reference;
        let limits = dispatch.claim.configuration.configuration.limits;
        let max = u64::from(limits.max_bytes()).min(MAX_NATIVE_CATALOG_BYTES);
        let authorization = Authorization::Opds2(Opds2Authorization {
            client: client.clone(),
            input,
            policy_pending: AtomicBool::new(false),
        });
        let (result, stopped) = match self.read_in_checked(
            dispatch.claim.configuration.document,
            max,
            Some(authorization),
        ) {
            Err(failure) => (Err(Opds2RunFailure::Source(failure.error)), failure.stopped),
            Ok(mut read) => {
                let result = (|| {
                    let location = read
                        .take_response_location()
                        .ok_or(Opds2RunFailure::Source(HttpError::Protocol))?;
                    let mut bytes = Zeroizing::new(Vec::new());
                    while let Some(chunk) = read.next_chunk().map_err(Opds2RunFailure::Source)? {
                        if chunk.offset() != bytes.len() as u64
                            || bytes
                                .len()
                                .checked_add(chunk.bytes().len())
                                .is_none_or(|n| n as u64 > max)
                        {
                            return Err(Opds2RunFailure::Source(HttpError::TooLarge));
                        }
                        bytes.extend_from_slice(chunk.bytes());
                    }
                    let http = read
                        .result
                        .ok_or(Opds2RunFailure::Source(HttpError::Incomplete))?
                        .map_err(Opds2RunFailure::Source)?;
                    parse_catalog(&bytes, location.expose_secret(), limits)
                        .map_err(Opds2RunFailure::Document)?;
                    let catalog =
                        Opds2CatalogInput::new(reference, location, std::mem::take(&mut *bytes))
                            .map_err(|_| Opds2RunFailure::UnsupportedMaterial)?;
                    Ok(StoppedOpds2Document { catalog, http })
                })();
                let _ = read.stop_and_wait();
                let stopped = read.acknowledged;
                drop(read);
                (result, stopped)
            }
        };
        let failure = result.as_ref().err().copied();
        if !stopped || failure == Some(Opds2RunFailure::Source(HttpError::SourcePolicyUnavailable))
        {
            return Err(Opds2RunExecutionError {
                failure: failure.unwrap_or(Opds2RunFailure::Source(HttpError::Unavailable)),
                record: None,
            });
        }
        Ok(StoppedOpds2Run { input, result })
    }
}
