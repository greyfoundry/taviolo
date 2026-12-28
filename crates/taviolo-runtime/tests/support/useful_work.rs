use super::fixture::{Fixture, Reply, response};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use std::time::{Duration, Instant};
use taviolo_core::security::Action;
use taviolo_runtime::{
    content::{LocalContent, StoredAsset},
    execution::http::{
        HttpExecutionControl, HttpExecutionEvent, HttpExecutionLimits, HttpExecutionOutput,
        HttpExecutionReport, run_http,
    },
    persistence::{
        StateAuthority,
        acquisitions::{
            AcquisitionCapacity, AcquisitionId, AcquisitionKey, HttpAcquisitionRequest, SourceUri,
        },
        local_authority::{ProvisioningKey, provision_local_scope},
        store::StoreOwner,
    },
    sources::http::{HttpDns, HttpLimits, HttpSourceOwner, HttpTrust, NetworkPolicy, PinnedOrigin},
};

const PAYLOAD_BYTES: usize = 16384;
const SLOTS: u16 = 4;
const OUTPUT_CAPACITY: u16 = 8;

fn number(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap()
}
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}
struct StopOnDrop(HttpExecutionControl);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

#[derive(Clone, Copy, serde::Serialize)]
pub struct Case {
    pub native: u16,
    pub network: u16,
    pub jobs: u16,
    pub delay_ms: u64,
}

pub fn run_case(case: Case) -> Result<serde_json::Value, &'static str> {
    if !(1..=SLOTS).contains(&case.native)
        || !(case.native..=SLOTS).contains(&case.network)
        || !(1..=64).contains(&case.jobs)
        || case.delay_ms > 1000
    {
        return Err("invalid or overcommitted measurement configuration");
    }
    let total_started = Instant::now();
    let resources_before = process_sample();
    let root = tempfile::tempdir().unwrap();
    let scope = provision_local_scope(root.path(), &ProvisioningKey::parse("measurement").unwrap())
        .unwrap();
    let owner = StoreOwner::open(root.path(), number(128)).unwrap();
    for action in [Action::CreateJob, Action::ReadCatalogue] {
        block_on(
            owner
                .client()
                .grant_local_action(scope.principal, scope.library, action),
        )
        .unwrap();
    }
    let fixture = Fixture::with_delay(
        move |request| {
            let path = request.split(|&b| b == b' ').nth(1).unwrap();
            let index: u8 = std::str::from_utf8(path)
                .unwrap()
                .strip_prefix("/job-")
                .unwrap()
                .parse()
                .unwrap();
            assert!(u16::from(index) < case.jobs);
            Reply::Raw(response(200, "", &vec![index; PAYLOAD_BYTES]))
        },
        Duration::from_millis(case.delay_ms),
    );
    let mut jobs = BTreeMap::new();
    for index in 0..case.jobs {
        let started = Instant::now();
        let job = block_on(
            owner.client().admit_http_acquisition(
                scope.principal,
                scope.library,
                true,
                &AcquisitionKey::parse(&format!("measurement-{index}")).unwrap(),
                HttpAcquisitionRequest::new(
                    SourceUri::from_owned(format!(
                        "http://host-{}.test:{}/job-{index}",
                        index % 4,
                        fixture.address.port()
                    ))
                    .unwrap(),
                    PAYLOAD_BYTES as u64,
                    1,
                )
                .unwrap(),
                NonZeroU32::new(64).unwrap(),
            ),
        )
        .unwrap()
        .record
        .id;
        jobs.insert(job.get(), (index as u8, started));
    }
    let admission_ms = total_started.elapsed().as_secs_f64() * 1000.0;
    let content = LocalContent::open(&owner, number(SLOTS), number(1)).unwrap();
    let pins = (0..4)
        .map(|host| {
            PinnedOrigin::new(
                &format!("http://host-{host}.test:{}", fixture.address.port()),
                &[fixture.address.ip()],
            )
            .unwrap()
        })
        .collect();
    let source = HttpSourceOwner::new(
        NetworkPolicy::new(&[fixture.address.port()], pins).unwrap(),
        HttpTrust::bundled().unwrap(),
        HttpLimits::new(
            number(case.network),
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_secs(5),
            0,
        )
        .unwrap(),
        HttpDns::system(),
    )
    .unwrap();
    let limits = HttpExecutionLimits::new(
        number(case.native),
        AcquisitionCapacity::new(number(SLOTS), u64::from(SLOTS) * PAYLOAD_BYTES as u64).unwrap(),
        number(10),
        NonZeroU8::new(64).unwrap(),
        Duration::from_secs(1),
    )
    .unwrap();
    let control = HttpExecutionControl::new();
    let (output, mut events) = HttpExecutionOutput::channel(number(OUTPUT_CAPACITY)).unwrap();
    let mut seen = Observations::new(&jobs.keys().copied().collect::<Vec<_>>(), case.native);
    let mut assets = BTreeMap::new();
    let mut violations = BTreeSet::new();
    let mut completed = 0;
    let execution_started = Instant::now();
    let deadline = execution_started + Duration::from_secs(15);
    let report = std::thread::scope(|threads| {
        let _stop = StopOnDrop(control.clone());
        let execution =
            threads.spawn(|| run_http(&content, source, limits, &control, output, true));
        while completed < usize::from(case.jobs) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let event = block_on(async { tokio::time::timeout(remaining, events.recv()).await });
            match event {
                Ok(Some(event)) => observe(
                    event,
                    &jobs,
                    &mut seen,
                    &mut assets,
                    &mut violations,
                    &mut completed,
                ),
                _ => {
                    violations.insert("event deadline or output loss");
                    break;
                }
            }
        }
        control.stop();
        execution.join().unwrap()
    });
    while let Ok(event) = events.try_recv() {
        observe(
            event,
            &jobs,
            &mut seen,
            &mut assets,
            &mut violations,
            &mut completed,
        );
    }
    let execution_seconds = execution_started.elapsed().as_secs_f64();
    let requests = fixture.requests().len();
    fixture.close();
    let native_verification_started = Instant::now();
    let mut verified_bytes = 0u64;
    let mut native_verified = BTreeSet::new();
    for (&job, &asset) in &assets {
        let Some(&(index, _)) = jobs.get(&job) else {
            continue;
        };
        let proof = (|| {
            let catalogue = content
                .acquisition_result(
                    scope.principal,
                    scope.library,
                    AcquisitionId::from_u64(job).unwrap(),
                    true,
                )
                .ok()??;
            if catalogue != asset {
                return None;
            }
            let mut read = content
                .open_asset(scope.principal, scope.library, asset.id, true)
                .ok()?;
            let mut bytes = Vec::new();
            while let Some(chunk) = read.next_chunk().ok()? {
                bytes.extend_from_slice(chunk.bytes());
                if bytes.len() > PAYLOAD_BYTES {
                    return None;
                }
            }
            drop(read);
            if bytes != vec![index; PAYLOAD_BYTES] {
                return None;
            }
            let verified = content
                .verify_asset(scope.principal, scope.library, asset.id, true)
                .ok()?;
            (verified.asset.sha256 == asset.sha256 && asset.byte_length == PAYLOAD_BYTES as u64)
                .then_some(())
        })();
        if proof.is_some() {
            native_verified.insert(job);
        } else {
            violations.insert("native integrity verification failed");
        }
    }
    let native_verification_ms = native_verification_started.elapsed().as_secs_f64() * 1000.0;
    drop(content);
    let store_closed = block_on(owner.shutdown()).is_ok();
    if !store_closed {
        violations.insert("store closure was not acknowledged");
    }
    // Re-acquiring the same native authority proves the execution/store owners
    // released this fixture root. Keep it held throughout the offline proof.
    let verification_authority = if store_closed {
        StateAuthority::try_acquire(root.path()).ok()
    } else {
        None
    };
    if verification_authority.is_none() {
        violations.insert("offline verification authority was not acquired");
    }
    let verification_started = Instant::now();
    for (&job, &asset) in &assets {
        let proof = (|| {
            if verification_authority.is_none() || !native_verified.contains(&job) {
                return None;
            }
            let &(index, _) = jobs.get(&job)?;
            let digest = asset
                .sha256
                .iter()
                .map(|value| format!("{value:02x}"))
                .collect::<String>();
            // This is the existing fresh owned synthetic store, never an input
            // pathname or a replacement production content API.
            let file =
                std::fs::File::open(root.path().join("content-v1/objects").join(digest)).ok()?;
            let mut bytes = Vec::with_capacity(PAYLOAD_BYTES + 1);
            file.take(PAYLOAD_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            (bytes == vec![index; PAYLOAD_BYTES]
                && asset.byte_length == PAYLOAD_BYTES as u64
                && Sha256::digest(&bytes).as_slice() == asset.sha256)
                .then_some(())
        })();
        if proof.is_some() {
            seen.verified(job);
            verified_bytes += asset.byte_length;
        } else {
            violations.insert("offline integrity verification failed");
        }
    }
    let verification_ms = verification_started.elapsed().as_secs_f64() * 1000.0;
    if requests != usize::from(case.jobs) {
        violations.insert("unexpected request count");
    }
    let summary = seen.summarize(Some(&report));
    if let Err(reason) = summary.as_ref() {
        violations.insert(*reason);
    }
    let useful = verified_bytes / PAYLOAD_BYTES as u64;
    let elapsed_seconds = total_started.elapsed().as_secs_f64();
    Ok(serde_json::json!({
        "schema": 1,
        "configuration": case,
        "limits": {"durable_slots": SLOTS, "native_writers": SLOTS, "readers": 1,
            "reserved_bytes": u64::from(SLOTS) * PAYLOAD_BYTES as u64,
            "payload_bytes_per_job": PAYLOAD_BYTES, "origins": 4, "output_capacity": OUTPUT_CAPACITY,
            "lease_seconds": 10, "scan_limit": 64, "idle_poll_ms": 1000, "event_deadline_seconds": 15,
            "http_phase_seconds": 2, "http_idle_seconds": 2, "http_total_seconds": 5, "redirects": 0},
        "valid": violations.is_empty(), "violations": violations,
        "useful": useful, "offline_verified_bytes": verified_bytes,
        "network_requests": requests, "source_stopped_before_verification": true, "store_closed": store_closed,
        "store_closed_before_offline_verification": store_closed,
        "verification_exclusive_authority": verification_authority.is_some(),
        "execution": {"workers_started": report.workers_started, "claimed": report.claimed,
            "stored": report.stored, "failed": report.failed, "scans": report.scans, "examined": report.examined,
            "deferred_hosts": report.deferred_hosts, "deferred_cooldowns": report.deferred_cooldowns,
            "deferred_bytes": report.deferred_bytes, "uncertain": report.uncertain.len(),
            "undelivered": report.undelivered.len(), "fault": report.fault.is_some()},
        "setup_and_admission_ms": admission_ms, "execution_seconds": execution_seconds,
        "native_verification_ms": native_verification_ms,
        "offline_verification_ms": verification_ms, "total_seconds": elapsed_seconds,
        "verified_work_per_execution_second": (violations.is_empty()).then_some(useful as f64 / execution_seconds),
        "verified_work_per_total_second": (violations.is_empty()).then_some(useful as f64 / elapsed_seconds),
        "successful_admission_to_finished_ms": summary.ok().and_then(|s| s.end_to_end_ms),
        "eligible_wait_ms": null, "stage_service_ms": null,
        "unavailable": {"eligible_wait_and_stage_service": "no precise eligibility, claim or stage-start event",
            "db_contention_wal_and_retained_bytes": "not exposed by this observer; aggregate deferral counts are separate",
            "observer_overhead": "included in wall times; process sampling cost is recorded separately"},
        "process_before": resources_before, "process_after": process_sample(),
    }))
}

fn observe(
    event: HttpExecutionEvent,
    jobs: &BTreeMap<u64, (u8, Instant)>,
    seen: &mut Observations,
    assets: &mut BTreeMap<u64, StoredAsset>,
    violations: &mut BTreeSet<&'static str>,
    completed: &mut usize,
) {
    match event {
        HttpExecutionEvent::Finished { lease, result } => {
            let job = lease.attempt().job.get() as u64;
            let elapsed = jobs
                .get(&job)
                .map(|&(_, started)| started.elapsed())
                .unwrap_or_default();
            seen.finished(job, result.is_ok(), elapsed);
            *completed += 1;
            if let Ok(asset) = result {
                assets.insert(job, asset);
            }
        }
        HttpExecutionEvent::Pressure(_) => {}
        _ => {
            violations.insert("blocked or failed execution observation");
        }
    }
}

fn process_sample() -> serde_json::Value {
    let started = Instant::now();
    let status = std::fs::read_to_string("/proc/self/status").ok();
    let kib = |key: &str| {
        status
            .as_ref()
            .and_then(|s| s.lines().find_map(|line| line.strip_prefix(key)))
            .and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok())
    };
    let stat = std::fs::read_to_string("/proc/self/stat").ok();
    let cpu_ticks = stat.and_then(|s| {
        let fields = s.rsplit_once(')')?.1.split_whitespace().collect::<Vec<_>>();
        Some(fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?)
    });
    serde_json::json!({"rss_kib": kib("VmRSS:"), "process_high_water_rss_kib": kib("VmHWM:"),
        "cpu_ticks": cpu_ticks, "sample_ms": started.elapsed().as_secs_f64() * 1000.0,
        "scope": "whole-process snapshots; high water is since process start, not a per-case peak",
        "unavailable_reason": status.is_none().then_some("Linux proc resource samples unavailable")})
}

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub useful: usize,
    pub failed: usize,
    pub end_to_end_ms: Option<[f64; 3]>,
}

pub struct Observations {
    expected: BTreeSet<u64>,
    finished: BTreeMap<u64, (bool, Duration)>,
    verified: BTreeSet<u64>,
    workers: u16,
    invalid: bool,
}
impl Observations {
    pub fn new(jobs: &[u64], workers: u16) -> Self {
        Self {
            expected: jobs.iter().copied().collect(),
            finished: BTreeMap::new(),
            verified: BTreeSet::new(),
            workers,
            invalid: jobs.is_empty()
                || jobs.len() > 64
                || jobs.contains(&0)
                || jobs.iter().copied().collect::<BTreeSet<_>>().len() != jobs.len()
                || !(1..=4).contains(&workers),
        }
    }
    pub fn finished(&mut self, job: u64, success: bool, elapsed: Duration) {
        if !self.expected.contains(&job) || self.finished.insert(job, (success, elapsed)).is_some()
        {
            self.invalid = true;
        }
    }
    pub fn verified(&mut self, job: u64) {
        if !self.verified.insert(job) {
            self.invalid = true;
        }
    }
    pub fn summarize(&self, report: Option<&HttpExecutionReport>) -> Result<Summary, &'static str> {
        let report = report.ok_or("execution join was not acknowledged")?;
        if self.invalid || self.finished.keys().copied().collect::<BTreeSet<_>>() != self.expected {
            return Err("duplicate, unknown or missing completion");
        }
        let successful = self
            .finished
            .iter()
            .filter_map(|(&job, &(success, _))| success.then_some(job))
            .collect::<BTreeSet<_>>();
        if self.verified != successful {
            return Err("offline verification does not match successful completions");
        }
        let useful = successful.len();
        let failed = self.finished.len() - useful;
        if report.workers_started != self.workers
            || report.claimed != self.expected.len() as u64
            || report.stored != useful as u64
            || report.failed != failed as u64
            || report.interrupted
            || report.fault.is_some()
            || !report.uncertain.is_empty()
            || !report.undelivered.is_empty()
        {
            return Err("inconsistent or incomplete execution report");
        }
        let mut times = self
            .finished
            .values()
            .filter_map(|&(success, elapsed)| success.then_some(elapsed))
            .collect::<Vec<_>>();
        times.sort_unstable();
        let end_to_end_ms = (!times.is_empty()).then(|| {
            [50usize, 95, 99].map(|percent| {
                times[(times.len() * percent).div_ceil(100) - 1].as_secs_f64() * 1000.0
            })
        });
        Ok(Summary {
            useful,
            failed,
            end_to_end_ms,
        })
    }
}
