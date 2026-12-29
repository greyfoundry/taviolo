//! Existing acquisition and configured feed subjects share one transport authority gate.
use super::*;
pub(super) struct AcquisitionAuthorization {
    pub(super) client: StoreClient,
    pub(super) lease: AcquisitionLease,
    pub(super) record: AcquisitionRecord,
    // Cancellation may abandon the reply, never turn unknown feedback into an
    // ordinary network failure that would let the coordinator keep dispatching.
    pub(super) policy_pending: AtomicBool,
}
impl AcquisitionAuthorization {
    pub(super) async fn source_gate(&self, target: &Target) -> Result<(), HttpError> {
        let host = SourceHost::from_url(&target.url).map_err(|_| HttpError::InvalidSource)?;
        match self.client.source_cooldown_gate(self.lease, host).await {
            Ok(None) => Ok(()),
            Ok(Some(delay)) => Err(HttpError::SourceCooldown {
                not_before: delay.not_before(),
            }),
            Err(RequestError::Operation(AcquisitionError::Denied)) => {
                Err(HttpError::PermissionDenied)
            }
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
        let host = SourceHost::from_url(&target.url).map_err(|_| HttpError::InvalidSource)?;
        self.policy_pending.store(true, Ordering::Release);
        let result = self
            .client
            .record_source_cooldown(SourceCooldownObservation {
                lease: self.lease,
                host,
                hop,
                status,
                received_at,
                delay,
            })
            .await
            .map(|_| ())
            .map_err(|_| HttpError::SourcePolicyUnavailable);
        if result.is_ok() {
            self.policy_pending.store(false, Ordering::Release);
        }
        result
    }
    pub(super) async fn check(&self) -> Result<(), HttpError> {
        let status = self
            .client
            .renew_acquisition_lease(
                self.lease,
                true,
                NonZeroU16::new(60).ok_or(HttpError::InvalidLimits)?,
            )
            .await
            .map_err(|error| match error {
                RequestError::Operation(AcquisitionError::Denied) => HttpError::PermissionDenied,
                RequestError::Operation(AcquisitionError::StaleAttempt) => HttpError::StaleAttempt,
                _ => HttpError::AuthorityUnavailable,
            })?;
        match status.record.snapshot.state {
            JobState::Running => Ok(()),
            JobState::Cancelling | JobState::Cancelled => Err(HttpError::Cancelled),
            _ => Err(HttpError::StaleAttempt),
        }
    }
}

pub(super) enum Authorization {
    Acquisition(AcquisitionAuthorization),
    Feed(feed::FeedAuthorization),
    Opds2(opds2::Opds2Authorization),
    Opds12(opds12::Opds12Authorization),
}
impl Authorization {
    pub(super) fn policy_pending(&self) -> bool {
        match self {
            Self::Acquisition(v) => v.policy_pending.load(Ordering::Acquire),
            Self::Feed(v) => v.policy_pending.load(Ordering::Acquire),
            Self::Opds2(v) => v.policy_pending.load(Ordering::Acquire),
            Self::Opds12(v) => v.policy_pending.load(Ordering::Acquire),
        }
    }
    pub(super) fn heartbeat(&self, phase: Duration) -> Duration {
        match self {
            Self::Acquisition(_) => Duration::from_secs(20).min(phase),
            Self::Opds2(v) => {
                Duration::from_millis(u64::from(v.input.limits.lease_seconds.get()) * 1000 / 3)
                    .min(Duration::from_secs(20))
                    .min(phase)
            }
            Self::Opds12(v) => {
                Duration::from_millis(u64::from(v.input.limits.lease_seconds.get()) * 1000 / 3)
                    .min(Duration::from_secs(20))
                    .min(phase)
            }
            Self::Feed(v) => {
                Duration::from_millis(u64::from(v.input.limits.lease_seconds.get()) * 1000 / 3)
                    .min(Duration::from_secs(20))
                    .min(phase)
            }
        }
    }
    pub(super) async fn validate(&self, target: &Target, max: u64) -> Result<(), HttpError> {
        match self {
            Self::Opds2(v) => {
                let current = v
                    .client
                    .current_opds2_run_claim(v.input)
                    .await
                    .map_err(authority_error)?;
                let original = Target::parse(current.configuration.document.expose_secret())?;
                if u64::from(current.configuration.configuration.limits.max_bytes())
                    .min(4 * 1024 * 1024)
                    != max
                    || original.url != target.url
                {
                    return Err(HttpError::ClaimMismatch);
                }
                Ok(())
            }
            Self::Opds12(v) => {
                let current = v
                    .client
                    .current_opds12_run_claim(v.input)
                    .await
                    .map_err(authority_error)?;
                let original = Target::parse(current.configuration.document.expose_secret())?;
                if u64::from(current.configuration.configuration.limits.bounds().bytes)
                    .min(4 * 1024 * 1024)
                    != max
                    || original.url != target.url
                {
                    return Err(HttpError::ClaimMismatch);
                }
                Ok(())
            }
            Self::Acquisition(v) => {
                let current = v
                    .client
                    .current_http_claim(v.lease)
                    .await
                    .map_err(authority_error)?;
                let original = Target::parse(current.source.expose_secret())?;
                if current.record != v.record
                    || current.record.max_bytes != max
                    || original.url != target.url
                {
                    return Err(HttpError::ClaimMismatch);
                }
                Ok(())
            }
            Self::Feed(v) => {
                let current = v
                    .client
                    .current_feed_run_claim(v.input)
                    .await
                    .map_err(authority_error)?;
                let original = Target::parse(current.configuration.document.expose_secret())?;
                if u64::from(current.configuration.configuration.limits.max_bytes()) != max
                    || original.url != target.url
                {
                    return Err(HttpError::ClaimMismatch);
                }
                Ok(())
            }
        }
    }
    pub(super) async fn check(&self) -> Result<(), HttpError> {
        match self {
            Self::Acquisition(v) => v.check().await,
            Self::Feed(v) => v.check().await,
            Self::Opds2(v) => v.check().await,
            Self::Opds12(v) => v.check().await,
        }
    }
    pub(super) async fn source_gate(&self, target: &Target) -> Result<(), HttpError> {
        match self {
            Self::Acquisition(v) => v.source_gate(target).await,
            Self::Feed(v) => v.source_gate(target).await,
            Self::Opds2(v) => v.source_gate(target).await,
            Self::Opds12(v) => v.source_gate(target).await,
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
        match self {
            Self::Opds2(v) => {
                v.observe_cooldown(target, hop, status, received_at, delay)
                    .await
            }
            Self::Opds12(v) => {
                v.observe_cooldown(target, hop, status, received_at, delay)
                    .await
            }
            Self::Acquisition(v) => {
                v.observe_cooldown(target, hop, status, received_at, delay)
                    .await
            }
            Self::Feed(v) => {
                v.observe_cooldown(target, hop, status, received_at, delay)
                    .await
            }
        }
    }
}
pub(super) fn authority_error(error: RequestError<AcquisitionError>) -> HttpError {
    match error {
        RequestError::Operation(
            AcquisitionError::Denied | AcquisitionError::RecurringInterestDisabled,
        ) => HttpError::PermissionDenied,
        RequestError::Operation(AcquisitionError::StaleAttempt) => HttpError::StaleAttempt,
        _ => HttpError::AuthorityUnavailable,
    }
}
