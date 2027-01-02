# Blocking local operator composition

This directory holds focused consumers of the existing native store APIs.
For finite stateful operations, the parent `owned` lifecycle retains the single authoritative `StoreOwner`
through operation completion and acknowledged shutdown. The explicit browser host
below composes that same ownership order around the existing listener lifecycle.

`discovery_sources.rs` accepts bounded exact identity input and composes stable
source registration, lookup and inspection. It starts no source effects, opens
no source key and creates no alternative persistence or permission boundary.
The identity fields are trusted local operator input, not a stable wire format;
callers must keep them out of diagnostics and expose only selected metadata.

## Catalogue inspection

`find_catalogue_source_item`, `inspect_catalogue_item` and
`inspect_catalogue_source_identity` consume the existing typed catalogue readers
through that same `owned` lifecycle. Trusted native callers supply the local
scope and typed source/item/identity handles. The store retains its current
`CreateJob` grant requirement; these readers confer no permission for a later
operation. Each result is returned after acknowledged store closure.

The existing logical item, provider identity and source provenance remain
distinct. Finding a canonical identity through another source can return that
item with `provenance: None`; lookup creates no observation by that source.
Unknown/foreign records remain `None`. `NativeCatalogueError::Request` preserves
the original catalogue request error after closure, while `Native` carries
startup/context/closure failures and retains closure-error precedence.

Results are the trusted Rust SDK records, including the provider identifier's
redacted Debug and explicit private getter. Wire consumers and diagnostics must
select an appropriate metadata projection. These exact metadata readers register
no item, open no source key and assert no capture, custody or offline availability.

`catalogue_protocol.rs` provides `inspect_catalogue_item_json_v1`,
`inspect_catalogue_source_identity_json_v1` and `find_catalogue_source_item_json_v1`
through these same readers. Serialization follows acknowledged closure; current
request/native errors retain their categories and missing/foreign records remain
`None`. The independent API crate supplies the draft response types and separate
component document. JSON contains only local IDs/linkage and signed registration
times as decimal strings, version `1`, and an explicit optional provenance member.
Provider namespaces/identifiers and principal/library inventory are omitted.
Null provenance preserves the original source-specific observation. These local
handles have no provider-identity or restore portability promise. No HTTP route,
client, registration or content-availability assertion is introduced.

## Other discovery metadata consumers

`discovery_aliases.rs` consumes the existing exact alias revision, current lookup
and historical inspection APIs. Identity and alias name types remain distinct.
Both input DTOs use the parent's private `read_operator_document` loader, which
retains the 8193rd-byte sentinel before the 8192-byte document bound is accepted.
Typed SDK operations own target scope, current grants, CAS and immutable history;
operator consumers add no alias policy, implicit registration or effect routing.

`discovery_cycle_sources.rs` exposes immutable cycle-source binding and inspection through the same owner and current SDK grants. Its typed input carries an existing source and optional exact historical alias reference, never a name to resolve. Metadata replay preserves original binding after later work or alias changes, without opening a key or changing admission/interval state. Both CLI consumers read no stdin.

`discovery_pages.rs` composes the existing record/history/head SDK and carries exact noncredential observations in a typed private DTO. Its strict 65536-byte/256-unique-item parser uses the private parameterized document loader; source/alias callers keep their 8192-byte adapter and extra-byte sentinel. Metadata operations read no stdin. Current original admission joins remain distinct from immutable eligibility observations; output contains only safe local metadata after close. No page/item keys, provider tokens, source addresses, new queue or effect authority are added.

`discovery_intervals.rs` consumes exact anchored policy revision/inspection and one due occurrence/cycle through the existing interval SDK. Its private key DTO uses the strict 8192-byte reader; metadata/planning consume no stdin. Callers supply explicit policy and the exact same-reference predecessor/cutoff, without a current-head/clock substitution. Current grants and original receipt recovery remain SDK rules. These consumers add no timer, independent planner, source/job/key/network effect or profile execution authority.

`recurring_interests.rs` carries exact private interest keys and complete desired
revision input through the same acknowledged owner lifecycle. Profile selection
requires its explicit existing key and immutable revision; omitted discovery
fields inherit, while disabled backfill is a distinct explicit preference. The
native wrappers preserve the original typed SDK request error after successful
closure, separately from startup/close failures. The existing copyable content
error type and all other consumers retain their established behavior. These
metadata operations plan no occurrence and start no source, timer or acquisition.

Discovery-profile input and current explanation share the strict private discovery grammar with recurring interests. The desired reader retains the exact optional parent and sparse fields; explanation requires explicit defaults/bounds and takes its parallelism ceiling from the validated bootstrap. The facade delegates directly to the established acknowledged `local_profiles` root SDK rather than opening a second owner. It preserves original schema1/2/3 identities, retries and bounded lineage, and creates no source effect or execution authority.

## Declared source configuration consumers

`source_configurations` provides strict private desired inputs and acknowledged
revision, exact metadata and current-head functions for feed, OPDS2 JSON and
OPDS 1.2 XML configuration. Each input includes its document address and every
family-specific parser ceiling. Existing typed constructors validate those
ceilings; the native consumer supplies no defaults. Raw input, including trailing
whitespace, is bounded to 8192 bytes. Debug and error output omit the address.

All operations use the established `owned` lifecycle and scoped `StoreClient`.
Metadata does not resolve the private body. A desired revision only declares
future input; it starts no request, observation, schedule or media job. Original
predecessor/body retries retain their original revision and limits after later
edits, while `current` and `replayed` report their present SDK meanings. Owner
shutdown is acknowledged before the CLI prints any copied observation.

`source_configuration_protocol.rs` adds the six
`inspect_{feed,opds2,opds12}_source_configuration{,_head}_json_v1` projections.
Each calls the existing exact or head reader first and serializes only after its
acknowledged close. Original native/request errors and optional missing/foreign
records retain their meanings. Serialization uses the existing fixed output
category; no partial JSON is returned on error.

The draft v1 response identifies the family, exact source/revision and recorded
time as decimal strings, current-at-read flag and all five feed, six OPDS2 or
eight OPDS1.2 parser ceilings. These ceilings do not become discovery budgets,
transfer limits or storage quotas. Historical reads can report `current: false`;
neither an exact revision nor a current head grants future execution permission.
Private configured locations, source keys and principal/library fields are not
projected or resolved. No route, client, revision write or source effect is added.

### Configured-source run metadata

The six `inspect_recurring_*_run` / `inspect_recurring_*_run_observation`
functions copy the existing typed feed/OPDS2/OPDS1.2 SDK results through the same
acknowledged `owned` lifecycle. Scope, current grants, original references and
compatible-state validation remain SDK responsibilities. They start no claim,
network request or worker and do not resolve document addresses. Current run
state is distinct from the original complete bounded observation receipt.

The three `list_ready_recurring_*_runs` functions carry the existing typed bounded
queries and live cursors through that same acknowledged owner. Callers provide
the source, observe or pending-drain mode, due cutoff and finite page limit.
Pages retain original run records in due-time/ID order; cursors remain bound to
the same source, mode and cutoff across cold owner reopen. A due row does not
establish fresh execution eligibility or reserve capacity, and a live traversal
is not a snapshot. No run is planned, claimed or observed by listing it.

## Explicit source occurrence adoption

`SourceRunPlanInput` reads one bounded complete recipe, with required original
schedule/predecessor/configuration/alias choices, interest revision, attempt
ceiling and current caller preferences. It shares the established discovery
policy/patch grammar and derives the operator ceiling from `BootstrapConfig`.
The nine typed schedule bind/inspect and plan functions use the existing `owned`
lifecycle and per-family SDK. `SourceRunMode` selects observe or pending-drain;
this immutable adoption kind is separate from fetching or executing anything.
Original retries require the original complete context, while current grants
remain mandatory. No new schema, queue, registry, listener or backend is added.

## Owned source observation root

`with_source_observations` transfers a caller-created `HttpSourceOwner` into one
existing native `owned` lifecycle. Its trusted callback can reuse the same
`SourceObservationContext` across finite source operations with explicit original
handles, bounds and feed eligibility. No second store, source worker factory,
timer, automatic plan or media admission is added. The borrowed lower-level
context remains available for hosts that retain their own owners and controls.

On ordinary return the transferred HTTP owner is positively joined before
acknowledged store closure, including when the callback returns a typed error.
Closure errors take precedence over its outcome; inspect original durable records
before retrying. Callback unwind produces no success receipt and retains existing
Drop responsibilities. This root installs no process signals or in-flight control
and does not implement unattended scheduling. Tests in all three source fixture families exercise two original runs within
one root and producer-offline cold replay. The feed fixture additionally verifies
retained receipts after a typed callback error. A compile-fail example prevents
the borrowed context from escaping its owners.

`list_http_jobs_json_v1` emits the independent draft queue response after the
existing bounded reader acknowledges store closure. It preserves native current
scope/grants and live cursor semantics, with no source/key access, transfer or
state mutation. Handles, 64-bit ceilings and times use exact decimal strings;
blocked entries retain their place and fixed kind. Every existing operation
lifecycle is mapped without inventing progress, physical-stop or pause evidence.
This is a headless native protocol consumer, not an HTTP queue endpoint or UI.

`inspect_http_job_json_v1` observes one existing scoped job through `inspect_http`
and returns an optional serialized `HttpJobObservation`. It shares the queue's
exact metadata projection, opens no source key and retains every current native
grant and owner-closure requirement. Missing or foreign records remain `None`;
state/permission/closure errors remain typed native errors, with no partial JSON
on error. It is read-only and grants no authority for a later job effect.

## State-free service contract export

`browser_contract.rs` exposes `browser_service_json_v1(http_queue)` without a
bootstrap/root argument. It reuses the API crate's implemented draft service
generator and returns deterministic pretty JSON with one newline, matching the
reviewed session-only or explicitly queue-enabled snapshot. This export opens no
state, source, network, worker or listener; it requires no owner shutdown and
supplies no current runtime capability or authority. Serialization errors use the
existing value-free output category. The original stateful native operations keep
their acknowledged owner lifecycle. A complete stable API/SDK is not declared.

## Owned browser host

`browser_host.rs` exposes blocking `serve_browser_until(config, settings, identity,
ready, shutdown)` for native SDK hosts. Supply an already-prepared installation,
caller-loaded `TlsIdentity`, explicit numeric address, canonical external HTTPS
origin, password-worker/session/admission/connection budgets and either session
routes or HTTP observation routes with an explicit operator decision. `HttpQueue`
includes both bounded queue pages and single-job observations; selecting that
composition grants no library authority. Existing constructors validate their original bounds. The origin is independent of the bind address;
port zero never invents an externally usable origin or browser deployment.

The host rejects a nested Tokio context, owns a current-thread runtime and the
same 64-request store queue as finite native operations, and creates exactly one
password/session/router composition. It provisions no account, grant or schema,
opens no source, and adds no process signals, automatic dispatcher, proxy trust
or client assets. Settings have redacted Debug and are native Rust input, not a
new versioned serialized configuration contract.

The trusted readiness callback receives the actual bound address before serving
starts. It must return promptly and owns any address disclosure/output. An error
closes the listener and is reported as a fixed readiness failure. The caller's
shutdown future stops the existing listener and its owned connection futures.
After that transport returns, the host acknowledges store shutdown before
returning success or the original typed error. Store closure failure takes
precedence, including on startup/bind/readiness failures. Unwind or process abort
provides no successful acknowledgment; existing owner Drops retain cleanup.

These are the existing listener, credential and native-operation guarantees.
Forced connection closure does not prove that admitted work did not commit, and
store acknowledgment does not certify completion of independent password-work
threads after cancellation. No new join guarantee is inferred. The lower-level
constructors remain available to embedding hosts that own their runtime and
store. Real-browser host qualification, broader API/SDK contracts and product
platform/release acceptance remain work.

### Foreground operator hosting

`serve_browser(config, reader, ready)` reads one private version-1 operator recipe
and opts into the existing platform `Interrupt` primitive before readiness.
It reuses the typed host ownership above. Embedded callers should retain
`serve_browser_until` and their own shutdown future: that entry point still
registers no process signals. The executable's explicit recipe, diagnostics,
readiness line and stop semantics are described in the
[foreground CLI guide](../../../../taviolo/README.md#foreground-browser-host).

### Explicit browser job control

`BrowserHostComposition::HttpQueueControl { operator_permits }` selects the
separate observation-and-cancellation router. Existing `Session` and `HttpQueue`
variants retain their route/capability behavior. The foreground private recipe
selects it with `{"kind":"http_queue_control","operator_permits":true}` or
explicit `false`; this never creates a grant. `browser_control_service_json_v1()`
exports the corresponding draft service document without opening state.
Cancellation uses the same owned store and acknowledges durable intent only;
existing worker ownership, physical-stop and retained-capacity rules remain.

### Explicit browser job admission

`BrowserHostComposition::HttpQueueAdmission { operator_permits, limits }` uses
checked `http::HttpJobAdmissionLimits` to enable bounded direct HTTP intent
admission with observation and cancellation. The host owns pending capacity and
byte/attempt ceilings. Normal restored-session and current grant decisions use
the same owned admission transaction; no worker or source transfer is started.
The existing three host compositions remain unchanged.

`browser_admission_service_json_v1()` exports the fourth draft service document
without state or hosting. The foreground private recipe selects
`http_queue_admission` with explicit `operator_permits`, `max_pending`,
`max_bytes` and `max_attempts`; its budgets are trusted local configuration.
See the [HTTP admission contract](../../http/README.md#explicit-job-admission)
and [foreground command guide](../../../../taviolo/README.md#explicit-browser-job-admission).

## Versioned discovery-profile explanations

`discovery_profile_protocol.rs` exposes `explain_discovery_profile_json_v1` over
the existing exact-revision `explain_discovery_profile` native SDK. The caller
still supplies trusted local library/configuration and the existing complete
current-context input. The established profile worker acknowledges closure before
projection and serialization. Original `ProfileStoreError` categories remain
inside `NativeDiscoveryProfileExplanationError::Profile`; output errors have a
fixed value-free category. The existing profile owner/runtime bridge is retained.

The independent API response contains the selected stored payload kind and
decimal revision, all sparse desired fields, complete effective discovery policy,
current bounds, effective parallelism and each original value source. Explicit
null inheritance remains distinct from disabled backfill. Legacy payloads retain
their actual schema kinds and omitted discovery preferences. Reads select the
requested immutable revision even after later heads and do not clamp preferences.

Private profile keys are omitted. A nonempty chain of at most16 selected-to-root
positions retains exact decimal revisions; parent and origin references use
positions within that response. Equal revision numbers of different profiles do
not collapse. Positions are neither authenticated profile identities nor stable
handles for a later request or restore. This metadata gives no remote
authentication, scheduling, reservation, scan, source, job or execution authority.
No HTTP route, CLI behavior, new owner or business policy is introduced.

`discovery_preference_protocol.rs` adds the separate calendar-capable
`explain_discovery_preference_profile_json_v1` trusted-native bridge. A typed
`DiscoveryPreferenceExplanationContext` supplies complete defaults, independent
override layers and fresh calendar/discovery bounds. Its fields do not include
the parallelism ceiling: that always comes from `BootstrapConfig`. The existing
calendar-capable profile SDK resolves the exact revision and acknowledges owner
closure before projection to the separate v1 response models. Scalar, sparse,
interval and calendar payloads retain their stored kinds and precise revisions.

Whole interval/calendar intent, effective policy, current conditions and copied
field origins stay distinct. Civil observations carry the public zone reference
and immutable fingerprint, with no adopted TZif bytes. Shared lineage/origin and
backfill/order projection retains the interval protocol conventions. Existing
errors remain intact, and no input parser, route, CLI command, scheduler or source
request is added. Transport acceptance beyond this trusted-native bridge remains
a separate backend integration gate.
