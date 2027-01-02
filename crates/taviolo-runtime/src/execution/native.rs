//! Blocking native operator composition with explicit owners and no implicit grants.
mod browser_contract;
pub use browser_contract::{
    browser_admission_service_json_v1, browser_control_service_json_v1, browser_service_json_v1,
};
mod browser_host;
pub use browser_host::{
    BrowserHostComposition, BrowserHostError, BrowserHostSettings, serve_browser_until,
};
mod browser_operator;
pub use browser_operator::{BrowserOperatorError, serve_browser};
mod catalogue;
pub use catalogue::{
    NativeCatalogueError, find_catalogue_source_item, inspect_catalogue_item,
    inspect_catalogue_source_identity,
};
mod catalogue_protocol;
pub use catalogue_protocol::{
    find_catalogue_source_item_json_v1, inspect_catalogue_item_json_v1,
    inspect_catalogue_source_identity_json_v1,
};
mod discovery_aliases;
mod discovery_calendars;
mod discovery_cycle_sources;
mod discovery_intervals;
mod discovery_pages;
mod discovery_preference_protocol;
mod discovery_preferences;
pub use discovery_preference_protocol::{
    DiscoveryPreferenceExplanationContext, explain_discovery_preference_profile_json_v1,
};
mod discovery_profile_protocol;
pub use discovery_profile_protocol::{
    NativeDiscoveryProfileExplanationError, explain_discovery_profile_json_v1,
};
mod discovery_profiles;
mod discovery_sources;
mod queue_protocol;
mod recurring_interests;
mod source_configuration_protocol;
mod source_configurations;
pub use source_configuration_protocol::{
    inspect_feed_source_configuration_head_json_v1, inspect_feed_source_configuration_json_v1,
    inspect_opds2_source_configuration_head_json_v1, inspect_opds2_source_configuration_json_v1,
    inspect_opds12_source_configuration_head_json_v1, inspect_opds12_source_configuration_json_v1,
};
mod source_observation_root;
pub(crate) use queue_protocol::wire_observation as http_job_observation_v1;
pub(crate) use queue_protocol::wire_page as http_queue_page_v1;
pub use queue_protocol::{inspect_http_job_json_v1, list_http_jobs_json_v1};
mod source_plans;
mod source_runs;
use super::http::{
    HttpExecutionControl, HttpExecutionEvent, HttpExecutionLimits, HttpExecutionOutput, run_http,
};
use crate::{
    configuration::BootstrapConfig,
    content::{ContentError, LocalContent, StoredAsset, StoredAssetId},
    persistence::{
        acquisitions::{
            AcquisitionCapacity, AcquisitionError, AcquisitionId, AcquisitionKey,
            AcquisitionQueuePage, AcquisitionRecord, DiscoveryCycleId, DiscoveryCycleKey,
            DiscoveryCycleOpened, DiscoveryCycleRecord, DiscoveryHttpItem, DiscoveryItemAdmission,
            HttpAcquisitionRequest, SourceUri,
        },
        local_authority::{AuthorityError, ProvisionedScope},
        store::{RequestError, StoreError, StoreOwner},
    },
    sources::http::{
        HttpAcquisitionError, HttpDns, HttpError, HttpLimits, HttpSourceOwner, HttpTrust,
        NetworkPolicy, PinnedOrigin,
    },
};
pub use discovery_aliases::{
    DiscoverySourceAliasNameInput, inspect_discovery_source_alias, resolve_discovery_source_alias,
    revise_discovery_source_alias,
};
pub use discovery_calendars::{
    CalendarScheduleNameInput, inspect_calendar_schedule, plan_next_calendar_cycle,
    revise_calendar_schedule,
};
pub use discovery_cycle_sources::{bind_discovery_cycle_source, inspect_discovery_cycle_source};
pub use discovery_intervals::{
    IntervalScheduleNameInput, inspect_interval_schedule, plan_next_interval_cycle,
    revise_interval_schedule,
};
pub use discovery_pages::{
    DiscoveryPageObservationInput, inspect_discovery_page, inspect_discovery_page_head,
    record_discovery_page,
};
pub use discovery_profiles::{
    DiscoveryProfileDesiredInput, DiscoveryProfileExplanationInput, explain_discovery_profile,
    revise_discovery_profile,
};
pub use discovery_sources::{
    DiscoverySourceIdentityInput, find_discovery_source, inspect_discovery_source,
    register_discovery_source,
};
pub use recurring_interests::{
    CandidateOrder, InitialBackfill, NativeRecurringInterestError, RecurringInterestDesiredInput,
    RecurringInterestNameInput, find_recurring_interest, inspect_recurring_interest,
    revise_recurring_interest,
};
pub use source_configurations::{
    FeedSourceConfigurationDesiredInput, Opds2SourceConfigurationDesiredInput,
    Opds12SourceConfigurationDesiredInput, inspect_feed_source_configuration,
    inspect_feed_source_configuration_head, inspect_opds2_source_configuration,
    inspect_opds2_source_configuration_head, inspect_opds12_source_configuration,
    inspect_opds12_source_configuration_head, revise_feed_source_configuration,
    revise_opds2_source_configuration, revise_opds12_source_configuration,
};
pub use source_observation_root::with_source_observations;
pub use source_plans::{
    SourceRunMode, SourceRunPlanInput, bind_recurring_feed_schedule, bind_recurring_opds2_schedule,
    bind_recurring_opds12_schedule, inspect_recurring_feed_schedule,
    inspect_recurring_opds2_schedule, inspect_recurring_opds12_schedule,
    plan_next_recurring_feed_run, plan_next_recurring_opds2_run, plan_next_recurring_opds12_run,
};
pub use source_runs::{
    inspect_recurring_feed_run, inspect_recurring_feed_run_observation,
    inspect_recurring_opds2_run, inspect_recurring_opds2_run_observation,
    inspect_recurring_opds12_run, inspect_recurring_opds12_run_observation,
    list_ready_recurring_feed_runs, list_ready_recurring_opds2_runs,
    list_ready_recurring_opds12_runs,
};
use std::{
    fmt,
    io::{Read, Write},
    net::IpAddr,
    num::{NonZeroU8, NonZeroU16, NonZeroU32},
    time::Duration,
};
use taviolo_core::{jobs::JobState, security::Action};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeContentError {
    InvalidInput,
    InputTerminal,
    OutputTerminal,
    InvalidContext,
    Startup,
    RecoveryRequired,
    NotFound,
    Output,
    SourcePolicyOutput,
    Interrupted,
    Constrained(crate::persistence::acquisitions::SelectionPressure),
    Store(StoreError),
    Authority(RequestError<AuthorityError>),
    Request(RequestError<AcquisitionError>),
    Content(ContentError),
    Source(HttpError),
    Observation(super::source_observations::SourceObservationError),
    Execution(super::http::HttpExecutionError),
}
impl fmt::Display for NativeContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourcePolicyOutput => f.write_str("source policy output failed; inspect current revision before choosing another clear"),
            Self::InvalidInput => f.write_str("invalid native content input"),
            Self::InputTerminal => f.write_str("source input must come from piped stdin"),
            Self::OutputTerminal => f.write_str("asset bytes require piped stdout"),
            Self::InvalidContext => {
                f.write_str("native content commands require a blocking context")
            }
            Self::Startup => f.write_str("native content command startup failed"),
            Self::RecoveryRequired => {
                f.write_str("HTTP job requires explicit recovery; inspect its admitted ID")
            }
            Self::NotFound => f.write_str("native content record unavailable"),
            Self::Output => {
                f.write_str("native content output failed; inspect or replay the same request")
            }
            Self::Interrupted => {
                f.write_str("HTTP execution interrupted; partials and reservations preserved")
            }
            Self::Constrained(reason)=>match reason {
                crate::persistence::acquisitions::SelectionPressure::Slots=>f.write_str("HTTP execution active-attempt ceiling reached; inspect stopped work"),
                _=>f.write_str("HTTP execution temporary-byte ceiling reached; retained partials remain charged"),
            },
            Self::Store(error) => error.fmt(f),
            Self::Authority(error) => error.fmt(f),
            Self::Request(error) => error.fmt(f),
            Self::Content(error) => error.fmt(f),
            Self::Source(HttpError::HttpStatus {
                status,
                retry_after,
            }) => {
                write!(f, "HTTP source returned status {status}")?;
                if let Some(seconds) = retry_after {
                    write!(f, ", Retry-After {seconds} seconds")?;
                }
                Ok(())
            }
            Self::Source(error) => error.fmt(f),
            Self::Observation(error) => error.fmt(f),
            Self::Execution(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for NativeContentError {}

/// Trusted operator settings. A pin is separate from untrusted source input.
pub struct HttpFetchSettings {
    max_bytes: u64,
    max_temp: u64,
    policy: NetworkPolicy,
}
impl HttpFetchSettings {
    /// # Errors
    /// Requires positive representable file/aggregate bounds and a valid optional pin.
    pub fn new(
        max_bytes: u64,
        max_temp: u64,
        pin: Option<(&str, IpAddr)>,
    ) -> Result<Self, NativeContentError> {
        if max_bytes == 0 || max_temp < max_bytes || max_temp > i64::MAX as u64 {
            return Err(NativeContentError::InvalidInput);
        }
        let mut ports = vec![80, 443];
        let mut pins = Vec::new();
        if let Some((origin, address)) = pin {
            let binding =
                PinnedOrigin::new(origin, &[address]).map_err(NativeContentError::Source)?;
            let parsed = url::Url::parse(origin).map_err(|_| NativeContentError::InvalidInput)?;
            ports.push(
                parsed
                    .port_or_known_default()
                    .ok_or(NativeContentError::InvalidInput)?,
            );
            ports.sort_unstable();
            ports.dedup();
            pins.push(binding);
        }
        let policy = NetworkPolicy::new(&ports, pins).map_err(NativeContentError::Source)?;
        Ok(Self {
            max_bytes,
            max_temp,
            policy,
        })
    }
}
fn read_operator_document<T: serde::de::DeserializeOwned>(
    reader: impl Read,
) -> Result<T, NativeContentError> {
    read_bounded_operator_document::<T, 8192>(reader)
}

fn read_bounded_operator_document<T: serde::de::DeserializeOwned, const LIMIT: usize>(
    reader: impl Read,
) -> Result<T, NativeContentError> {
    let mut bytes = Vec::new();
    reader
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| NativeContentError::InvalidInput)?;
    if bytes.len() > LIMIT {
        return Err(NativeContentError::InvalidInput);
    }
    serde_json::from_slice(&bytes).map_err(|_| NativeContentError::InvalidInput)
}

fn owned<T>(
    config: &BootstrapConfig,
    operation: impl FnOnce(&StoreOwner, &tokio::runtime::Runtime) -> Result<T, NativeContentError>,
) -> Result<T, NativeContentError> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(NativeContentError::InvalidContext);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| NativeContentError::Startup)?;
    let owner = StoreOwner::open(
        config.state_root(),
        NonZeroU16::new(64).ok_or(NativeContentError::InvalidInput)?,
    )
    .map_err(NativeContentError::Store)?;
    let result = operation(&owner, &runtime);
    runtime
        .block_on(owner.shutdown())
        .map_err(NativeContentError::Store)?;
    result
}
/// Opens/replays one scoped logical-item cycle without starting a transfer.
///
/// # Errors
/// Requires current prepared state, exclusive ownership and current grants.
/// Returns only after acknowledged native closure; retry the same key/limit.
pub fn open_discovery_cycle(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    key: &DiscoveryCycleKey,
    limit: NonZeroU32,
) -> Result<DiscoveryCycleOpened, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().open_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                key,
                limit,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Reads own-scope cycle metadata without requiring source key material.
///
/// # Errors
/// Requires the current grant and acknowledged owner lifecycle.
pub fn inspect_discovery_cycle(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    id: DiscoveryCycleId,
) -> Result<Option<DiscoveryCycleRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().inspect_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                id,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Closes new item admission idempotently, without cancelling jobs/refunding.
///
/// # Errors
/// Requires current permission and an exact own-scope cycle.
pub fn close_discovery_cycle(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    id: DiscoveryCycleId,
) -> Result<DiscoveryCycleRecord, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().close_discovery_cycle(
                scope.principal,
                scope.library,
                true,
                id,
            ))
            .map_err(NativeContentError::Request)
    })
}
/// Atomically admits/replays an item through the existing owned SDK path.
/// The pending ceiling is trusted offline-operator input. Starts no transfer.
///
/// # Errors
/// Unknown output may follow commit; recover with the identical full tuple.
pub fn admit_discovery_http_item(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    item: DiscoveryHttpItem,
    max_pending: NonZeroU32,
) -> Result<DiscoveryItemAdmission, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().admit_discovery_http_item(
                scope.principal,
                scope.library,
                true,
                item,
                max_pending,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Explicit OS-authorized local administration; fetch never calls this for you.
pub fn set_download_grant(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    enabled: bool,
) -> Result<bool, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(async {
                if enabled {
                    owner
                        .client()
                        .grant_local_action(scope.principal, scope.library, Action::CreateJob)
                        .await
                } else {
                    owner
                        .client()
                        .revoke_local_grant(scope.principal, scope.library, Action::CreateJob)
                        .await
                }
            })
            .map_err(NativeContentError::Authority)
    })
}
/// Commits/replays one keyed target, prints its safe ID, then executes only it.
///
/// # Errors
/// Failed attempts/unknown output remain durable and require explicit recovery.
pub fn fetch_http(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    key: &AcquisitionKey,
    source: SourceUri,
    settings: HttpFetchSettings,
    output: &mut impl Write,
) -> Result<StoredAsset, NativeContentError> {
    owned(config, move |owner, runtime| {
        let admitted =
            runtime
                .block_on(owner.client().admit_http_acquisition(
                    scope.principal,
                    scope.library,
                    true,
                    key,
                    HttpAcquisitionRequest::new(source, settings.max_bytes, 3).map_err(
                        |error| NativeContentError::Request(RequestError::Operation(error)),
                    )?,
                    NonZeroU32::new(1024).ok_or(NativeContentError::InvalidInput)?,
                ))
                .map_err(NativeContentError::Request)?;
        writeln!(output, "HTTP job: {}", admitted.record.id.get())
            .and_then(|()| output.flush())
            .map_err(|_| NativeContentError::Output)?;
        let content = LocalContent::open(owner, NonZeroU16::MIN, NonZeroU16::MIN)
            .map_err(NativeContentError::Content)?;
        if admitted.record.snapshot.state == JobState::Completed {
            let asset = content
                .acquisition_result(scope.principal, scope.library, admitted.record.id, true)
                .map_err(NativeContentError::Content)?
                .ok_or(NativeContentError::NotFound)?;
            content
                .verify_asset(scope.principal, scope.library, asset.id, true)
                .map_err(NativeContentError::Content)?;
            return Ok(asset);
        }
        if !matches!(admitted.record.snapshot.state, JobState::Ready { .. }) {
            return Err(NativeContentError::RecoveryRequired);
        }
        let source = HttpSourceOwner::new(
            settings.policy,
            HttpTrust::bundled().map_err(NativeContentError::Source)?,
            HttpLimits::new(
                NonZeroU16::MIN,
                Duration::from_secs(15),
                Duration::from_secs(60),
                Duration::from_secs(86400),
                10,
            )
            .map_err(NativeContentError::Source)?,
            HttpDns::system(),
        )
        .map_err(NativeContentError::Source)?;
        let capacity = AcquisitionCapacity::new(NonZeroU16::MIN, settings.max_temp)
            .map_err(|error| NativeContentError::Request(RequestError::Operation(error)))?;
        let limits = HttpExecutionLimits::new(
            NonZeroU16::MIN,
            capacity,
            NonZeroU16::new(60).ok_or(NativeContentError::InvalidInput)?,
            NonZeroU8::MIN,
            Duration::from_secs(1),
        )
        .map_err(NativeContentError::Execution)?
        .one_job(admitted.record.id)
        .with_process_signals();
        let (output, mut events) = HttpExecutionOutput::channel(
            NonZeroU16::new(8).ok_or(NativeContentError::InvalidInput)?,
        )
        .map_err(NativeContentError::Execution)?;
        let report = run_http(
            &content,
            source,
            limits,
            &HttpExecutionControl::new(),
            output,
            true,
        );
        let mut observations = report.undelivered;
        while let Ok(event) = events.try_recv() {
            observations.push(event);
        }
        // A verified commit wins an interrupt race; a close/runtime fault still
        // remains explicit instead of presenting an unconfirmed run as healthy.
        for event in &observations {
            if let HttpExecutionEvent::Finished { lease, result } = event
                && lease.attempt().job.get() as u64 == admitted.record.id.get()
            {
                if let Some(error) = report.fault {
                    return Err(NativeContentError::Execution(error));
                }
                return result.map_err(|error| match error {
                    HttpAcquisitionError::Source(error) => {
                        if report.interrupted {
                            NativeContentError::Interrupted
                        } else {
                            NativeContentError::Source(error)
                        }
                    }
                    HttpAcquisitionError::Content(error) => NativeContentError::Content(error),
                });
            }
        }
        if report.interrupted {
            return Err(NativeContentError::Interrupted);
        }
        for event in observations {
            if let HttpExecutionEvent::Pressure(reason) = event
                && reason != crate::persistence::acquisitions::SelectionPressure::None
            {
                return Err(NativeContentError::Constrained(reason));
            }
            if let HttpExecutionEvent::AdmissionBlocked { error, .. } = event {
                return Err(NativeContentError::Request(RequestError::Operation(error)));
            }
        }
        Err(report
            .fault
            .map(NativeContentError::Execution)
            .unwrap_or(NativeContentError::RecoveryRequired))
    })
}

/// Explicit bounded retirement of stopped prior-run streaming attempts. Keeps bytes.
pub fn recover_http_partials(
    config: &BootstrapConfig,
    after: Option<AcquisitionId>,
    limit: NonZeroU8,
) -> Result<crate::content::PartialRecoveryBatch, NativeContentError> {
    retire_partials(
        config,
        after,
        limit,
        crate::content::PartialDisposition::Fail,
    )
}

/// Schedules an explicit retry of stopped prior-run streaming work. Keeps bytes.
/// This does not start networking or change a previously retired disposition.
///
/// # Errors
/// Rejects negative UTC timestamps before store access; individual blocked attempts
/// retain their state and conservative charges in the returned bounded batch.
pub fn retry_http_partials(
    config: &BootstrapConfig,
    after: Option<AcquisitionId>,
    limit: NonZeroU8,
    not_before: i64,
) -> Result<crate::content::PartialRecoveryBatch, NativeContentError> {
    if not_before < 0 {
        return Err(NativeContentError::InvalidInput);
    }
    retire_partials(
        config,
        after,
        limit,
        crate::content::PartialDisposition::RetryAt { not_before },
    )
}

fn retire_partials(
    config: &BootstrapConfig,
    after: Option<AcquisitionId>,
    limit: NonZeroU8,
    disposition: crate::content::PartialDisposition,
) -> Result<crate::content::PartialRecoveryBatch, NativeContentError> {
    owned(config, |owner, _| {
        let content = LocalContent::open(owner, NonZeroU16::MIN, NonZeroU16::MIN)
            .map_err(NativeContentError::Content)?;
        content
            .recover_partials(after, limit, disposition)
            .map_err(NativeContentError::Content)
    })
}

/// Verifies and commits a bounded batch of prior prepared native results.
/// No source input, download grant or network request is created by this operation.
///
/// # Errors
/// Unsafe, corrupt or unavailable files remain blocked and recoverable; output can
/// be lost after a commit, so inspect original jobs or replay their original keys.
pub fn recover_prepared_assets(
    config: &BootstrapConfig,
    after: Option<AcquisitionId>,
    limit: NonZeroU8,
) -> Result<crate::content::RecoveryBatch, NativeContentError> {
    owned(config, |owner, _| {
        let content = LocalContent::open(owner, NonZeroU16::MIN, NonZeroU16::MIN)
            .map_err(NativeContentError::Content)?;
        content
            .recover_prepared(after, limit)
            .map_err(NativeContentError::Content)
    })
}

/// Inspects bounded immutable partial history; no filesystem presence is implied.
///
/// # Errors
/// Invalid roots, records and unknown/foreign cursors are refused without fallback.
pub fn list_retained_partials(
    config: &BootstrapConfig,
    after: Option<crate::content::RetiredStageId>,
    limit: NonZeroU8,
) -> Result<crate::content::RetiredPartialBatch, NativeContentError> {
    owned(config, |owner, _| {
        let content = LocalContent::open(owner, NonZeroU16::MIN, NonZeroU16::MIN)
            .map_err(NativeContentError::Content)?;
        content
            .retired_partials(after, limit)
            .map_err(NativeContentError::Content)
    })
}

/// Explicitly cleans one operator-selected retired stage using native stop proof.
///
/// # Errors
/// Active/prepared/completed/foreign or unsafe targets are preserved. Output can
/// be lost after confirmation; replay the same selector, never a replacement path.
pub fn cleanup_retained_partial(
    config: &BootstrapConfig,
    id: crate::content::RetiredStageId,
) -> Result<crate::content::PartialCleanup, NativeContentError> {
    owned(config, |owner, _| {
        let content = LocalContent::open(owner, NonZeroU16::MIN, NonZeroU16::MIN)
            .map_err(NativeContentError::Content)?;
        content
            .cleanup_retired_partial(id)
            .map_err(NativeContentError::Content)
    })
}
/// Lists bounded installation-owned source policy metadata without source keys.
///
/// # Errors
/// Unknown/foreign cursors, incompatible state and unconfirmed closure are refused.
pub fn list_source_cooldowns(
    config: &BootstrapConfig,
    after: Option<crate::persistence::acquisitions::SourceCooldownId>,
    limit: NonZeroU8,
) -> Result<crate::persistence::acquisitions::SourceCooldownBatch, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().list_source_cooldowns(after, limit))
            .map_err(NativeContentError::Request)
    })
}
/// Clears exactly the selected current policy revision, changing no job or bytes.
///
/// # Errors
/// A stale revision conflicts. After output loss inspect current state before
/// choosing a new revision; a later response can impose another cooldown.
pub fn clear_source_cooldown(
    config: &BootstrapConfig,
    id: crate::persistence::acquisitions::SourceCooldownId,
    expected: u64,
) -> Result<crate::persistence::acquisitions::SourceCooldownMetadata, NativeContentError> {
    if expected == 0 || expected >= i64::MAX as u64 {
        return Err(NativeContentError::InvalidInput);
    }
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().clear_source_cooldown(id, expected))
            .map_err(NativeContentError::Request)
    })
}
pub fn inspect_http(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    job: AcquisitionId,
) -> Result<Option<AcquisitionRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(
                owner
                    .client()
                    .inspect_acquisition(scope.principal, scope.library, true, job),
            )
            .map_err(NativeContentError::Request)
    })
}
/// Lists bounded scoped metadata through the sole store owner, without source
/// access or transfer side effects. See the store page's live cursor semantics.
///
/// # Errors
/// Requires prepared current state, exclusive root ownership, the current
/// download grant and acknowledged final owner shutdown.
pub fn list_http_jobs(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    after: Option<AcquisitionId>,
    limit: NonZeroU8,
) -> Result<AcquisitionQueuePage, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(owner.client().list_http_acquisitions(
                scope.principal,
                scope.library,
                true,
                after,
                limit,
            ))
            .map_err(NativeContentError::Request)
    })
}

/// Requests cancellation through the existing durable job policy.
/// This acknowledges metadata only, not physical stop or released reservations.
///
/// # Errors
/// Requires the current own-scope download grant and acknowledged store closure.
/// Missing source keys do not prevent cancellation; no networking is started.
pub fn cancel_http(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    job: AcquisitionId,
) -> Result<Option<AcquisitionRecord>, NativeContentError> {
    owned(config, |owner, runtime| {
        runtime
            .block_on(
                owner
                    .client()
                    .cancel_acquisition(scope.principal, scope.library, true, job),
            )
            .map_err(NativeContentError::Request)
    })
}
pub fn verify_asset(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    asset: StoredAssetId,
) -> Result<StoredAsset, NativeContentError> {
    owned(config, |owner, _| {
        let content = LocalContent::open(owner, NonZeroU16::MIN, NonZeroU16::MIN)
            .map_err(NativeContentError::Content)?;
        Ok(content
            .verify_asset(scope.principal, scope.library, asset, true)
            .map_err(NativeContentError::Content)?
            .asset)
    })
}
pub fn read_asset(
    config: &BootstrapConfig,
    scope: ProvisionedScope,
    asset: StoredAssetId,
    output: &mut impl Write,
) -> Result<(), NativeContentError> {
    owned(config, |owner, _| {
        let content = LocalContent::open(owner, NonZeroU16::MIN, NonZeroU16::MIN)
            .map_err(NativeContentError::Content)?;
        content
            .verify_asset(scope.principal, scope.library, asset, true)
            .map_err(NativeContentError::Content)?;
        let mut reader = content
            .open_asset(scope.principal, scope.library, asset, true)
            .map_err(NativeContentError::Content)?;
        while let Some(chunk) = reader.next_chunk().map_err(NativeContentError::Content)? {
            output
                .write_all(chunk.bytes())
                .map_err(|_| NativeContentError::Output)?;
        }
        output.flush().map_err(|_| NativeContentError::Output)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negative_retry_time_is_rejected_before_opening_or_creating_state() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("absent-state");
        let path = directory.path().join("operator.json");
        std::fs::write(
            &path,
            serde_json::to_vec(
                &serde_json::json!({"schema_version":1,"state_root":root,"max_parallelism":1}),
            )
            .unwrap(),
        )
        .unwrap();
        let config = BootstrapConfig::from_file(&path).unwrap();
        assert!(matches!(
            retry_http_partials(&config, None, NonZeroU8::MIN, -1),
            Err(NativeContentError::InvalidInput)
        ));
        assert!(!root.exists());
    }
}
