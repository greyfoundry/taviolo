//! Fixed, reusable native HTTP workers under one borrowed content capability.
//!
//! Call from an owned blocking thread. The run joins native and networking work
//! before returning; errors preserve durable reservations and partial files.

use crate::{
    content::{LocalContent, StoredAsset},
    persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionClaim, AcquisitionError, AcquisitionId,
            AcquisitionLease, AcquisitionScanCursor, HttpClaimWindow, SelectionPressure,
            SourceHost,
        },
        store::RequestError,
    },
    sources::http::{HttpAcquisitionError, HttpError, HttpSourceOwner},
};
use std::{
    collections::VecDeque,
    fmt,
    num::{NonZeroU8, NonZeroU16},
    sync::mpsc as handoff,
    thread::{self, ScopedJoinHandle},
    time::Duration,
};
use taviolo_core::jobs::JobState;
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

/// Fixed native contexts and independent durable admission ceilings.
#[derive(Clone, Copy, Debug)]
pub struct HttpExecutionLimits {
    workers: NonZeroU16,
    capacity: AcquisitionCapacity,
    lease_seconds: NonZeroU16,
    scan_limit: NonZeroU8,
    idle_poll: Duration,
    target: Option<AcquisitionId>,
    signals: bool,
}
impl HttpExecutionLimits {
    /// # Errors
    /// Requires at most256 workers, lease>=3s and idle polling within1..60s.
    pub fn new(
        workers: NonZeroU16,
        capacity: AcquisitionCapacity,
        lease_seconds: NonZeroU16,
        scan_limit: NonZeroU8,
        idle_poll: Duration,
    ) -> Result<Self, HttpExecutionError> {
        if workers.get() > 256
            || lease_seconds.get() < 3
            || !(Duration::from_secs(1)..=Duration::from_secs(60)).contains(&idle_poll)
        {
            return Err(HttpExecutionError::InvalidLimits);
        }
        Ok(Self {
            workers,
            capacity,
            lease_seconds,
            scan_limit,
            idle_poll,
            target: None,
            signals: false,
        })
    }
    /// Executes at most this one job with one native context, then returns.
    #[must_use]
    pub fn one_job(mut self, job: AcquisitionId) -> Self {
        self.target = Some(job);
        self.workers = NonZeroU16::MIN;
        self
    }
    /// Opts this process into OS interrupt/termination handling. Handlers may
    /// outlive this run; embedders should normally own process signals themselves.
    #[must_use]
    pub fn with_process_signals(mut self) -> Self {
        self.signals = true;
        self
    }
}

/// Sticky run cancellation, distinct from cancellation of a durable job.
#[derive(Clone)]
pub struct HttpExecutionControl(watch::Sender<bool>);
impl Default for HttpExecutionControl {
    fn default() -> Self {
        Self::new()
    }
}
impl HttpExecutionControl {
    #[must_use]
    pub fn new() -> Self {
        let (sender, _) = watch::channel(false);
        Self(sender)
    }
    /// Closes admission and requests networking stop. Actual joins still follow.
    pub fn stop(&self) {
        self.0.send_replace(true);
    }
}
impl fmt::Debug for HttpExecutionControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpExecutionControl")
    }
}

/// Bounded output whose backpressure pauses admission, never lease renewal.
pub struct HttpExecutionOutput(mpsc::Sender<HttpExecutionEvent>);
impl HttpExecutionOutput {
    /// # Errors
    /// Rejects more than256 queued observations.
    pub fn channel(
        capacity: NonZeroU16,
    ) -> Result<(Self, mpsc::Receiver<HttpExecutionEvent>), HttpExecutionError> {
        if capacity.get() > 256 {
            return Err(HttpExecutionError::InvalidLimits);
        }
        let (sender, receiver) = mpsc::channel(capacity.get() as usize);
        Ok((Self(sender), receiver))
    }
}

/// Fixed categories; no URLs, paths, remote payloads or underlying error chains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpExecutionError {
    InvalidLimits,
    InvalidContext,
    Denied,
    Startup,
    WorkerFailed,
    Protocol,
    OutputClosed,
    LeaseUnavailable,
    TargetUnavailable,
    Request(RequestError<AcquisitionError>),
    Source(HttpError),
}
impl fmt::Display for HttpExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLimits => f.write_str("invalid native HTTP execution limits"),
            Self::InvalidContext => {
                f.write_str("native HTTP execution requires an owned blocking context")
            }
            Self::Denied => f.write_str("native HTTP execution permission denied"),
            Self::Startup => f.write_str("native HTTP execution worker startup failed"),
            Self::WorkerFailed => f.write_str("native HTTP execution worker failed"),
            Self::Protocol => f.write_str("native HTTP execution observation is inconsistent"),
            Self::OutputClosed => f.write_str("native HTTP execution observer unavailable"),
            Self::LeaseUnavailable => {
                f.write_str("native HTTP execution lease requires inspection")
            }
            Self::TargetUnavailable => {
                f.write_str("requested HTTP job is unavailable or constrained")
            }
            Self::Request(error) => error.fmt(f),
            Self::Source(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for HttpExecutionError {}

/// Observations, not new authority to mutate jobs or release reservations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpExecutionEvent {
    /// The acquire call returned with all its native/request resources dropped.
    /// A negative result retains the attempt for explicit reconciliation.
    Finished {
        lease: AcquisitionLease,
        result: Result<StoredAsset, HttpAcquisitionError>,
    },
    AdmissionBlocked {
        job: AcquisitionId,
        error: AcquisitionError,
    },
    AdmissionFailed {
        error: HttpExecutionError,
    },
    LeaseBlocked {
        lease: AcquisitionLease,
        error: HttpExecutionError,
    },
    Pressure(SelectionPressure),
}

/// Saturating lifetime counters and bounded observations not handed to output.
#[derive(Debug, Default)]
pub struct HttpExecutionReport {
    pub interrupted: bool,
    pub workers_started: u16,
    pub claimed: u64,
    pub scans: u64,
    pub examined: u64,
    pub deferred_hosts: u64,
    pub deferred_cooldowns: u64,
    pub deferred_bytes: u64,
    pub stored: u64,
    pub failed: u64,
    pub fault: Option<HttpExecutionError>,
    /// At most one assigned lease per worker; business outcome needs inspection.
    pub uncertain: Vec<AcquisitionLease>,
    /// At most one scan batch plus three observations per worker and fixed faults.
    pub undelivered: Vec<HttpExecutionEvent>,
}

struct Active {
    lease: AcquisitionLease,
    host: SourceHost,
    renewal_failed: bool,
    renewal_busy_reported: bool,
}
enum Message {
    Ready(usize),
    Finished {
        worker: usize,
        lease: AcquisitionLease,
        result: Result<StoredAsset, HttpAcquisitionError>,
    },
}
struct Worker<'scope> {
    send: Option<handoff::SyncSender<AcquisitionClaim>>,
    join: Option<ScopedJoinHandle<'scope, ()>>,
    ready: bool,
    active: Option<Active>,
}
struct Pool<'scope, 'source> {
    source: &'source HttpSourceOwner,
    workers: Vec<Worker<'scope>>,
}
impl Pool<'_, '_> {
    fn stop(&mut self) {
        self.source.stop();
        for worker in &mut self.workers {
            worker.send.take();
        }
    }
    fn all_finished(&self) -> bool {
        self.workers.iter().all(|worker| {
            worker
                .join
                .as_ref()
                .is_none_or(ScopedJoinHandle::is_finished)
        })
    }
    fn join(&mut self, report: &mut HttpExecutionReport) {
        for worker in &mut self.workers {
            if worker.join.take().is_some_and(|join| join.join().is_err()) {
                report.fault.get_or_insert(HttpExecutionError::WorkerFailed);
            }
            if let Some(active) = worker.active.take() {
                report.uncertain.push(active.lease);
            }
        }
    }
}
impl Drop for Pool<'_, '_> {
    fn drop(&mut self) {
        self.stop();
        for worker in &mut self.workers {
            if let Some(join) = worker.join.take() {
                let _ = join.join();
            }
        }
    }
}

/// Runs until stop, output loss or an owned runtime failure. This trusted native
/// API adds no authentication, retry/deletion policy or global host quota.
///
/// Source and native work are joined even during unwind. OS file I/O may block;
/// a timer cannot certify its termination. Keep the independent StoreOwner open.
#[must_use]
pub fn run_http(
    content: &LocalContent<'_>,
    source: HttpSourceOwner,
    limits: HttpExecutionLimits,
    control: &HttpExecutionControl,
    output: HttpExecutionOutput,
    operator_permits: bool,
) -> HttpExecutionReport {
    run_with(
        content,
        source,
        limits,
        control,
        output,
        operator_permits,
        &|source, content, claim| source.acquire(content, claim),
    )
}

fn run_with<F>(
    content: &LocalContent<'_>,
    source: HttpSourceOwner,
    limits: HttpExecutionLimits,
    control: &HttpExecutionControl,
    output: HttpExecutionOutput,
    operator_permits: bool,
    acquire: &F,
) -> HttpExecutionReport
where
    F: Fn(
            &HttpSourceOwner,
            &LocalContent<'_>,
            AcquisitionClaim,
        ) -> Result<StoredAsset, HttpAcquisitionError>
        + Sync,
{
    let mut report = HttpExecutionReport::default();
    let health = source.health();
    report.fault = if tokio::runtime::Handle::try_current().is_ok() {
        Some(HttpExecutionError::InvalidContext)
    } else if !operator_permits {
        Some(HttpExecutionError::Denied)
    } else if limits.workers.get() > health.request_capacity
        || limits.workers.get() > content.writer_capacity()
        || health.active_requests != 0
    {
        Some(HttpExecutionError::InvalidLimits)
    } else if !health.accepting || !health.worker_running {
        Some(HttpExecutionError::Source(HttpError::Unavailable))
    } else {
        None
    };
    if report.fault.is_none() && !*control.0.borrow() && !output.0.is_closed() {
        match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Err(_) => report.fault = Some(HttpExecutionError::Startup),
            Ok(runtime) => thread::scope(|scope| {
                // Declared before Pool: its receiver outlives the pool's unwind joins.
                let (finished, mut received) = mpsc::channel(limits.workers.get() as usize);
                let mut pool = Pool {
                    source: &source,
                    workers: Vec::with_capacity(limits.workers.get() as usize),
                };
                for index in 0..limits.workers.get() as usize {
                    #[cfg(test)]
                    if inject(Fault::Spawn(index)) {
                        report.fault = Some(HttpExecutionError::Startup);
                        break;
                    }
                    let (sender, requests) = handoff::sync_channel::<AcquisitionClaim>(1);
                    let replies = finished.clone();
                    let source = &source;
                    let spawn = thread::Builder::new()
                        .name("taviolo-http-native".into())
                        .spawn_scoped(scope, move || {
                            if replies.blocking_send(Message::Ready(index)).is_err() {
                                return;
                            }
                            while let Ok(claim) = requests.recv() {
                                let lease = claim.lease;
                                let result = acquire(source, content, claim);
                                if replies
                                    .blocking_send(Message::Finished {
                                        worker: index,
                                        lease,
                                        result,
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        });
                    match spawn {
                        Ok(join) => {
                            pool.workers.push(Worker {
                                send: Some(sender),
                                join: Some(join),
                                ready: false,
                                active: None,
                            });
                            report.workers_started += 1;
                        }
                        Err(_) => {
                            report.fault = Some(HttpExecutionError::Startup);
                            break;
                        }
                    }
                }
                drop(finished);
                runtime.block_on(coordinate(
                    content,
                    &mut pool,
                    limits,
                    control,
                    &output,
                    &mut received,
                    &mut report,
                ));
                pool.join(&mut report);
            }),
        }
    } else if output.0.is_closed() {
        report.fault.get_or_insert(HttpExecutionError::OutputClosed);
    }
    if let Err(error) = source.shutdown() {
        report
            .fault
            .get_or_insert(HttpExecutionError::Source(error));
    }
    report
}

fn message(
    pool: &mut Pool<'_, '_>,
    message: Message,
    pending: &mut VecDeque<HttpExecutionEvent>,
    report: &mut HttpExecutionReport,
) -> Result<(), HttpExecutionError> {
    match message {
        Message::Ready(index) => {
            let worker = pool
                .workers
                .get_mut(index)
                .ok_or(HttpExecutionError::Protocol)?;
            if worker.ready {
                return Err(HttpExecutionError::Protocol);
            }
            worker.ready = true;
        }
        Message::Finished {
            worker,
            lease,
            result,
        } => {
            let worker = pool
                .workers
                .get_mut(worker)
                .ok_or(HttpExecutionError::Protocol)?;
            if worker
                .active
                .as_ref()
                .is_none_or(|active| active.lease != lease)
            {
                return Err(HttpExecutionError::Protocol);
            }
            worker.active = None;
            if result
                == Err(HttpAcquisitionError::Source(
                    HttpError::SourcePolicyUnavailable,
                ))
            {
                report.fault.get_or_insert(HttpExecutionError::Source(
                    HttpError::SourcePolicyUnavailable,
                ));
                report.uncertain.push(lease);
            }
            if result.is_ok() {
                report.stored = report.stored.saturating_add(1);
            } else {
                report.failed = report.failed.saturating_add(1);
            }
            pending.push_back(HttpExecutionEvent::Finished { lease, result });
        }
    }
    Ok(())
}

async fn coordinate(
    content: &LocalContent<'_>,
    pool: &mut Pool<'_, '_>,
    limits: HttpExecutionLimits,
    control: &HttpExecutionControl,
    output: &HttpExecutionOutput,
    received: &mut mpsc::Receiver<Message>,
    report: &mut HttpExecutionReport,
) {
    let mut stop = control.0.subscribe();
    let mut closing = false;
    let mut pending = VecDeque::with_capacity(
        limits.scan_limit.get() as usize + 3 * limits.workers.get() as usize + 2,
    );
    let mut cursor: Option<AcquisitionScanCursor> = None;
    let mut next_scan = Instant::now();
    let renewal = Duration::from_secs(u64::from(limits.lease_seconds.get() / 3).min(20));
    let mut next_renew = Instant::now() + renewal;
    let mut pressure = SelectionPressure::None;
    let mut interrupts = if limits.signals {
        match super::interrupt::Interrupt::new() {
            Ok(value) => Some(value),
            Err(_) => {
                report.fault = Some(HttpExecutionError::Startup);
                None
            }
        }
    } else {
        None
    };
    loop {
        while let Ok(value) = received.try_recv() {
            if let Err(error) = message(pool, value, &mut pending, report) {
                report.fault.get_or_insert(error);
            }
            next_scan = Instant::now();
        }
        if !closing
            && pool.workers.iter().any(|worker| {
                worker
                    .join
                    .as_ref()
                    .is_some_and(ScopedJoinHandle::is_finished)
            })
        {
            report.fault.get_or_insert(HttpExecutionError::WorkerFailed);
        }
        if !closing && !pool.source.health().worker_running {
            report
                .fault
                .get_or_insert(HttpExecutionError::Source(HttpError::WorkerFailed));
        }
        if output.0.is_closed() {
            report.fault.get_or_insert(HttpExecutionError::OutputClosed);
        }
        if !closing && (*stop.borrow() || report.fault.is_some()) {
            closing = true;
            pool.stop();
        }
        if !closing
            && limits.target.is_some()
            && report.claimed > 0
            && pool.workers.iter().all(|worker| worker.active.is_none())
        {
            closing = true;
            pool.stop();
        }
        // The last private completion sender is dropped only after its worker's
        // native acquire frame has ended. Its closure wakes idle teardown even
        // if the OS thread has not yet published is_finished. Actual join follows.
        let terminal = closing && (pool.all_finished() || received.is_closed());
        #[cfg(test)]
        let terminal = if closing && pending.is_empty() && inject(Fault::ClosedCompletion) {
            // Model channel closure between the terminal observation and select.
            while !received.is_closed() {
                std::thread::yield_now();
            }
            false
        } else {
            terminal
        };
        if terminal {
            // All sends have returned: drain their last receipts before joining.
            while let Ok(value) = received.try_recv() {
                if let Err(error) = message(pool, value, &mut pending, report) {
                    report.fault.get_or_insert(error);
                }
            }
            while let Some(value) = pending.pop_front() {
                if let Err(error) = output.0.try_send(value) {
                    pending.push_front(error.into_inner());
                    break;
                }
            }
            report.undelivered.extend(pending);
            break;
        }
        if Instant::now() >= next_renew {
            for worker in &mut pool.workers {
                if let Some(active) = worker
                    .active
                    .as_mut()
                    .filter(|active| !active.renewal_failed)
                {
                    #[cfg(test)]
                    let busy = inject(Fault::RenewBusy);
                    #[cfg(not(test))]
                    let busy = false;
                    let renewal = if busy {
                        Err(RequestError::Busy)
                    } else {
                        content
                            .store_client()
                            .renew_acquisition_lease(active.lease, true, limits.lease_seconds)
                            .await
                    };
                    let error = match renewal {
                        Ok(status) if status.record.snapshot.state == JobState::Running => None,
                        Ok(_) => Some(HttpExecutionError::LeaseUnavailable),
                        Err(error) => Some(HttpExecutionError::Request(error)),
                    };
                    if let Some(error) = error {
                        if error == HttpExecutionError::Request(RequestError::Busy) {
                            if !active.renewal_busy_reported {
                                active.renewal_busy_reported = true;
                                pending.push_back(HttpExecutionEvent::LeaseBlocked {
                                    lease: active.lease,
                                    error,
                                });
                            }
                        } else {
                            active.renewal_failed = true;
                            pending.push_back(HttpExecutionEvent::LeaseBlocked {
                                lease: active.lease,
                                error,
                            });
                            if let HttpExecutionError::Request(request) = error
                                && !matches!(
                                    request,
                                    RequestError::Operation(
                                        AcquisitionError::Denied | AcquisitionError::StaleAttempt
                                    )
                                )
                            {
                                report.fault.get_or_insert(error);
                            }
                        }
                    }
                }
            }
            next_renew = Instant::now() + renewal;
        }
        if !closing
            && pending.is_empty()
            && output.0.capacity() > 0
            && pool.workers.iter().all(|worker| worker.ready)
            && Instant::now() >= next_scan
            && let Some(index) = pool
                .workers
                .iter()
                .position(|worker| worker.active.is_none())
        {
            let excluded = pool
                .workers
                .iter()
                .filter_map(|worker| worker.active.as_ref().map(|active| active.host.clone()))
                .collect();
            let window = HttpClaimWindow::new(
                limits.capacity,
                limits.lease_seconds,
                cursor,
                limits.scan_limit,
                excluded,
            )
            .map(|window| {
                if let Some(job) = limits.target {
                    window.only_job(job)
                } else {
                    window
                }
            });
            report.scans = report.scans.saturating_add(1);
            match window {
                Err(error) => {
                    report.fault =
                        Some(HttpExecutionError::Request(RequestError::Operation(error)));
                    continue;
                }
                Ok(window) => match content
                    .store_client()
                    .select_http_acquisition(true, window)
                    .await
                {
                    Err(error) => {
                        if limits.target.is_some()
                            || !matches!(
                                error,
                                RequestError::Busy
                                    | RequestError::Operation(AcquisitionError::KeyUnavailable)
                            )
                        {
                            report
                                .fault
                                .get_or_insert(HttpExecutionError::Request(error));
                        }
                        pending.push_back(HttpExecutionEvent::AdmissionFailed {
                            error: HttpExecutionError::Request(error),
                        });
                        next_scan = Instant::now() + limits.idle_poll;
                    }
                    Ok(selection) => {
                        if limits.target.is_some() && selection.claim.is_none() {
                            report.fault = Some(if selection.deferred_cooldowns > 0 {
                                HttpExecutionError::Request(RequestError::Operation(
                                    AcquisitionError::SourceCooling,
                                ))
                            } else {
                                HttpExecutionError::TargetUnavailable
                            });
                        }
                        cursor = selection.next_cursor;
                        report.examined = report
                            .examined
                            .saturating_add(u64::from(selection.examined));
                        report.deferred_hosts = report
                            .deferred_hosts
                            .saturating_add(u64::from(selection.deferred_hosts));
                        report.deferred_cooldowns = report
                            .deferred_cooldowns
                            .saturating_add(u64::from(selection.deferred_cooldowns));
                        report.deferred_bytes = report
                            .deferred_bytes
                            .saturating_add(u64::from(selection.deferred_bytes));
                        for failure in selection.blocked {
                            pending.push_back(HttpExecutionEvent::AdmissionBlocked {
                                job: failure.job,
                                error: failure.error,
                            });
                        }
                        if pressure != selection.pressure {
                            pressure = selection.pressure;
                            pending.push_back(HttpExecutionEvent::Pressure(pressure));
                        }
                        next_scan = Instant::now() + limits.idle_poll;
                        if let Some(claim) = selection.claim {
                            report.claimed = report.claimed.saturating_add(1);
                            let host = match SourceHost::from_source(&claim.source) {
                                Ok(host) => host,
                                Err(error) => {
                                    report.uncertain.push(claim.lease);
                                    report.fault = Some(HttpExecutionError::Request(
                                        RequestError::Operation(error),
                                    ));
                                    continue;
                                }
                            };
                            pool.workers[index].active = Some(Active {
                                lease: claim.lease,
                                host,
                                renewal_failed: false,
                                renewal_busy_reported: false,
                            });
                            #[cfg(test)]
                            if inject(Fault::Handoff) {
                                pool.workers[index].send.take();
                            }
                            let sent = pool.workers[index]
                                .send
                                .as_ref()
                                .is_some_and(|sender| sender.try_send(claim).is_ok());
                            if !sent {
                                report.fault = Some(HttpExecutionError::WorkerFailed);
                            }
                            #[cfg(test)]
                            if inject(Fault::Coordinator) {
                                panic!("synthetic HTTP coordinator failure");
                            }
                            next_scan = Instant::now();
                        }
                    }
                },
            }
            continue;
        }
        let can_scan = !closing
            && pending.is_empty()
            && output.0.capacity() > 0
            && pool.workers.iter().all(|worker| worker.ready)
            && pool.workers.iter().any(|worker| worker.active.is_none());
        tokio::select! {
            _=async {if let Some(signal)=interrupts.as_mut(){signal.recv().await}else{std::future::pending::<()>().await}},if !closing=>{report.interrupted=true;control.stop();},
            _=stop.changed(),if !closing=>{},
            value=received.recv()=>{
                match value {
                    Some(value)=>if let Err(error)=message(pool,value,&mut pending,report){report.fault.get_or_insert(error);},
                    None if !closing=>{report.fault.get_or_insert(HttpExecutionError::WorkerFailed);},
                    None=>{},
                }
                next_scan=Instant::now();
            },
            permit=output.0.reserve(),if !output.0.is_closed() && (!pending.is_empty() || (!closing && output.0.capacity()==0))=>{
                if let Ok(permit)=permit && let Some(value)=pending.pop_front(){permit.send(value);}
            },
            _=output.0.closed(),if !closing=>{},
            _=tokio::time::sleep_until(next_scan),if can_scan=>{},
            _=tokio::time::sleep_until(next_renew)=>{},
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    ClosedCompletion,
    Spawn(usize),
    Handoff,
    Coordinator,
    RenewBusy,
}
#[cfg(test)]
thread_local! { static FAULT:std::cell::Cell<Option<Fault>>=const {std::cell::Cell::new(None)}; }
#[cfg(test)]
fn inject(fault: Fault) -> bool {
    FAULT.with(|slot| {
        if slot.get() == Some(fault) {
            slot.set(None);
            true
        } else {
            false
        }
    })
}
#[cfg(test)]
#[path = "http_tests.rs"]
mod tests;
