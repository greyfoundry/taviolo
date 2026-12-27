# Joined native HTTP execution

`http::run_http` is trusted native composition on an owned blocking thread. It borrows the host's `LocalContent`, consumes a fresh idle `HttpSourceOwner` and returns only after native contexts and networking have joined. Keep the independent `StoreOwner` open until the borrowed content lifetime ends. Other native reads may use the same content capability. This interface adds no remote authentication or listener.

## Limits and useful work

`HttpExecutionLimits::new` accepts 1..256 native workers, independent `AcquisitionCapacity` ceilings, lease duration of at least 3 seconds, a 1..255 candidate window and monotonic idle polling within1..60 seconds. Worker count must fit the supplied content writer and source request capacities. These are explicit ceilings, not measured defaults or OS CPU/RAM/disk quotas. Independent privileged native callers can still contend for physical permits.

All created workers acknowledge readiness before the first selection. Each has one bounded handoff and one active lease. The same scoped OS contexts execute subsequent claims; one owned asynchronous source runtime multiplexes their HTTP requests. There is no process, runtime or timer per queued job or subscription. One native context remains busy through copying, sealing, readback, publication and commit, independently of transport request-capacity release.

Selection uses the existing finite cursor, current grants and single SQLite claim transaction only when an idle context and observation capacity exist. The run temporarily excludes original hosts of its active work, conservatively through native completion. This is not global DNS/redirect/domain enforcement or persisted rate limiting. Bad rows advance the cursor; empty, constrained and unsuccessful sweeps wait for configured polling rather than spinning. Source-key unavailability and never-admitted store queue pressure may be retried at that cadence. Uncertain delivery, unconfirmed closure and other global storage/state errors stop admission and drain.

## Renewal, observations and stop

The coordinator renews exact leases independently of blocking native work. A busy renewal is retried on subsequent renewal intervals; at most one busy diagnostic and one terminal renewal diagnostic are buffered per assignment. Lease expiry, backward clocks, lost grants or failed renewal never release physical resources or durable reservations. Transport's own authorization/renewal loop remains in place. Scheduling delays and a blocked database can still make a lease expire; that requires reconciliation.

`HttpExecutionOutput::channel` creates at most 256 queued observations. Its receiver supports the existing Tokio asynchronous or blocking receive interfaces. Full output pauses new claims while stop, completions and renewals remain serviced. Pending output is bounded by one scan batch, three observations per worker and two fixed diagnostics. Counters saturate and report operational observations.

`Finished` follows return from the native acquire call and closure of its native/request resources. A positive result is the existing verified `StoredAsset`. A negative result means the transfer stopped; it does **not** mark the durable job failed, retry it or free its reservation. Use the exact lease with the explicit native partial/prepared recovery APIs after observing the appropriate stopped boundary. Do not delete files or reset attempts because a message, timer or worker failed.

`HttpExecutionControl::stop` is sticky and safe to repeat. It closes admission, requests networking cancellation, closes worker handoffs, drains accepted work and joins native contexts before joining the source. Output closure also stops the run. Shutdown returns unsent observations in `HttpExecutionReport::undelivered`, plus at most one uncertain business outcome per worker after a panic or failed handoff. Already delivered observations belong to their consumer and may be lost; durable jobs/results remain authoritative. An expired lease or stopped run does not promise exactly-once remote effects.

An unavailable selection reply may follow commit without delivering its lease. Such an unidentified claim cannot appear in the report's known-lease list. Stop the run and inspect durable state through recovery; after acknowledged owner closure, prior-run native recovery can inspect surviving work under a new owner. Unconfirmed store closure requires process restart under the store contract. Never repeat claims blindly or treat an empty `uncertain` list as proof that no unknown commit exists.

Startup failure admits no work. A worker panic, corrupt/duplicate completion or failed handoff stops the run and preserves uncertainty. Coordinator unwind closes handoffs and stops the source before scoped joins. Native OS file I/O may block indefinitely; no timer certifies its termination and no blocking work is detached to manufacture a shutdown acknowledgement.

## Recovery and verification

Run `cargo test --locked -p taviolo-runtime --test http_execution` and the runtime execution unit tests. Controlled fixtures exercise real HTTP-to-native/offline verification, actual OS-context reuse, renewal beyond an original lease while writers and output are held, busy renewal recovery, source failure isolation, host deferral, retained-byte pressure across runs, output backpressure, startup/handoff/panic/duplicate failures and owned child termination/unwind. Process-kill recovery preserves partial bytes and charges until explicit reconciliation. Fixtures contact local endpoints only.

These tests do not establish hardware power-loss, NAS, full-disk or capacity guarantees. Subscription discovery, persisted source cooldowns/Retry-After orchestration, bounded automatic retries, fairness for mixed heavy jobs, physical quotas, adaptive resource control, unattended host composition and packaging remain subsequent work. Compare useful completions and eligible delay under real resource pressure before selecting scaling defaults or another runtime. See the [architecture decision](../../../../docs/src/content/docs/decisions/joined-http-execution.md).
