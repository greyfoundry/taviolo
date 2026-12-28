# Taviolo runtime

Infrastructure boundary for persistence, HTTP, filesystem/network access, credentials, execution supervision and external integrations. Adapters implement core ports without duplicating domain policy.

[`execution::native`](src/execution/native.rs) composes explicit local content commands: scoped download grants, private-input one-target HTTP fetch, inspection, offline verification/read and bounded prior-run streaming recovery. It reuses the owned kernel and joins effects before acknowledged store closure. No incoming service, automatic retry/deletion or implicit write grant is added. See the [CLI guide](../taviolo/README.md).

[`execution::http`](src/execution/README.md) composes the existing store, native content capability and owned HTTP source into a joined run with bounded reusable native workers. It claims only for an idle context, respects this run's original-host exclusions and existing active/retained-byte ceilings, renews during native work and backpressures admission when observations cannot be delivered. Stop joins actual native and networking work. Errors preserve partials and reservations for explicit recovery; no automatic retry, deletion, adaptive scaling or subscription service is implied.

Implements [`persistence::StateAuthority` and `prepare_database`](src/persistence/README.md). The non-Clone guard exclusively owns `instance.lock` for cooperating processes in a trusted, stable local state directory. Preparation acquires that authority, audits/configures one SQLite database, applies the embedded format history and returns copied observations only after acknowledged connection closure.

SQLx 0.9.1 uses bundled SQLite 3.54.1 through compatible `libsqlite3-sys` 0.40.0. Newer 0.41.0 is outside this SQLx release's native dependency range. Native identity, options and real migration behaviour are tested rather than inferred from the dependency name.

[`configuration::BootstrapConfig`](src/configuration/README.md) strictly validates bounded JSON operator settings and loads bounded readers or explicit operator-controlled regular files. Required schema version, absolute state root and nonzero ceiling have no implicit defaults. Safe diagnostics contain no input/parser/I/O source; Debug redacts the root. Loading performs no state ownership, database or network-service operations; it does not enforce concurrency.

[`persistence::local_authority`](src/persistence/README.md#trusted-local-authority) implements atomic keyed principal/library/read-grant provisioning, fresh exact checks and revocation. These synchronous trusted-local operations reuse the same owner/close lifecycle. Runtime uses core's pure grant rule; API remains independent.

[`persistence::local_profiles`](src/persistence/README.md#immutable-local-profile-revisions) stores immutable library-scoped parallelism revisions and explains an exact revision against a current operator ceiling, including explicit replacement. Same-target identical retries return the original snapshot after later edits. Database version 17 preserves the earlier migrations; bootstrap JSON remains schema1, alongside legacy profile schema1 and sparse profile schema2. Profile operations require current prepared state. The thin offline CLI consumes these APIs; sparse exact-parent parallelism inheritance now shares that revision sequence and the core resolver; presets, other typed families and effective job-plan admission remain future work.

[`persistence::store`](src/persistence/README.md#installation-owned-store) provides a non-Clone installation owner and cloneable typed asynchronous clients. It audits an already-current database once at startup, retains one writable connection and root ownership while idle, bounds queued requests and drains admitted work on normal shutdown. Typed replies acknowledge their operations; shutdown acknowledges final native closure. Uncertain transactions require acknowledged connection replacement before later work. No connection/pool or raw SQL escapes, and dropping a caller cannot cancel admitted database cleanup.

[`credentials::CredentialService`](src/credentials/README.md) binds local password verifiers to existing principals, performs bounded password work outside SQLite and rechecks active credential revisions after successful verification. Reset/revoke/re-enable cannot reuse an older verified observation. The offline CLI sets/revokes/inspects using bounded piped password input and value-free diagnostics. Database version 17 preserves prior state/history; no default account or password is created.

Native authenticated sessions are implemented through the [session service](src/credentials/README.md#native-authenticated-sessions): persisted absolute expiry, checked credential generations, logout without stale-save resurrection and current scoped permission checks. Browser route mapping and explicit native TLS hosting are implemented separately; device/API credentials remain separate work.

[`persistence::acquisitions`](src/persistence/acquisitions/README.md) atomically admits scoped direct-HTTP input and a ready job, checks exact idempotent replay and persists cancellation through core policy. Source URIs are encrypted with a lazily initialized owned key file; metadata contains no URI. Explicit operator grants preserve read-only provisioning. Read/cancel remain available when the source key is missing. Database migration6 is explicit; input/queue bounds, key recovery and filesystem assumptions are documented with the component.

[Native content](src/content/README.md) stores supplied bytes with bounded native handles/chunks, readback verification, publication without overwriting and scoped offline reads. Prepared results recover after restart without source-key access; streaming partials remain retained and charged. Migration8 adds immutable asset/blob/location records and exact result bindings while preserving existing intents/leases.

[Native HTTP sources](src/sources/http/README.md) acquire bounded HTTP/HTTPS bytes through one owned asynchronous worker and copy them into native storage on the caller's blocking context. Original intent, lease and current grants remain checked through the same store. Exact endpoint policy, normal TLS verification and cancellation contain networking; automatic dispatch and capacity qualification remain separate work.

[Partial reconciliation](src/content/README.md#stopped-partials-and-explicit-retry) explicitly retires a stopped native attempt or requests a fenced retry without deleting its partial. Migration9 preserves earlier state and records immutable historical outcomes with retained-byte charges. Active slots and retained bytes are accounted separately; claim ceilings include both byte categories. Explicit native partial cleanup records intent and confirms namespace removal before releasing its reservation once. Migration10 preserves prior receipts and state. Automatic retries, total quotas and external-engine stopped evidence remain separate work.

Production HTTP acquisition transport, richer catalogues, server CLI/configuration, separately scoped device/API access and external adapters remain future work. Local IDs/grants alone do not authenticate callers or authorize effects after a check returns. Preparation is not backup/restore, power-loss certification or a supported-platform matrix. Unconfirmed shutdown deliberately retains authority until process exit; do not delete the lock file to recover.

## Checks

From the repository root, after installing the pinned Rust toolchain:

```sh
cargo fetch --locked
cargo clippy -p taviolo-runtime --all-targets --locked --offline -- -D warnings
cargo test -p taviolo-runtime --locked --offline
```

The default command includes unit tests, integration tests and compile-fail rustdoc examples. See [test fixtures](tests/README.md) for process coordination and the mandatory additional Windows file-symlink command.

[http::BrowserAuth](src/http/README.md) provides browser session routes over the native service and independent API DTOs. It enforces origin/authority/cookie/body/admission boundaries and safe problem responses. It binds no listener and trusts no forwarding headers. `BrowserServer` supplies explicit native TLS hosting with owned bounded connections; server CLI/configuration, trusted proxy hosting, real-browser qualification, device/API credentials and external secrets remain separate work.

[Persistent HTTP attempts](src/persistence/acquisitions/README.md#persistent-attempt-leases) use the existing owner to commit bounded due claims, exact leases and transfer-slot/maximum-byte accounting. Uncertain/expired/prior-owner work retains its reservations for reconciliation. Native completion requires a private, verified stored-byte witness; no generic caller-supplied completion receipt is accepted.

[Bounded admission selection](src/persistence/acquisitions/README.md#bounded-admission-selection) skips temporarily excluded original hosts and byte-constrained or invalid candidates without consuming attempts. A finite cursor prevents new arrivals from extending one sweep indefinitely, while explicit slot/byte pressure and bounded per-record errors explain deferral. Source hosts stay in redacted memory; no schema or additional queue/runtime is introduced. This prepares joined dispatch and starts no worker by itself.

The [durable acquisition component](src/persistence/acquisitions/README.md#logical-item-discovery-cycles) also exposes scoped discovery-cycle open/read/close and atomic logical-item HTTP admission through StoreClient. The pure core budget and the existing single transaction commit the item, original HTTP intent/input and one charge together. Replay/restart never refill a cycle; full/closed cycles still recover exact original receipts under current grants. Database14 preserves published SQL1–13. Discovery adapters, interval/calendar scheduling and effective profile-plan adoption remain subsequent integration work.

Blocking native cycle wrappers and the offline CLI consume the same SDK for cycle open/read/close and item admission. They reuse the existing native owner lifecycle and fixed errors; the CLI needs no additional dependencies or runtime. Piped source input and typed arguments precede intent admission, and success metadata follows acknowledged shutdown. These commands do not run discovery or download queued work automatically.

Anchored [interval schedules](src/persistence/acquisitions/cycles/README.md) now persist exact policy revisions and bind one core-selected due occurrence to an existing discovery cycle and its planning position in one transaction. Exact predecessor/cutoff replay recovers committed work after lost replies or restart, with current grants still required. Migration15 preserves prior rows, files and published SQL1–14. This trusted SDK starts no timer or source; automatic discovery/dispatch, calendar policies, wire/CLI resources and effective profile-plan adoption remain separate integration.

The trusted [source-identity SDK](src/persistence/acquisitions/cycles/README.md#stable-sources-and-mutable-aliases) records exact scoped stable provider IDs separately from mutable lookup aliases. Alias revisions support exact retry, reassignment and explicit authoritative unbinding without retargeting stable identities. Migration16 preserves SQL1–15 and existing profiles, cycles, interval history and native files. These are noncredential adapter metadata, not addresses or account authentication; actual discovery/pages/cursors remain integration work.

The [cycle-source binding SDK](src/persistence/acquisitions/cycles/README.md#pinning-a-cycle-source) can now pin a stable source and exact optional alias provenance before admission, including for an empty interval-created cycle. Reassignment never retargets the immutable selection; exact replay after closure/admission preserves original charges. Migration17 preserves SQL1–16, prior metadata and native files. Discovery pages/history and recurring-interest adoption remain subsequent work.
