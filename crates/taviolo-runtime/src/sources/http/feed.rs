//! One bounded configured document observation on the existing joined HTTP worker.
use super::*;
use crate::{
    adapters::sources::feeds::{
        FeedEntry, FeedError, FeedFormat, FeedIdentity, PublicationState, parse_feed,
    },
    persistence::{
        acquisitions::{
            DiscoveryEligibility, DiscoveryPageEnd, DiscoveryPageKey, FeedRunClaimLimits,
            FeedRunLease, FeedRunObserved, FeedRunStoppedRecord, RecurringPageInput,
            RecurringPageItemInput, RecurringSourcePageInput, SourceAdapterTag,
            SourceItemMaterialInput, SourcePublicationInput, SourceRepresentationInput,
        },
        store::StoreOwner,
    },
};
use taviolo_core::security::{LibraryId, PrincipalId};
use zeroize::Zeroizing;

/// Trusted native composition input. It supplies no address and grants no dispatch authority.
#[derive(Clone, Copy, Debug)]
pub struct FeedRunExecutionInput {
    pub principal: PrincipalId,
    pub library: LibraryId,
    pub lease: FeedRunLease,
    pub limits: FeedRunClaimLimits,
    pub on_failure: FeedRunFailureDisposition,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedRunFailureDisposition {
    Fail,
    RetryAt { not_before: i64 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedRunFailure {
    Source(HttpError),
    Document(FeedError),
    UnresolvedIdentity,
    Authority,
    InvalidLimits,
    UnsupportedMaterial,
    NoLongerCurrent,
}
impl fmt::Display for FeedRunFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(e) => e.fmt(f),
            Self::Document(e) => e.fmt(f),
            Self::UnresolvedIdentity => {
                f.write_str("feed observation requires an explicit source identity")
            }
            Self::Authority => {
                f.write_str("feed run authority outcome unavailable; inspect native state")
            }
            Self::InvalidLimits => f.write_str("invalid feed run execution limits"),
            Self::NoLongerCurrent => {
                f.write_str("feed observation no longer has current commit authority")
            }
            Self::UnsupportedMaterial => {
                f.write_str("feed observation exceeds supported native material bounds")
            }
        }
    }
}
impl std::error::Error for FeedRunFailure {}
/// A failure and any positively recorded stopped state. None requires native inspection.
#[derive(Debug)]
pub struct FeedRunExecutionError {
    pub failure: FeedRunFailure,
    pub record: Option<FeedRunStoppedRecord>,
}
impl fmt::Display for FeedRunExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.failure.fmt(f)
    }
}
impl std::error::Error for FeedRunExecutionError {}

/// Reconciles one exact lease for known undispatched or explicitly recovered prior-owner work.
/// An identical retry returns the original retirement receipt even after a later generation;
/// changed retry intent conflicts and cannot retire that later work.
/// Every dispatched consumer borrows its StoreOwner until networking stops. Reacquiring
/// the native root therefore fences ended consumers; a current dispatched owner is refused.
/// # Errors
/// Requires current scoped grants. Expiry alone never permits retiring live work.
pub fn reconcile_feed_run(
    owner: &StoreOwner,
    principal: PrincipalId,
    library: LibraryId,
    operator_permits: bool,
    lease: FeedRunLease,
    disposition: FeedRunFailureDisposition,
) -> Result<FeedRunStoppedRecord, RequestError<AcquisitionError>> {
    owner.client().reconcile_feed_run_blocking(
        principal,
        library,
        operator_permits,
        lease,
        disposition,
    )
}

// Only this owned consumer constructs stopped evidence, after positive request acknowledgement.
pub(crate) struct StoppedFeedDocument {
    pub(crate) page: RecurringSourcePageInput,
    pub(crate) http: HttpCompletion,
}
pub(crate) struct StoppedFeedRun {
    input: FeedRunExecutionInput,
    result: Result<StoppedFeedDocument, FeedRunFailure>,
}
impl StoppedFeedRun {
    pub(crate) fn input(&self) -> FeedRunExecutionInput {
        self.input
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        FeedRunExecutionInput,
        Result<StoppedFeedDocument, FeedRunFailure>,
    ) {
        (self.input, self.result)
    }
}
/// Actual accepted transport feedback; no public constructor or caller success flag.
pub(crate) struct FeedRunCooldownObservation {
    input: FeedRunExecutionInput,
    host: SourceHost,
    hop: u8,
    status: u16,
    received_at: i64,
    delay: SourceCooldownDelay,
}
impl FeedRunCooldownObservation {
    pub(crate) fn input(&self) -> FeedRunExecutionInput {
        self.input
    }
    pub(crate) fn into_parts(
        self,
    ) -> (
        FeedRunExecutionInput,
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
pub(super) struct FeedAuthorization {
    pub(super) client: StoreClient,
    pub(super) input: FeedRunExecutionInput,
    pub(super) policy_pending: AtomicBool,
}
impl FeedAuthorization {
    pub(super) async fn check(&self) -> Result<(), HttpError> {
        self.client
            .renew_recurring_feed_run(
                self.input.principal,
                self.input.library,
                true,
                self.input.lease,
                self.input.limits.lease_seconds,
            )
            .await
            .map_err(authorization::authority_error)?;
        // Actual bounds and original private input are rechecked before each new connection.
        Ok(())
    }
    pub(super) async fn source_gate(&self, target: &Target) -> Result<(), HttpError> {
        let host = SourceHost::from_url(&target.url).map_err(|_| HttpError::InvalidSource)?;
        match self
            .client
            .feed_run_source_gate(self.input, host)
            .await
            .map_err(authorization::authority_error)?
        {
            None => Ok(()),
            Some(delay) => Err(HttpError::SourceCooldown {
                not_before: delay.not_before(),
            }),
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
            .record_feed_run_cooldown(FeedRunCooldownObservation {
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
    /// Observes one complete bounded configured RSS/Atom document using the existing worker.
    /// The callback makes an explicit host eligibility decision for each original entry.
    /// A recorded continuation remains private navigation; completion is not provider exhaustion.
    /// # Errors
    /// Errors retain uncertainty unless an actual stopped receipt is recorded. Borrowing the store
    /// prevents acknowledged root release while this owned blocking call can still dispatch work.
    ///
    /// ```compile_fail
    /// use taviolo_runtime::{sources::http::{HttpSourceOwner,FeedRunExecutionInput},persistence::{store::StoreOwner,acquisitions::DiscoveryEligibility}};
    /// fn premature(owner:StoreOwner,source:&HttpSourceOwner,input:FeedRunExecutionInput) {
    ///     std::thread::scope(|scope| {
    ///         let work=scope.spawn(||source.observe_feed(&owner,input,|_|DiscoveryEligibility::Undetermined));
    ///         let _closing=owner.shutdown();
    ///         let _result=work.join();
    ///     });
    /// }
    /// ```
    pub fn observe_feed<F>(
        &self,
        owner: &StoreOwner,
        input: FeedRunExecutionInput,
        eligibility: F,
    ) -> Result<FeedRunObserved, FeedRunExecutionError>
    where
        F: FnMut(&FeedEntry) -> DiscoveryEligibility,
    {
        let proof = self.observe_feed_stopped(owner, input, eligibility)?;
        let failure = proof.result.as_ref().err().copied();
        match owner.client().record_feed_run_stopped(proof) {
            Ok((Some(observed), _)) => Ok(observed),
            Ok((None, record)) => Err(FeedRunExecutionError {
                failure: failure.unwrap_or(FeedRunFailure::NoLongerCurrent),
                record: Some(record),
            }),
            Err(_) => Err(FeedRunExecutionError {
                failure: FeedRunFailure::Authority,
                record: None,
            }),
        }
    }

    // Keep network stop and the sealed native handoff separate; neither is a public receipt.
    fn observe_feed_stopped<F>(
        &self,
        owner: &StoreOwner,
        input: FeedRunExecutionInput,
        mut eligibility: F,
    ) -> Result<StoppedFeedRun, FeedRunExecutionError>
    where
        F: FnMut(&FeedEntry) -> DiscoveryEligibility,
    {
        let unavailable = || FeedRunExecutionError {
            failure: FeedRunFailure::Authority,
            record: None,
        };
        if matches!(input.on_failure,FeedRunFailureDisposition::RetryAt{not_before} if not_before<0)
        {
            return Err(FeedRunExecutionError {
                failure: FeedRunFailure::InvalidLimits,
                record: None,
            });
        }
        let client = owner.client();
        let dispatch = client
            .begin_feed_run_blocking(input)
            .map_err(|_| unavailable())?;
        let cycle = dispatch.claim.record.trigger.cycle.id;
        let limits = dispatch.claim.configuration.configuration.limits;
        let authorization = Authorization::Feed(FeedAuthorization {
            client: client.clone(),
            input,
            policy_pending: AtomicBool::new(false),
        });
        let (result, stopped) = match self.read_in_checked(
            dispatch.claim.configuration.document,
            u64::from(limits.max_bytes()),
            Some(authorization),
        ) {
            Err(failure) => (Err(FeedRunFailure::Source(failure.error)), failure.stopped),
            Ok(mut read) => {
                let result = (|| {
                    let location = read
                        .take_response_location()
                        .ok_or(FeedRunFailure::Source(HttpError::Protocol))?;
                    let mut body = Zeroizing::new(Vec::new());
                    while let Some(chunk) = read.next_chunk().map_err(FeedRunFailure::Source)? {
                        if chunk.offset() != body.len() as u64
                            || body
                                .len()
                                .checked_add(chunk.bytes().len())
                                .is_none_or(|n| n > limits.max_bytes() as usize)
                        {
                            return Err(FeedRunFailure::Source(HttpError::TooLarge));
                        }
                        body.extend_from_slice(chunk.bytes());
                    }
                    let http = read
                        .result
                        .ok_or(FeedRunFailure::Source(HttpError::Incomplete))?
                        .map_err(FeedRunFailure::Source)?;
                    let feed = parse_feed(&body, location.expose_secret(), limits)
                        .map_err(FeedRunFailure::Document)?;
                    let tag = match feed.format() {
                        FeedFormat::Rss2 => "rss2/v1",
                        FeedFormat::Atom1 => "atom1/v1",
                    };
                    let (entries, continuation) = feed.into_parts();
                    let mut observations = Vec::with_capacity(entries.len());
                    let mut items = Vec::with_capacity(entries.len());
                    for entry in entries {
                        let identifier = match entry.identity() {
                            FeedIdentity::Explicit(v) => v.clone(),
                            _ => return Err(FeedRunFailure::UnresolvedIdentity),
                        };
                        let decision = eligibility(&entry);
                        let unix_seconds = match entry.publication().state() {
                            PublicationState::Known(t) => Some(t),
                            _ => None,
                        };
                        let raw = entry.publication().raw().map(str::to_owned);
                        observations.push(RecurringPageItemInput {
                            identifier,
                            eligibility: decision,
                            published_at: unix_seconds.filter(|t| *t >= 0),
                        });
                        let mut representations = Vec::new();
                        for value in entry.into_representations() {
                            let media_type = value.media_type().map(str::to_owned);
                            let declared_length = value.byte_length();
                            representations.push(SourceRepresentationInput {
                                source: value
                                    .into_address()
                                    .into_source_uri()
                                    .map_err(FeedRunFailure::Document)?,
                                media_type,
                                declared_length,
                            });
                        }
                        items.push(SourceItemMaterialInput {
                            publication: SourcePublicationInput { raw, unix_seconds },
                            representations,
                        });
                    }
                    let continuation = continuation
                        .map(|v| v.into_source_uri())
                        .transpose()
                        .map_err(FeedRunFailure::Document)?;
                    let page = RecurringSourcePageInput {
                        page: RecurringPageInput {
                            cycle,
                            key: DiscoveryPageKey::parse(&format!(
                                "feed-run-{}",
                                input.lease.attempt().run.get()
                            ))
                            .map_err(|_| FeedRunFailure::InvalidLimits)?,
                            expected_previous: 0,
                            observed_at: time::OffsetDateTime::now_utc().unix_timestamp(),
                            end: if continuation.is_some() {
                                DiscoveryPageEnd::More
                            } else {
                                DiscoveryPageEnd::Exhausted
                            },
                            items: observations,
                        },
                        adapter: SourceAdapterTag::parse(tag)
                            .map_err(|_| FeedRunFailure::InvalidLimits)?,
                        document: location,
                        continuation,
                        items,
                    };
                    crate::persistence::acquisitions::validate_recurring_source_page_input(&page)
                        .map_err(|_| FeedRunFailure::UnsupportedMaterial)?;
                    Ok(StoppedFeedDocument { page, http })
                })();
                let _ = read.stop_and_wait();
                let stopped = read.acknowledged;
                drop(read);
                (result, stopped)
            }
        };
        let failure = result.as_ref().err().copied();
        if !stopped || failure == Some(FeedRunFailure::Source(HttpError::SourcePolicyUnavailable)) {
            return Err(FeedRunExecutionError {
                failure: failure.unwrap_or(FeedRunFailure::Source(HttpError::Unavailable)),
                record: None,
            });
        }
        Ok(StoppedFeedRun { input, result })
    }

    #[cfg(test)]
    pub(crate) fn observe_feed_stopped_for_test<F>(
        &self,
        owner: &StoreOwner,
        input: FeedRunExecutionInput,
        eligibility: F,
    ) -> Result<StoppedFeedRun, FeedRunExecutionError>
    where
        F: FnMut(&FeedEntry) -> DiscoveryEligibility,
    {
        self.observe_feed_stopped(owner, input, eligibility)
    }
}
