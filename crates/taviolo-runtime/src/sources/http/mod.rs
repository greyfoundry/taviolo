//! Owned blocking reads over a bounded shared asynchronous HTTP worker.
//!
//! Use these methods from an owned blocking context. Network configuration is
//! trusted host policy, not a remotely supplied permission or authentication.

#[cfg(test)]
mod cooldown_tests;
mod policy;
mod transport;
mod trust;
pub use policy::{NetworkPolicy, PinnedOrigin};
pub use trust::HttpTrust;

use crate::content::{ContentError, LocalContent, StoredAsset};
use crate::persistence::acquisitions::{
    AcquisitionClaim, AcquisitionError, AcquisitionLease, AcquisitionRecord, SourceCooldownDelay,
    SourceHost, SourceUri,
};
use crate::persistence::store::{RequestError, StoreClient};
use futures_util::{StreamExt, stream::FuturesUnordered};
use policy::Target;
use std::{
    fmt,
    net::SocketAddr,
    num::{NonZeroU16, NonZeroU64},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc as sync,
    },
    thread::JoinHandle,
    time::Duration,
};
use taviolo_core::jobs::JobState;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch};

/// Phase whose finite deadline expired. Native filesystem deadlines are separate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpPhase {
    Dns,
    Connect,
    Tls,
    Headers,
    Body,
    Total,
}
/// Fixed diagnostics without URLs, response bodies, headers or underlying sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpError {
    SourcePolicyUnavailable,
    SourceCooldown {
        not_before: Option<i64>,
    },
    RedirectDeferred {
        not_before: Option<i64>,
    },
    InvalidLimits,
    InvalidPolicy,
    InvalidSource,
    InvalidTrust,
    Unavailable,
    Busy,
    Cancelled,
    DnsUnavailable,
    Resolve,
    PolicyDenied,
    TooManyAddresses,
    Connect,
    Tls,
    Protocol,
    TooLarge,
    Redirect,
    Encoding,
    Incomplete,
    WorkerFailed,
    PermissionDenied,
    StaleAttempt,
    AuthorityUnavailable,
    ClaimMismatch,
    Timeout(HttpPhase),
    HttpStatus {
        status: u16,
        retry_after: Option<u32>,
    },
}
impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::SourcePolicyUnavailable => {
                "HTTP source policy outcome unavailable; stop admission and inspect recovery state"
            }
            Self::SourceCooldown { .. } => {
                "HTTP source cooldown active; inspect source policy before retrying"
            }
            Self::RedirectDeferred { .. } => {
                "HTTP redirect follow-up deferred; inspect source policy before retrying"
            }
            Self::InvalidLimits => "invalid HTTP source limits",
            Self::InvalidPolicy => "invalid HTTP source policy",
            Self::InvalidSource => "unsupported HTTP source address",
            Self::InvalidTrust => "invalid HTTP source trust roots",
            Self::Unavailable => "HTTP source unavailable",
            Self::Busy => "HTTP source capacity unavailable",
            Self::Cancelled => "HTTP source cancelled",
            Self::DnsUnavailable => "HTTP source DNS configuration unavailable",
            Self::Resolve => "HTTP source DNS lookup failed",
            Self::PolicyDenied => "HTTP source destination denied",
            Self::TooManyAddresses => "HTTP source DNS answer limit exceeded",
            Self::Connect => "HTTP source connection failed",
            Self::Tls => "HTTP source TLS verification or handshake failed",
            Self::Protocol => "HTTP source protocol failed",
            Self::TooLarge => "HTTP source byte limit exceeded",
            Self::Redirect => "HTTP source redirect denied or exhausted",
            Self::Encoding => "HTTP source content encoding unsupported",
            Self::Incomplete => "HTTP source incomplete",
            Self::WorkerFailed => "HTTP source worker failed",
            Self::PermissionDenied => "HTTP source execution permission denied",
            Self::StaleAttempt => "HTTP source attempt requires reconciliation",
            Self::AuthorityUnavailable => "HTTP source authority unavailable",
            Self::ClaimMismatch => "HTTP source claim does not match its current intent",
            Self::Timeout(_) => "HTTP source deadline expired",
            Self::HttpStatus { .. } => "HTTP source returned an unsuccessful status",
        })
    }
}
impl std::error::Error for HttpError {}

/// Fixed source or native-stage failure. Partial work is retained, never guessed retryable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpAcquisitionError {
    Source(HttpError),
    Content(ContentError),
}
impl fmt::Display for HttpAcquisitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(e) => e.fmt(f),
            Self::Content(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for HttpAcquisitionError {}
impl From<HttpError> for HttpAcquisitionError {
    fn from(e: HttpError) -> Self {
        Self::Source(e)
    }
}
impl From<ContentError> for HttpAcquisitionError {
    fn from(e: ContentError) -> Self {
        Self::Content(e)
    }
}

/// Per-owner active request ceiling and finite network deadlines.
#[derive(Clone, Copy, Debug)]
pub struct HttpLimits {
    max_active: u16,
    phase: Duration,
    idle: Duration,
    total: Duration,
    redirects: u8,
}
impl HttpLimits {
    /// `max_active`1..256; phase<=120s, idle<=600s, total<=7days; all at least1ms.
    ///
    /// # Errors
    /// Refuses zero/excessive deadlines, active requests and more than10 redirects.
    pub fn new(
        max_active: NonZeroU16,
        phase: Duration,
        idle: Duration,
        total: Duration,
        redirects: u8,
    ) -> Result<Self, HttpError> {
        if max_active.get() > 256
            || redirects > 10
            || phase < Duration::from_millis(1)
            || phase > Duration::from_secs(120)
            || idle < Duration::from_millis(1)
            || idle > Duration::from_secs(600)
            || total < Duration::from_millis(1)
            || total > Duration::from_secs(7 * 86400)
        {
            return Err(HttpError::InvalidLimits);
        }
        Ok(Self {
            max_active: max_active.get(),
            phase,
            idle,
            total,
            redirects,
        })
    }
}
/// Trusted host DNS settings, separate from untrusted HTTP destinations.
#[derive(Clone)]
pub struct HttpDns(Option<SocketAddr>);
impl fmt::Debug for HttpDns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpDns([REDACTED])")
    }
}
impl HttpDns {
    #[must_use]
    pub fn system() -> Self {
        Self(None)
    }
    /// Configures one explicit numeric UDP/TCP DNS server, never a request-selected resolver.
    ///
    /// # Errors
    /// Rejects zero ports, nonunicast/unspecified endpoints and unsupported IPv6 scope/flow IDs.
    pub fn server(address: SocketAddr) -> Result<Self, HttpError> {
        if address.port() == 0
            || matches!(address, SocketAddr::V6(ip) if ip.scope_id() != 0 || ip.flowinfo() != 0)
            || address.ip().is_unspecified()
            || address.ip().is_multicast()
            || matches!(address.ip(),std::net::IpAddr::V4(ip) if ip.is_broadcast())
        {
            return Err(HttpError::InvalidPolicy);
        }
        Ok(Self(Some(address)))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpResponseInfo {
    pub status: u16,
    pub content_length: Option<u64>,
    pub redirects: u8,
}
/// A past successful HTTP representation observation, not source authenticity or stored-asset proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpCompletion {
    pub byte_length: u64,
    pub status: u16,
    pub redirects: u8,
}
/// Owned bounded bytes; Debug never prints content.
pub struct HttpChunk {
    bytes: Vec<u8>,
    offset: u64,
}
impl HttpChunk {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    #[must_use]
    pub fn offset(&self) -> u64 {
        self.offset
    }
}
impl fmt::Debug for HttpChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpChunk([REDACTED])")
    }
}
/// Nonatomic observations, not an admission permit or throughput guarantee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpHealth {
    pub accepting: bool,
    pub worker_running: bool,
    pub active_requests: u16,
    pub request_capacity: u16,
}

struct State {
    accepting: AtomicBool,
    alive: AtomicBool,
    slots: Arc<Semaphore>,
    capacity: u16,
}
struct WorkerExit(Arc<State>);
impl Drop for WorkerExit {
    fn drop(&mut self) {
        self.0.accepting.store(false, Ordering::Release);
        self.0.alive.store(false, Ordering::Release);
        self.0.slots.close();
    }
}

enum Event {
    Headers(HttpResponseInfo, SourceUri),
    Data(Vec<u8>),
    End,
    Error(HttpError),
}
struct Envelope {
    event: Event,
    _slot: OwnedSemaphorePermit,
}
struct Output {
    sender: sync::SyncSender<Envelope>,
    capacity: Arc<Semaphore>,
}
impl Output {
    async fn send(&self, event: Event) -> Result<(), HttpError> {
        let slot = Arc::clone(&self.capacity)
            .acquire_owned()
            .await
            .map_err(|_| HttpError::Cancelled)?;
        self.sender
            .try_send(Envelope { event, _slot: slot })
            .map_err(|_| HttpError::Cancelled)
    }
    fn failure(&self, error: HttpError) {
        if let Ok(slot) = Arc::clone(&self.capacity).try_acquire_owned() {
            let _ = self.sender.try_send(Envelope {
                event: Event::Error(error),
                _slot: slot,
            });
        }
    }
}
/// Only the HTTP adapter constructs accepted response feedback. Identifiers
/// alone cannot assert a response or authorize another network effect.
pub(crate) struct SourceCooldownObservation {
    lease: AcquisitionLease,
    host: SourceHost,
    hop: u8,
    status: u16,
    received_at: i64,
    delay: SourceCooldownDelay,
}
impl SourceCooldownObservation {
    pub(crate) fn lease(&self) -> AcquisitionLease {
        self.lease
    }
    pub(crate) fn host(&self) -> &SourceHost {
        &self.host
    }
    pub(crate) fn hop(&self) -> u8 {
        self.hop
    }
    pub(crate) fn status(&self) -> u16 {
        self.status
    }
    pub(crate) fn received_at(&self) -> i64 {
        self.received_at
    }
    pub(crate) fn delay(&self) -> SourceCooldownDelay {
        self.delay
    }
}
struct Authorization {
    client: StoreClient,
    lease: AcquisitionLease,
    record: AcquisitionRecord,
    // Cancellation may abandon the reply, never turn unknown feedback into an
    // ordinary network failure that would let the coordinator keep dispatching.
    policy_pending: AtomicBool,
}
impl Authorization {
    async fn source_gate(&self, target: &Target) -> Result<(), HttpError> {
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
    async fn observe_cooldown(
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
    async fn check(&self) -> Result<(), HttpError> {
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
struct Command {
    target: Target,
    max_bytes: u64,
    output: Output,
    done: sync::SyncSender<Result<HttpCompletion, HttpError>>,
    cancel: oneshot::Receiver<()>,
    authorization: Option<Authorization>,
    _slot: OwnedSemaphorePermit,
}

/// One joined network worker, shared by bounded independent blocking readers.
///
/// No content filesystem/hash/direct SQL operation runs on this worker. Use blocking methods
/// from an owned blocking context. Readers borrow this non-Clone owner.
///
/// ```compile_fail
/// use std::num::NonZeroU64;
/// use taviolo_runtime::{sources::http::HttpSourceOwner,persistence::acquisitions::SourceUri};
/// fn early(source:HttpSourceOwner,uri:SourceUri) {
///     let mut body=source.read(uri,NonZeroU64::new(10).unwrap()).unwrap();
///     source.shutdown().unwrap();
///     body.next_chunk().unwrap();
/// }
/// ```
pub struct HttpSourceOwner {
    requests: Option<mpsc::Sender<Command>>,
    stop: watch::Sender<bool>,
    worker: Option<JoinHandle<Result<(), HttpError>>>,
    state: Arc<State>,
    policy: Arc<NetworkPolicy>,
}
impl fmt::Debug for HttpSourceOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpSourceOwner([REDACTED])")
    }
}
impl HttpSourceOwner {
    /// Starts one owned current-thread runtime; this is trusted native composition.
    ///
    /// # Errors
    /// Invalid trust, thread/runtime startup or startup acknowledgement failures are fixed categories.
    pub fn new(
        policy: NetworkPolicy,
        trust: HttpTrust,
        limits: HttpLimits,
        dns: HttpDns,
    ) -> Result<Self, HttpError> {
        let tls = trust.into_config()?;
        let state = Arc::new(State {
            accepting: AtomicBool::new(true),
            alive: AtomicBool::new(false),
            slots: Arc::new(Semaphore::new(limits.max_active as usize)),
            capacity: limits.max_active,
        });
        let policy = Arc::new(policy);
        let (requests, mut receiver) = mpsc::channel(limits.max_active as usize);
        let (stop, mut stopped) = watch::channel(false);
        let (ready, startup) = sync::sync_channel(1);
        let worker_state = Arc::clone(&state);
        let worker_policy = Arc::clone(&policy);
        let worker=std::thread::Builder::new().name("taviolo-http-source".into()).spawn(move || {
            let _exit=WorkerExit(Arc::clone(&worker_state));
            let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_|HttpError::Unavailable)?;
            runtime.block_on(async move {
                let network=Arc::new(transport::Network::new(worker_policy,tls,limits,dns));
                worker_state.alive.store(true,Ordering::Release);
                if ready.send(()).is_err(){return Ok(());}
                let mut active=FuturesUnordered::new();
                let mut closing=false;
                let mut drained=false;
                loop {
                    if closing && drained && active.is_empty(){break;}
                    tokio::select! {
                        _=stopped.changed(),if !closing=>{closing=true;receiver.close();},
                        command=receiver.recv(),if !drained=>match command {
                            Some(command) if !closing=>active.push(run_request(command,Arc::clone(&network),stopped.clone())),
                            Some(command)=>reject(command,HttpError::Unavailable),
                            None=>{drained=true;closing=true;},
                        },
                        _=active.next(),if !active.is_empty()=>{},
                    }
                }
                Ok(())
            })
        }).map_err(|_|HttpError::Unavailable)?;
        let owner = Self {
            requests: Some(requests),
            stop,
            worker: Some(worker),
            state,
            policy,
        };
        startup.recv().map_err(|_| HttpError::Unavailable)?;
        Ok(owner)
    }
    #[must_use]
    pub fn health(&self) -> HttpHealth {
        HttpHealth {
            accepting: self.state.accepting.load(Ordering::Acquire),
            worker_running: self.state.alive.load(Ordering::Acquire),
            active_requests: self
                .state
                .capacity
                .saturating_sub(self.state.slots.available_permits() as u16),
            request_capacity: self.state.capacity,
        }
    }
    /// Opens one bounded read. Source URI moves into the worker; Debug is always redacted.
    ///
    /// # Errors
    /// Returns policy, capacity and safe connection/status failures after stopped acknowledgement.
    pub fn read(
        &self,
        source: SourceUri,
        max_bytes: NonZeroU64,
    ) -> Result<HttpRead<'_>, HttpError> {
        self.read_in(source, max_bytes.get(), None)
    }
    fn read_in(
        &self,
        source: SourceUri,
        max_bytes: u64,
        authorization: Option<Authorization>,
    ) -> Result<HttpRead<'_>, HttpError> {
        if !self.state.accepting.load(Ordering::Acquire) {
            return Err(HttpError::Unavailable);
        }
        let target = Target::parse(source.expose_secret())?;
        self.policy.check_target(&target)?;
        let permit = Arc::clone(&self.state.slots)
            .try_acquire_owned()
            .map_err(|_| HttpError::Busy)?;
        let (sender, receiver) = sync::sync_channel(1);
        let (done, completed) = sync::sync_channel(1);
        let (cancel, cancelled) = oneshot::channel();
        let command = Command {
            target,
            max_bytes,
            output: Output {
                sender,
                capacity: Arc::new(Semaphore::new(1)),
            },
            done,
            cancel: cancelled,
            authorization,
            _slot: permit,
        };
        self.requests
            .as_ref()
            .ok_or(HttpError::Unavailable)?
            .try_send(command)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => HttpError::Busy,
                _ => HttpError::Unavailable,
            })?;
        let mut read = HttpRead {
            _owner: self,
            receiver,
            done: Some(completed),
            cancel: Some(cancel),
            info: HttpResponseInfo {
                status: 0,
                content_length: None,
                redirects: 0,
            },
            response_location: None,
            offset: 0,
            result: None,
        };
        match read.event()? {
            Event::Headers(info, location) => {
                read.info = info;
                read.response_location = Some(location);
                Ok(read)
            }
            Event::Error(error) => Err(error),
            _ => Err(HttpError::Protocol),
        }
    }
    /// Copies a current claim to the existing native stage and commits only verified bytes.
    ///
    /// # Errors
    /// Errors preserve partials/reservations. No automatic cleanup, redispatch or service exposure.
    pub fn acquire(
        &self,
        content: &LocalContent<'_>,
        claim: AcquisitionClaim,
    ) -> Result<StoredAsset, HttpAcquisitionError> {
        let mut writer = content.begin(claim.lease)?;
        let authorization = Authorization {
            client: content.store_client(),
            lease: claim.lease,
            record: claim.record,
            policy_pending: AtomicBool::new(false),
        };
        let mut read = self.read_in(claim.source, claim.record.max_bytes, Some(authorization))?;
        let mut offset = 0;
        while let Some(chunk) = read.next_chunk()? {
            offset = writer.append(chunk.offset(), chunk.bytes())?;
        }
        let completed = read.finish()?;
        if offset != completed.byte_length {
            return Err(ContentError::Integrity.into());
        }
        Ok(writer.seal()?.publish()?.commit()?)
    }
    /// Stops admission and requests cancellation; observing it is not a stopped acknowledgement.
    pub fn stop(&self) {
        self.state.accepting.store(false, Ordering::Release);
        self.state.slots.close();
        let _ = self.stop.send(true);
    }
    /// Cancels/drains accepted networking and joins its runtime thread.
    ///
    /// # Errors
    /// A panicked worker is reported explicitly. This does not close the independent StoreOwner.
    pub fn shutdown(mut self) -> Result<(), HttpError> {
        self.stop();
        self.join()
    }
    fn join(&mut self) -> Result<(), HttpError> {
        drop(self.requests.take());
        match self.worker.take() {
            Some(worker) => worker.join().map_err(|_| HttpError::WorkerFailed)?,
            None => Ok(()),
        }
    }
}
impl Drop for HttpSourceOwner {
    fn drop(&mut self) {
        self.stop();
        let _ = self.join();
    }
}

fn reject(command: Command, error: HttpError) {
    complete_request(command, Err(error));
}
fn complete_request(command: Command, result: Result<HttpCompletion, HttpError>) {
    complete_request_with(command, result, |done, value| {
        let _ = done.send(value);
    });
}
fn complete_request_with(
    command: Command,
    mut result: Result<HttpCompletion, HttpError>,
    send_reply: impl FnOnce(
        sync::SyncSender<Result<HttpCompletion, HttpError>>,
        Result<HttpCompletion, HttpError>,
    ),
) {
    if command
        .authorization
        .as_ref()
        .is_some_and(|authorization| authorization.policy_pending.load(Ordering::Acquire))
    {
        result = Err(HttpError::SourcePolicyUnavailable);
    }
    let Command {
        target,
        output,
        done,
        cancel,
        authorization,
        _slot,
        max_bytes: _,
    } = command;
    if let Err(error) = result {
        output.failure(error);
    }
    // Completion is a stopped-resource observation. Return the request permit
    // and close its output before waking a consumer that may admit more work.
    drop((target, output, cancel, authorization, _slot));
    send_reply(done, result);
}
async fn run_request(
    mut command: Command,
    network: Arc<transport::Network>,
    mut stopped: watch::Receiver<bool>,
) {
    let result = if *stopped.borrow() {
        Err(HttpError::Unavailable)
    } else {
        tokio::select! {
            biased;
            _=&mut command.cancel=>Err(HttpError::Cancelled),
            _=stopped.changed()=>Err(HttpError::Unavailable),
            result=network.fetch(&command.target,command.max_bytes,&command.output,command.authorization.as_ref())=>result,
        }
    };
    complete_request(command, result);
}

/// Blocking reader. Drop cancels and waits for the owned request to stop.
pub struct HttpRead<'owner> {
    _owner: &'owner HttpSourceOwner,
    receiver: sync::Receiver<Envelope>,
    done: Option<sync::Receiver<Result<HttpCompletion, HttpError>>>,
    cancel: Option<oneshot::Sender<()>>,
    info: HttpResponseInfo,
    response_location: Option<SourceUri>,
    offset: u64,
    result: Option<Result<HttpCompletion, HttpError>>,
}
impl fmt::Debug for HttpRead<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpRead([REDACTED])")
    }
}
impl HttpRead<'_> {
    #[must_use]
    pub fn response(&self) -> HttpResponseInfo {
        self.info
    }
    /// Takes the private final accepted response target once, after any redirects.
    ///
    /// Use its explicit private exposure as a supplied document's base address.
    /// This is head metadata, not permission, completed bytes or stored-asset proof.
    /// Taking it does not consume body bytes or change cancellation/EOF ownership.
    /// Debug remains redacted; callers must not log or publish exposed addresses.
    #[must_use]
    pub fn take_response_location(&mut self) -> Option<SourceUri> {
        self.response_location.take()
    }

    fn event(&mut self) -> Result<Event, HttpError> {
        match self.receiver.recv() {
            Ok(message) => Ok(message.event),
            Err(_) => {
                let error = self.acknowledge().err().unwrap_or(HttpError::Incomplete);
                self.result = Some(Err(error));
                Err(error)
            }
        }
    }
    fn acknowledge(&mut self) -> Result<HttpCompletion, HttpError> {
        if let Some(result) = self.result {
            return result;
        }
        let result = self
            .done
            .take()
            .ok_or(HttpError::Unavailable)?
            .recv()
            .map_err(|_| HttpError::Unavailable)?;
        self.result = Some(result);
        self.cancel.take();
        result
    }
    /// Returns bounded chunks; `None` requires an explicit successful EOF and stopped receipt.
    ///
    /// # Errors
    /// Channel closure, timeout, cancellation and malformed/missing completion never imply success.
    pub fn next_chunk(&mut self) -> Result<Option<HttpChunk>, HttpError> {
        if let Some(result) = self.result {
            return result.map(|_| None);
        }
        match self.event()? {
            Event::Data(bytes) => {
                if bytes.is_empty() || bytes.len() > crate::content::MAX_CHUNK {
                    return Err(self.fail(HttpError::Protocol));
                }
                let offset = self.offset;
                self.offset = match self.offset.checked_add(bytes.len() as u64) {
                    Some(offset) => offset,
                    None => return Err(self.fail(HttpError::TooLarge)),
                };
                Ok(Some(HttpChunk { bytes, offset }))
            }
            Event::End => {
                let completion = self.acknowledge()?;
                if completion.byte_length != self.offset
                    || completion.status != self.info.status
                    || completion.redirects != self.info.redirects
                {
                    self.result = Some(Err(HttpError::Protocol));
                    return Err(HttpError::Protocol);
                }
                Ok(None)
            }
            Event::Error(error) => {
                let _ = self.stop_and_wait();
                self.result = Some(Err(error));
                Err(error)
            }
            Event::Headers(_, _) => Err(self.fail(HttpError::Protocol)),
        }
    }
    /// Requires consumed explicit EOF; does not silently drain an unfinished body.
    ///
    /// # Errors
    /// An unread or interrupted source is incomplete, even if its sender disappeared.
    pub fn finish(mut self) -> Result<HttpCompletion, HttpError> {
        match self.result {
            Some(result) => result,
            None => {
                let _ = self.stop_and_wait();
                Err(HttpError::Incomplete)
            }
        }
    }
    /// Cancels and waits for request/socket stop. It does not discard native partials.
    ///
    /// # Errors
    /// Reports unavailable worker acknowledgement; cancellation may race with source completion.
    pub fn cancel(mut self) -> Result<(), HttpError> {
        match self.stop_and_wait() {
            Ok(_) | Err(HttpError::Cancelled) => Ok(()),
            Err(error) => Err(error),
        }
    }
    fn fail(&mut self, error: HttpError) -> HttpError {
        let _ = self.stop_and_wait();
        self.result = Some(Err(error));
        error
    }
    fn stop_and_wait(&mut self) -> Result<HttpCompletion, HttpError> {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        self.acknowledge()
    }
}
impl Drop for HttpRead<'_> {
    fn drop(&mut self) {
        let _ = self.stop_and_wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_receipt_releases_request_capacity_before_producer_frame_returns() {
        let slots = Arc::new(Semaphore::new(1));
        let permit = Arc::clone(&slots).try_acquire_owned().unwrap();
        let (sender, _events) = sync::sync_channel(1);
        let (done, receipt) = sync::sync_channel(1);
        let (_cancel, cancel) = oneshot::channel();
        let command = Command {
            target: Target::parse("https://fixture.invalid/receipt").unwrap(),
            max_bytes: 1,
            output: Output {
                sender,
                capacity: Arc::new(Semaphore::new(1)),
            },
            done,
            cancel,
            authorization: None,
            _slot: permit,
        };
        std::thread::scope(|scope| {
            let (release, waiting) = sync::sync_channel::<()>(1);
            let (entered, seen) = sync::sync_channel(1);
            let worker = scope.spawn(move || {
                complete_request_with(command, Err(HttpError::Cancelled), |done, value| {
                    done.send(value).unwrap();
                    entered.send(()).unwrap();
                    let _ = waiting.recv_timeout(Duration::from_secs(10));
                })
            });
            assert_eq!(
                receipt.recv_timeout(Duration::from_secs(5)).unwrap(),
                Err(HttpError::Cancelled)
            );
            seen.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(
                slots.available_permits(),
                1,
                "a stopped receipt must return request capacity even while its producer frame remains alive"
            );
            drop(release);
            worker.join().unwrap();
        });
    }

    #[test]
    fn stopped_success_without_consumed_eof_is_never_a_source_completion() {
        let source = HttpSourceOwner::new(
            NetworkPolicy::new(&[80, 443], vec![]).unwrap(),
            HttpTrust::bundled().unwrap(),
            HttpLimits::new(
                NonZeroU16::new(1).unwrap(),
                Duration::from_secs(1),
                Duration::from_secs(1),
                Duration::from_secs(3),
                0,
            )
            .unwrap(),
            HttpDns::system(),
        )
        .unwrap();
        let (events, receiver) = sync::sync_channel(1);
        let (done, completed) = sync::sync_channel(1);
        done.send(Ok(HttpCompletion {
            byte_length: 0,
            status: 200,
            redirects: 0,
        }))
        .unwrap();
        drop(done);
        drop(events);
        let mut read = HttpRead {
            _owner: &source,
            receiver,
            done: Some(completed),
            cancel: None,
            info: HttpResponseInfo {
                status: 200,
                content_length: Some(0),
                redirects: 0,
            },
            response_location: None,
            offset: 0,
            result: None,
        };
        assert_eq!(read.next_chunk().unwrap_err(), HttpError::Incomplete);
        assert_eq!(read.finish(), Err(HttpError::Incomplete));
        source.shutdown().unwrap();
    }
}
