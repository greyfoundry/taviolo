# Joined native HTTP execution

`http::run_http` is trusted native composition on an owned blocking thread. It borrows the host's `LocalContent`, consumes a fresh idle `HttpSourceOwner` and returns only after native contexts and networking have joined. Keep the independent `StoreOwner` open until the borrowed content lifetime ends. Other native reads may use the same content capability. This interface adds no remote authentication or listener.

`HttpExecutionLimits::one_job` selects only one job with one context and returns after the attempt or explicit unavailability. It never falls back to global ready work. `with_process_signals` explicitly opts into process-wide Unix interrupt/termination or Windows CTRL-C/CTRL-BREAK listeners before claims; embedders normally retain their own signal owner. Registrations can outlive receiver drop. The [native CLI composition](../../../../crates/taviolo/README.md) uses these options for one-shot fetching.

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

The blocking native `cancel_http` helper composes the existing scoped durable cancellation operation and acknowledged store shutdown. It returns the actual job state without opening a source or native writer. Cancellation is a metadata request, not physical-stop evidence or permission to release reservations or remove partials. Current download grants still apply; source-key loss does not prevent the request. See the [native CLI commands](../../../taviolo/README.md#native-content-commands).

The native operator helpers retain `recover_http_partials` as terminal Fail retirement, add `retry_http_partials` for explicit nonnegative UTC eligibility, and expose `recover_prepared_assets` through the existing content authority. Batches remain bounded by cursor/limit. Retry checks current original grants and core cancellation/attempt limits; prepared recovery verifies prior effects without starting a source. Neither creates a second scheduler or deletes partials. See the [CLI recovery commands](../../../taviolo/README.md#native-content-commands) for output-loss, immutable retirement and operator boundaries.

`list_retained_partials` and `cleanup_retained_partial` use the same owned-store lifecycle for bounded retirement inspection and one explicitly selected native cleanup. They accept canonical stage IDs, restore no source credentials and delegate eligibility and physical effects to the existing content authority. Historical cleanup confirmation is replayable; it is not a measurement of reclaimed disk space.

Run `cargo test --locked -p taviolo-runtime --test http_execution` and the runtime execution unit tests. Controlled fixtures exercise real HTTP-to-native/offline verification, actual OS-context reuse, renewal beyond an original lease while writers and output are held, busy renewal recovery, source failure isolation, host deferral, retained-byte pressure across runs, output backpressure, startup/handoff/panic/duplicate failures and owned child termination/unwind. Process-kill recovery preserves partial bytes and charges until explicit reconciliation. Fixtures contact local endpoints only.

These tests do not establish hardware power-loss, NAS, full-disk or capacity guarantees. Subscription discovery, bounded automatic retries, fairness for mixed heavy jobs, physical quotas, adaptive resource control, unattended host composition and packaging remain subsequent work. Compare useful completions and eligible delay under real resource pressure before selecting scaling defaults or another runtime. See the [architecture decision](../../../../docs/src/content/docs/decisions/joined-http-execution.md).

Persisted [source cooldowns](../../../../docs/src/content/docs/decisions/persistent-source-cooldowns.md) defer candidates before claim and gate actual connections. The run reports `deferred_cooldowns`; these jobs consume no new attempts, transfer assignments, slots or byte reservations. Fixed contexts may still initialize at startup. Unknown feedback persistence stops admission and drains owned work while preserving business leases and partials. Local list/checked-clear wrappers use the same acknowledged store lifecycle and introduce no automatic retries.

`native::list_http_jobs` composes bounded scoped queue observation through the existing store and acknowledged owner shutdown. It exposes safe metadata pages without source-key access or transfer side effects; the [queue component](../persistence/acquisitions/README.md#scoped-queue-observation) defines live cursor/end semantics and fixed blocked records.

The blocking native cycle helpers open/replay, inspect, close and admit discovery HTTP items through the existing `owned` composition and StoreClient operations. They return only after acknowledged native shutdown. Metadata operations read no source; admission accepts an already typed bounded request and starts no transfer. Current grants and original tuple equality remain SDK rules. The CLI only parses/forms typed requests and displays metadata; it owns no duplicate cycle/budget policy.

The [focused native source consumers](native/README.md) register, find and inspect stable scoped identities through the same `owned` lifecycle and existing SDK. `DiscoverySourceIdentityInput` parses one strict document bounded to 8192 raw bytes into the existing exact namespace/identifier types. The CLI validates scalar grammar and document shape before configuration/state access, and metadata inspection reads no input. Successful metadata follows acknowledged owner shutdown; a failed output requires exact registration replay. These helpers create no source runtime, acquisition key, transfer or duplicate authority. Run `cargo test -p taviolo --test discovery_source_commands --locked --offline` and the source-input/native command unit tests.

The native alias consumers use that same acknowledged owner lifecycle for exact expected-head edits, current resolution and immutable historical inspection. A typed private name input remains separate from stable identity input while sharing the bounded JSON loader. Explicit unbinding preserves history and stable targets; unknown lookup creates no alias. Every read and replay requires current grants. The CLI shows safe reference/target/time/current/replay observations, never infers later effect authority or retargets pinned work. See the [alias commands](../../../taviolo/README.md#discovery-source-alias-commands) and `discovery_alias_commands` tests.

The native cycle-source consumers pin an existing scoped source and optional exact historical alias reference through the existing binding SDK. First attribution requires an empty open cycle; exact replay after admission/closure preserves original selection and time without changing charges or interval progress. Both CLI commands consume no stdin and output safe metadata only after acknowledged native closure. They add no alias resolution, source key or acquisition effect. See the [binding commands](../../../taviolo/README.md#cycle-source-binding-commands) and `discovery_cycle_source_commands` tests.

The native page consumers record one bounded immutable observation tuple and read exact history/current head through the same SDK/owner. A strict private input DTO validates zero through 256 unique ordered item observations within 65536 raw bytes; the shared parameterized reader retains the existing source/alias 8192-byte semantics. Metadata commands consume no stdin. Safe output after acknowledged close separates seen/eligibility from current original admission charges, including after cancellation, without publishing private keys. These consumers create no work/source/key/network effect, new persistence or duplicate authority. See the [page commands](../../../taviolo/README.md#discovery-page-observation-commands) and `discovery_page_commands` tests.

The native interval consumers edit exact policy revisions, inspect history/progress and commit/replay one existing core-selected due occurrence/cycle through the same owner/SDK. A strict private 8192-byte key DTO shares the existing reader, while inspect/plan commands read no stdin. Explicit revision/previous/cutoff and All/Latest policy stay unchanged by the CLI; tick 0 never becomes None. Current grants, original receipts and current cycle charges remain SDK authority. Output follows acknowledged close, including before a rejecting writer probes the root. No timer, profile/effect grant, source key or network is introduced. See the [interval commands](../../../taviolo/README.md#anchored-interval-schedule-commands) and `interval_schedule_commands` tests.

## Saved recurring media admission

`recurring::PendingFeedRun` is an owned blocking context borrowing the existing `StoreOwner`. It starts no HTTP reader or worker runtime. Explicit `PendingDrain` planning and its typed claim pin the original anchored occurrence; beginning freezes the native candidate window. `admit` uses original persisted representations and the existing canonical charge/HTTP queue. Media execution still belongs to `http::run_http` and native content authority.

`try_finish` returns no receipt while eligible work remains inside the original window and budget. Capacity refusal leaves that work open so a host can continue servicing the existing media executor and renew the run. Successful native drain is derived on the held connection and retained separately from HTTP observations and assets. `stop` closes further admission before requesting its original negative/cancelled result; a missing acknowledgement requires inspection/recovery. Drop attempts that same negative boundary. Every command completes synchronously before the next is accepted; no native work is detached. `reconcile_pending_feed_run` retains the existing exact-lease/prior-owner recovery contract and cannot retire a currently dispatched context by expiry.

`opds12_pending::PendingOpds12Run` applies the same blocking ownership pattern to retained original XML candidates. Distinct native planning and claims do not resolve or request the initial XML document. Each admission retains its original entry, explicit identity decision when present, selected link and finite HTTP intent through the canonical job and permanent charge transaction. A fixed-window drain receipt closes admission separately from actual HTTP execution and offline verification. Retry, cancellation, lease renewal, shared active capacity, dropped output and ended-owner reconciliation retain their existing native authorities; no new scheduler, thread, grant or provider history is created.

## Finite source observation composition

`source_observations::SourceObservationContext` borrows the native caller's
runtime, `StoreOwner` and `HttpSourceOwner` for reusable bounded feed, OPDS2 and
OPDS 1.2 observation pages. Each page selects only the explicit source's due
Observe records, applies current typed claims and returns original joined
observations or deferrals. Claim/read failures retain typed partial outcomes and
stop this instance without advancing beyond unattempted rows. Callback unwind
also leaves admission stopped. The existing owners retain cancellation, physical
shutdown and recovery; this context starts no worker or recurring timer and does
not run an unattended scheduler, infer eligibility or admit media jobs. Explicit
anchored plan methods compose the existing SDK with observation of that exact
original, retain an acknowledged plan on later failure and replay complete
receipts without new I/O. See its
[ownership contract](source_observations/README.md).

The `observe_original_*` methods resume one existing typed source-run handle
without a planning recipe or ready-page traversal. Cold completed originals
replay their retained receipts; other originals use the existing exact claim and
joined observation, with current grants, explicit feed eligibility and normal
capacity deferrals. They create no plan or media job and retain the same borrowed
owners, conservative halt and recovery responsibilities.

## Calendar planning observations

`calendar::BundledCalendarRules` resolves an explicit bundled IANA name, binds its exact TZif bytes and bundled release, and supplies pure civil observations to `taviolo-core::subscriptions::calendars`. It reads no system timezone, `TZ`/`TZDIR`, clock, filesystem database or network source. The core chooses gap/fold/catch-up behavior from typed observations; the adapter never substitutes the library's compatible/default policy.

Daily dates, selected weekdays in anchored weeks and requested days in anchored months derive from the original anchor. Monthly clamping cannot move later months off that anchor. The conservative finite upper tick uses bounded-offset civil arithmetic and logarithmic lookup; actual resolution work remains bounded by the caller's explicit slot budget. Unknown zones, changed rule bindings and unrepresentable dates/timestamps fail explicitly.

No store, timer, worker, listener, source fetch or calendar effect is started. These metadata pages do not adopt a schedule or advance durable history. The durable SDK described below adopts these observations separately; configured unattended orchestration remains an integration requirement.

`CalendarRulesSnapshotV1` retains the original canonical name, declared bundle release, content binding and complete TZif bytes. `snapshot_v1` exports that exact data; `from_snapshot_v1` validates its binding and restores it with Jiff's TZif parser, without looking up today's bundled/system rules. Release labels are bounded to 1–64 ASCII letters/digits/dot/underscore/hyphen, and TZif data to 1–65,536 bytes. A content binding identifies data, not its authority. Runtime must atomically retain the original snapshot with an adopted revision and enforce grants separately. These methods define no network document or native migration.

The native `revise_calendar_schedule`, `inspect_calendar_schedule` and `plan_next_calendar_cycle` wrappers compose the [durable calendar SDK](../persistence/acquisitions/cycles/README.md#durable-civil-calendar-decisions) with the existing owned store and acknowledged shutdown. Planning can retain an empty bounded page as durable progress; only a selected occurrence binds an empty cycle. This is explicit local composition, without a timer, provider fetch, calendar wire document or unattended dispatcher.

The crate-private calendar definition codec shares the existing format44 V1
civil document between desired configuration and adopted-policy decoding. It
retains the existing field order and numeric codes, the complete zone/rules
reference, explicit gap/fold/catch-up choices and the 4096-byte document ceiling.
The codec validates civil intent without loading rules, approximating a duration
or adopting a schedule. The persistence adapter separately requires the original
retained TZif snapshot and finite item budget through `CalendarPolicy::new`.
This extraction changes no stored format, native command or public wire contract;
calendar-capable profile/interest history remains the next integration step.
