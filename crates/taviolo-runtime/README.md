# Taviolo runtime

Infrastructure boundary for persistence, HTTP, filesystem/network access, credentials, execution supervision and external integrations. Adapters implement core ports without duplicating domain policy.

The explicit `credentials::sessions::SessionService::admit_http_job` SDK entry
point combines the current normal session and library authority with existing
durable HTTP admission in one owned transaction. It retains exact-input replay
and trusted pending ceilings without starting a worker or adding an HTTP route.
See the [session composition contract](src/credentials/README.md#native-authenticated-sessions).

[`execution::native`](src/execution/native.rs) composes explicit local content commands: scoped download grants, private-input one-target HTTP fetch, inspection, offline verification/read and bounded prior-run streaming recovery. Those commands reuse the owned kernel and join effects before acknowledged store closure, without an incoming service, automatic retry/deletion or implicit write grant. The separate `serve_browser_until` SDK entry point explicitly composes the existing browser TLS listener with one native owner and acknowledged store shutdown. `serve_browser` adds a private version-1 operator recipe and explicit platform signal opt-in for the foreground executable. See the [native hosting contract](src/execution/native/README.md#owned-browser-host) and [CLI guide](../taviolo/README.md).

[`execution::http`](src/execution/README.md) composes the existing store, native content capability and owned HTTP source into a joined run with bounded reusable native workers. It claims only for an idle context, respects this run's original-host exclusions and existing active/retained-byte ceilings, renews during native work and backpressures admission when observations cannot be delivered. Stop joins actual native and networking work. Errors preserve partials and reservations for explicit recovery; no automatic retry, deletion, adaptive scaling or subscription service is implied.

Implements [`persistence::StateAuthority` and `prepare_database`](src/persistence/README.md). The non-Clone guard exclusively owns `instance.lock` for cooperating processes in a trusted, stable local state directory. Preparation acquires that authority, audits/configures one SQLite database, applies the embedded format history and returns copied observations only after acknowledged connection closure.

SQLx 0.9.1 uses bundled SQLite 3.54.1 through compatible `libsqlite3-sys` 0.40.0. Newer 0.41.0 is outside this SQLx release's native dependency range. Native identity, options and real migration behaviour are tested rather than inferred from the dependency name.

[`configuration::BootstrapConfig`](src/configuration/README.md) strictly validates bounded JSON operator settings and loads bounded readers or explicit operator-controlled regular files. Required schema version, absolute state root and nonzero ceiling have no implicit defaults. Safe diagnostics contain no input/parser/I/O source; Debug redacts the root. Loading performs no state ownership, database or network-service operations; it does not enforce concurrency.

[`persistence::local_authority`](src/persistence/README.md#trusted-local-authority) implements atomic keyed principal/library/read-grant provisioning, fresh exact checks and revocation. These synchronous trusted-local operations reuse the same owner/close lifecycle. Runtime uses core's pure grant rule; API remains independent.

[`persistence::local_profiles`](src/persistence/README.md#immutable-local-profile-revisions) stores immutable library-scoped parallelism revisions and explains an exact revision against a current operator ceiling, including explicit replacement. Same-target identical retries return the original snapshot after later edits. Database version 23 preserves the earlier migrations; bootstrap JSON remains schema1, alongside legacy profile schema1 and sparse profile schema2. Profile operations require current prepared state. The thin offline CLI consumes these APIs; sparse exact-parent parallelism inheritance now shares that revision sequence and the core resolver; presets, other typed families and effective job-plan admission remain future work.

[`persistence::store`](src/persistence/README.md#installation-owned-store) provides a non-Clone installation owner and cloneable typed asynchronous clients. It audits an already-current database once at startup, retains one writable connection and root ownership while idle, bounds queued requests and drains admitted work on normal shutdown. Typed replies acknowledge their operations; shutdown acknowledges final native closure. Uncertain transactions require acknowledged connection replacement before later work. No connection/pool or raw SQL escapes, and dropping a caller cannot cancel admitted database cleanup.

[`credentials::CredentialService`](src/credentials/README.md) binds local password verifiers to existing principals, performs bounded password work outside SQLite and rechecks active credential revisions after successful verification. Reset/revoke/re-enable cannot reuse an older verified observation. The offline CLI sets/revokes/inspects using bounded piped password input and value-free diagnostics. Database version 23 preserves prior state/history; no default account or password is created.

Native authenticated sessions are implemented through the [session service](src/credentials/README.md#native-authenticated-sessions): persisted absolute expiry, checked credential generations, logout without stale-save resurrection and current scoped permission checks. Browser route mapping and explicit native TLS hosting are implemented separately; device/API credentials remain separate work.

[`persistence::acquisitions`](src/persistence/acquisitions/README.md) atomically admits scoped direct-HTTP input and a ready job, checks exact idempotent replay and persists cancellation through core policy. Source URIs are encrypted with a lazily initialized owned key file; metadata contains no URI. Explicit operator grants preserve read-only provisioning. Read/cancel remain available when the source key is missing. Database migration6 is explicit; input/queue bounds, key recovery and filesystem assumptions are documented with the component.

[Native content](src/content/README.md) stores supplied bytes with bounded native handles/chunks, readback verification, publication without overwriting and scoped offline reads. Prepared results recover after restart without source-key access; streaming partials remain retained and charged. Migration8 adds immutable asset/blob/location records and exact result bindings while preserving existing intents/leases.

[Native HTTP sources](src/sources/http/README.md) acquire bounded HTTP/HTTPS bytes through one owned asynchronous worker and copy them into native storage on the caller's blocking context. Original intent, lease and current grants remain checked through the same store. Exact endpoint policy, normal TLS verification and cancellation contain networking; automatic dispatch and capacity qualification remain separate work.

[Partial reconciliation](src/content/README.md#stopped-partials-and-explicit-retry) explicitly retires a stopped native attempt or requests a fenced retry without deleting its partial. Migration9 preserves earlier state and records immutable historical outcomes with retained-byte charges. Active slots and retained bytes are accounted separately; claim ceilings include both byte categories. Explicit native partial cleanup records intent and confirms namespace removal before releasing its reservation once. Migration10 preserves prior receipts and state. Automatic retries, total quotas and external-engine stopped evidence remain separate work.

Production HTTP acquisition transport, richer catalogues, server CLI/configuration, separately scoped device/API access and external adapters remain future work. Local IDs/grants alone do not authenticate callers or authorize effects after a check returns. Preparation is not backup/restore, power-loss certification or a supported-platform matrix. Unconfirmed shutdown deliberately retains authority until process exit; do not delete the lock file to recover.

The blocking native catalogue readers find an exact provider identity and inspect
logical-item/provider-row metadata through the existing acknowledged owner.
They retain current catalogue scope/grants, optional missing observations and
the original typed request errors. See the
[native catalogue contract](src/execution/native/README.md#catalogue-inspection)
for trusted Rust metadata and source-provenance semantics. Three draft v1 JSON
readers select only local IDs/linkage, registration times and explicit optional
source provenance after the same acknowledged reads. Provider identifiers and
internal scope fields remain outside that wire projection.

The six native `inspect_*_source_configuration{,_head}_json_v1` readers project the
existing feed/OPDS2/OPDS1.2 exact and current-head SDK metadata after acknowledged
closure. They copy every selected parser ceiling and precision-safe local
reference/time, preserve current flags and optional missing results, and omit
private document locations. The separate API components describe only these
observations; no route, input revision, source request or future execution
permission is added. See the [native configuration consumers](src/execution/native/README.md#declared-source-configuration-consumers).

## Checks

From the repository root, after installing the pinned Rust toolchain:

```sh
cargo fetch --locked
cargo clippy -p taviolo-runtime --all-targets --locked --offline -- -D warnings
cargo test -p taviolo-runtime --locked --offline
```

The default command includes unit tests, integration tests and compile-fail rustdoc examples. See [test fixtures](tests/README.md) for process coordination and the mandatory additional Windows file-symlink command.

[http::BrowserAuth](src/http/README.md) provides browser session routes over the native service and independent API DTOs. It enforces origin/authority/cookie/body/admission boundaries and safe problem responses. It binds no listener and trusts no forwarding headers. `BrowserServer` supplies explicit native TLS hosting with owned bounded connections; the foreground CLI composes it through the native host. Trusted proxy hosting, real-browser qualification, device/API credentials and external secrets remain separate work.

[Persistent HTTP attempts](src/persistence/acquisitions/README.md#persistent-attempt-leases) use the existing owner to commit bounded due claims, exact leases and transfer-slot/maximum-byte accounting. Uncertain/expired/prior-owner work retains its reservations for reconciliation. Native completion requires a private, verified stored-byte witness; no generic caller-supplied completion receipt is accepted.

[Bounded admission selection](src/persistence/acquisitions/README.md#bounded-admission-selection) skips temporarily excluded original hosts and byte-constrained or invalid candidates without consuming attempts. A finite cursor prevents new arrivals from extending one sweep indefinitely, while explicit slot/byte pressure and bounded per-record errors explain deferral. Source hosts stay in redacted memory; no schema or additional queue/runtime is introduced. This prepares joined dispatch and starts no worker by itself.

The [durable acquisition component](src/persistence/acquisitions/README.md#logical-item-discovery-cycles) also exposes scoped discovery-cycle open/read/close and atomic logical-item HTTP admission through StoreClient. The pure core budget and the existing single transaction commit the item, original HTTP intent/input and one charge together. Replay/restart never refill a cycle; full/closed cycles still recover exact original receipts under current grants. Database14 preserves published SQL1–13. Discovery adapters, automatic interval/calendar dispatch and effective profile-plan adoption remain subsequent integration work.

Blocking native cycle wrappers and the offline CLI consume the same SDK for cycle open/read/close and item admission. They reuse the existing native owner lifecycle and fixed errors; the CLI needs no additional dependencies or runtime. Piped source input and typed arguments precede intent admission, and success metadata follows acknowledged shutdown. These commands do not run discovery or download queued work automatically.

Anchored [interval schedules](src/persistence/acquisitions/cycles/README.md) now persist exact policy revisions and bind one core-selected due occurrence to an existing discovery cycle and its planning position in one transaction. Exact predecessor/cutoff replay recovers committed work after lost replies or restart, with current grants still required. Migration15 preserves prior rows, files and published SQL1–14. This trusted SDK starts no timer or source; automatic discovery/dispatch, calendar policies, wire resources and effective profile-plan adoption remain separate integration.

The trusted [source-identity SDK](src/persistence/acquisitions/cycles/README.md#stable-sources-and-mutable-aliases) records exact scoped stable provider IDs separately from mutable lookup aliases. Alias revisions support exact retry, reassignment and explicit authoritative unbinding without retargeting stable identities. Migration16 preserves SQL1–15 and existing profiles, cycles, interval history and native files. These are noncredential adapter metadata, not addresses or account authentication; provider discovery/continuation and pending interest history remain integration work.

Blocking native `register_discovery_source`, `find_discovery_source` and `inspect_discovery_source` helpers now consume those same scoped SDK operations through the existing acknowledged owner lifecycle. The offline CLI parses bounded exact identity JSON for register/find and reads no stdin for metadata inspection. Output selects only safe local handles/scope and replay metadata. These consumers require current grants and prepared schema22, open no source key and start no discovery or acquisition. See the [operator contract](../taviolo/README.md#stable-discovery-source-commands); alias consumers extend this lifecycle separately, while cycle-source consumers extend it below and page operator composition is described below.

The [cycle-source binding SDK](src/persistence/acquisitions/cycles/README.md#pinning-a-cycle-source) can now pin a stable source and exact optional alias provenance before admission, including for an empty interval-created cycle. Reassignment never retargets the immutable selection; exact replay after closure/admission preserves original charges. Migration17 preserves SQL1–16, prior metadata and native files. Provider continuation and recurring-interest adoption remain subsequent work.

The native alias helpers `revise_discovery_source_alias`, `resolve_discovery_source_alias` and `inspect_discovery_source_alias` now consume the same immutable history/current-scope SDK. A separate exact name DTO uses the shared bounded strict operator-document loader. CLI edits retain the complete expected-head/target/observation tuple for original replay; unknown lookup remains distinct from explicit unbinding, and historical inspection reads no stdin. Names/paths stay out of safe metadata output after acknowledged close. These operators start no source, create no acquisition key or job, and require no migration or new authority. See the [alias operator contract](../taviolo/README.md#discovery-source-alias-commands).

Blocking native `bind_discovery_cycle_source` and `inspect_discovery_cycle_source` helpers now expose the existing immutable binding SDK through the same acknowledged owner. Both CLI commands read no stdin; optional alias provenance is an exact historical reference, never a mutable name lookup. Original tuple replay keeps binding time and selection after admission/closure, without changing charges or interval positions. Current grants and scoped provenance remain SDK rules, and these metadata consumers open no source key or network. See the [cycle-source operator contract](../taviolo/README.md#cycle-source-binding-commands).

The [bounded page SDK](src/persistence/acquisitions/cycles/README.md#bounded-page-observations) now records ordered seen/eligibility observations independently of existing item/job charges. Exact retry and current/historical reads retain original observations with current admission visibility, including after cancellation or cycle closure. Local page position is distinct from provider continuation; there are no provider-token, source-address or credential fields. Migration18 preserves SQL1–17, all prior metadata and native files. Real adapters, pending interest history, backfill and automatic discovery remain integration work.

Blocking native `record_discovery_page`, `inspect_discovery_page` and `inspect_discovery_page_head` helpers now expose those same SDK observations through acknowledged native closure. The CLI accepts strict bounded piped page JSON; exact history/head reads consume no stdin. Output keeps seen/eligibility observations separate from current original admission charges and omits private page/item keys. The parameterized private reader preserves source/alias 8192-byte bounds while pages allow 65536 raw bytes and at most 256 unique ordered items. Exact original replay after later heads/closure does not retarget sources, refund charges or open an acquisition key/network. See the [page operator contract](../taviolo/README.md#discovery-page-observation-commands).

Blocking native `revise_interval_schedule`, `inspect_interval_schedule` and `plan_next_interval_cycle` helpers now consume the same immutable anchored SDK through acknowledged owner closure. The CLI takes explicit anchor/period/catch-up/item policy and a strict private piped key for edits; metadata/planning consume no stdin. Exact revision/previous/cutoff replay preserves original cycles after later progress/edits and still checks current grants. Tick zero is distinct from no position; All/Latest and skipped counts remain core rules. These helpers create no timer/source/job/key/network effect or alternate planner, and a planned empty cycle uses the existing binding/page/admission operators. See the [interval operator contract](../taviolo/README.md#anchored-interval-schedule-commands).

The native [composite discovery-profile SDK](src/persistence/local_profiles/README.md#composite-discovery-preferences) now reads/writes schema3 desired preferences through the same profile owner. It explains exact mixed-version ancestry, separate discovery field origins and fresh bounds, plus an explicit projection using existing parallelism semantics. Exact historical retries survive later heads and owned process kills. Existing scalar/sparse interfaces retain their old receipts and refuse composite edits; schema19 and all earlier migration bytes stay unchanged. Connection-scoped internal resolution preserves a caller-held transaction for future recurring-interest composition. Composite CLI, interest/pending-item adoption, effect authorization and automatic recurring service remain separate work.

[`persistence::catalogue`](src/persistence/README.md#canonical-catalogue-items) now registers exact provider-native item identities and separate source provenance through the existing StoreClient and owned connection. Matching scoped namespace/identity values from channel and playlist sources share one internal logical item, with distinct immutable source links. Database20 adds retained native metadata without rewriting migrations1–19. Exact replay, rollback, lost replies and owned process recovery preserve original IDs. Registration is metadata, not discovery completeness, publication, custody or completion; recurring-interest/pending-item admission and explicit alias reconciliation remain integration work.

[`persistence::recurring_interests`](src/persistence/README.md#durable-recurring-interests) now keeps independent scoped interests on a stable source, with immutable desired revisions selecting an exact named profile and stored subscription discovery overrides. The existing profile/core resolver supplies exact ancestry, five discovery layers, origins and fresh independent bounds; no second policy language or owner is added. Native version21 preserves all earlier history, including canonical item mappings. Administrative enable/disable is desired intent, not a backend pause or cancellation. Pending observations, effective work snapshots, canonical-item admission and the owned recurring loop remain subsequent integration work.

The native `bind_recurring_cycle_policy` and `inspect_recurring_cycle_policy` SDK now record an exact discovery-family policy observation and source pin on an explicitly supplied empty cycle in one existing acquisition transaction. The snapshot retains the old interest/profile revision, complete context, actual resolved fields/origins/lineage and native metadata time through later edits, disable and closure. Budget class is explicit recurring versus one-time initial backfill; it is not a timer/due-time proof. Reserved interest-bound cycles reject legacy partial page/admission writes before key access. Actual compound pending/selection/admission and owned recurring dispatch remain subsequent integration work; this is not a full job/resource plan.

Compound recurring discovery now uses the [same cycle authority](src/persistence/acquisitions/cycles/pending/README.md): bounded raw provider observations register canonical identities/provenance, update indexed pending projections and advance a complete page receipt in one transaction. The trusted SDK admits canonical logical items under the pinned discovery policy and fresh hard limits through the existing HTTP intent/cycle primitives. Six observed items can consume four cycle slots and retain two for a later cycle without rediscovery. Original charges survive failure, cancellation and closure; old running jobs affect separate global capacity.

Format23 adds immutable raw observations and selection/charge receipts, with native identity/candidate projections. Identity aliases preserve all observations while sharing one logical candidate. Metadata remains usable without the source key; exact HTTP-intent replay still needs its established key verification. No new CLI/wire resource, provider cursor, timer, recurring service or full execution/resource plan is introduced. Owned provider effects and the broader product acceptance gates remain open.

## Feed source observations

The compiled [RSS2/Atom1 adapter](src/adapters/sources/feeds/README.md) accepts bounded supplied UTF-8 documents and preserves explicit provider IDs, publication states, enclosure choices and private source navigation. It resolves namespaces and inherited bases through pinned maintained libraries, refuses ambiguous/incomplete results and exposes missing/unsupported identities explicitly. It performs no request or admission. Durable source resolution/checkpoint and owned recurring orchestration remain subsequent integration work through the existing native HTTP/store owners.

## Private HTTP retrieval locations

The existing owned HTTP reader now transfers its final accepted response target once through `take_response_location` as a redacted private `SourceUri`. The supplied feed adapter can resolve relative enclosures/navigation against that actual final URI after redirects, including another explicitly allowed origin. Response/completion metadata remains URI-free and Copy; body, EOF, cancellation, stop/join and native acquisition authority retain their existing contracts. This adds no request loop, scheduler, checkpoint or automatic recurring service.

## Declared feed source inputs

The [native source configuration SDK](src/persistence/README.md#declared-feed-source-configuration) now retains a private initial feed address and the existing finite adapter bounds as immutable revisions on a stable source. Exact retries recover original input through later edits/reopen; metadata needs no source key. Database25 preserves published migrations1–24. Configuration, mutable aliases, observed pages and effect permission remain separate. Durable source runs/triggers and owned automatic feed orchestration remain subsequent integration work.

The explicitly selected browser queue control composition adds scoped durable
job cancellation to the existing read resources. It reuses the native job
policy and owned actor, checking the normal session and current scope in the
same transaction. Existing read-only host selections retain their behavior.
See the [HTTP contract](src/http/README.md#explicit-queue-control); cancellation
acknowledges intent, never physical worker stop or released reservations.

### Versioned discovery-profile observations

`execution::native::explain_discovery_profile_json_v1` projects the existing
exact-revision profile explanation after acknowledged SDK closure. The response
keeps sparse desired preferences, complete effective policy, current bounds and
per-field origins separate. Its bounded selected-to-root positions omit private
profile keys and remain local to one response. The existing profile owner bridge,
typed errors and current-context rules remain authoritative; no HTTP route,
client, implicit latest selection, source effect or pinned execution is added.

The [durable civil calendar SDK](src/persistence/acquisitions/cycles/README.md#durable-civil-calendar-decisions) now retains complete desired definitions and original timezone bytes, with ordered bounded decisions separate from last selected occurrences. Database44 commits empty search progress or one selected occurrence and empty discovery cycle through the existing acquisition transaction. Exact historical retries and blocking native wrappers retain current grant checks and acknowledged closure. This local composition starts no timer or provider request; configured source-run adoption and a versioned external calendar contract remain backend integration work.
