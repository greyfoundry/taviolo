# Taviolo API types

Owns versioned wire DTOs, problem details, capabilities and schema generation.

The `v1` module contains draft discovery, problem, session and read-only HTTP queue and single-job responses plus the strict `SessionLogin` request. Unknown response fields and capability names are tolerated; requests reject unknown/duplicate fields and bound decoded UTF-8 inputs. Runtime authority and semantic HTTP validation are separate from deserialisation.

Password request values use an owned zeroizing wrapper with redacted Debug and no Clone/Display/serialization. Explicit byte transfer moves the allocation into the recipient's secret boundary. This does not erase transport/parser/caller copies or cover process abort. The optional discovery setup flag reveals no account names or counts. Runtime [browser mapping](../taviolo-runtime/src/http/README.md) consumes these independent DTOs.

Does not depend on core domain types, database rows, runtime authority or transport frameworks. The separate draft browser service describes implemented operations; no complete stable API major is declared.

From the repository root with the pinned Rust toolchain:

```sh
cargo fetch --locked
cargo test -p taviolo-api --all-targets --locked --offline
cargo run -p taviolo-api --example schema --locked --offline > contracts/openapi/v1-components.json
```

Review generated changes and rerun tests. The snapshot test detects drift from the actual DTO-derived OpenAPI 3.1 components. The document has no operations; it is not a complete endpoint contract.

Queue response components are exercised through the native `list-http-json-v1`
command and the explicitly enabled runtime HTTP queue resource described in the
[browser mapping](../taviolo-runtime/src/http/README.md). IDs/cursors, byte ceilings and 64-bit times are decimal strings to
preserve exact values in browser clients. Attempts remain bounded 32-bit numbers.
Known lifecycle states are explicit; unknown additive kinds/states remain unknown.
A blocked entry occupies its queue position without fabricated job metadata.
`max_bytes` is an admission ceiling, not download progress. Pages are live scoped
observations: an explicitly required null continuation is the end seen now; refresh visible entries for
state changes. The component-only document declares no routes. The separate service description
below adds implemented operations; neither document completes a product client,
pause control, event stream or stable API compatibility matrix.

`HttpJobObservation` wraps one entry using the same safe metadata vocabulary.
The native `inspect_http_job_json_v1` SDK and opt-in runtime single-job read
exercise it through acknowledged native ownership and the normal session scope,
respectively. Missing or unavailable records do not acquire invented lifecycle
states. The envelope requires both `api_major` and `entry`; consumers tolerate
additive fields and retain unknown kinds/states explicitly.

## Draft catalogue metadata components

`v1::catalogue` defines separate item, local source-identity linkage and exact
source-lookup observations. IDs and signed registration times use decimal
strings. Each envelope requires `api_major`; lookup also requires an explicit
optional provenance member. Null preserves the distinction between a canonical
identity and registration through the requested source. Additive response fields
remain tolerated.

The metadata projection omits provider namespaces/identifiers, principal/library
inventory, source locations and keys. Local handles describe this installation;
they carry no provider-identity or restore portability promise. Registration
metadata supplies no capture, custody, playback or offline-availability proof.

`v1::catalogue::components_schema()` exports the six catalogue components without
routes. The existing default component and browser service documents retain their
bytes. The native runtime's three JSON readers exercise these responses after
current scope/grant checks and acknowledged owner closure. Run
`cargo test -p taviolo-api --test catalogue --locked --offline` and
`cargo test -p taviolo-runtime --test native_catalogue_inspection --locked --offline`.
HTTP resources, pagination and a complete stable API remain separate backend work.

## Draft source-configuration observations

`v1::source_configurations` describes the existing declared feed, OPDS2 and
OPDS1.2 configuration metadata. Its required versioned envelope identifies the
family and copies the exact local source/revision, recorded time, current-at-read
flag and every selected parser ceiling. IDs/revisions and stored times use decimal
strings. Parser limits are distinct from discovery budgets, transfer completion
and storage quotas. An old exact revision can correctly report `current: false`.

Private configured document locations and principal/library fields are omitted.
Unknown future families remain explicit unknown observations; additive response
members are tolerated without supplying defaults for omitted known metadata.
The separate six-component `source_configurations::components_schema()` document
has no routes and leaves existing default and browser documents unchanged. Six
native JSON readers exercise it through the existing acknowledged exact/head
SDK operations. This does not define desired-input commands, resolve source
locations, grant future execution or complete the stable public API.

## Implemented browser service contract

`browser_service_schema(false)` describes four explicit discovery/session operations.
`browser_service_schema(true)` additionally describes the explicitly enabled HTTP
queue page and single-job reads (six operations in total). Configuration is an
explicit input, not a remote capability claim.
The typed OpenAPI 3.1 document reuses the actual DTO components, supplies operation
IDs, cookie authentication, required write headers, body/media types, queue
parameters, precise single-job handles and fixed application problem responses. It supplies no server address
or caller authority. Follow the runtime's [browser mapping](../taviolo-runtime/src/http/README.md)
for the native composition, canonical HTTPS origin and current permission policy.

Generate and review both compositions with the pinned locked toolchain:

```sh
cargo run -p taviolo-api --example browser_service --locked --offline -- session > contracts/openapi/v1-browser-session.json
cargo run -p taviolo-api --example browser_service --locked --offline -- http-queue > contracts/openapi/v1-browser-http-queue.json
cargo test -p taviolo-api --test browser_service --locked --offline
cargo test -p taviolo-runtime --test browser_contract --locked --offline
```

The service snapshots remain separate from `v1-components.json`. Schema tests
check deterministic bytes and local references; the native harness drives the
real router using documented methods, paths and response models through discovery,
login, restored status, empty/nonempty queue observations, exact single-job
projection, missing records, logout and inactive-session handling. It also checks
the default composition omits both job resources. These
are owned in-process tests, not browser/TLS-host, network-client or complete
supported-platform acceptance.

Wire major `1` and capability discovery describe the current draft protocol.
Check the required capability, then enforce normal session and current library
permission at the native operation. Unknown additive response fields and
capabilities remain tolerated. Requests and query inputs keep strict bounds;
missing capability or unknown queue kind/state must not be treated as permission
or a known lifecycle state. Queue ID/byte/time strings preserve 64-bit precision;
session expiry is instead a bounded JSON integer. OpenAPI string lengths count
characters; the documented runtime UTF-8 byte limits and canonical decimal upper
bounds remain additional semantic requirements.

A `Set-Cookie` header can issue or delete a session; status and queue responses may
clear an inactive supplied cookie. Response bodies expose observations, not bearer
values. Application problems use `application/problem+json`; parser/transport
failure can precede the application and need not return that format. No endpoint
for additional queue writes, event delivery, device/API credentials, automatic recurrence
or another backend resource is invented by this document. A complete stable public
API and SDK compatibility guarantee remains future backend work.

`browser_control_service_schema()` separately describes the implemented queue
control composition (seven operations), adding only scoped durable cancellation.
Its third [snapshot](../../contracts/openapi/v1-browser-http-queue-control.json)
preserves both existing service documents. The operation reuses the existing
job observation DTO, requires normal cookie and write-header policy and records
intent without guaranteeing physical worker stop or released capacity. Generate
it with `cargo run -p taviolo-api --example browser_service --locked --offline -- http-queue-control`.

`browser_admission_service_schema()` is the fourth explicit composition, adding
`POST /api/v1/libraries/{library}/http-jobs` (eight operations in total). Only this
document adds `HttpJobAdmissionRequest` and `HttpJobAdmissionReceipt`; existing
component and service snapshots remain unchanged. Generate it with the same
example using `http-queue-admission`, or the state-free SDK/CLI export.

The request owns a write-only source and preserves the exact scoped request key,
decimal-string byte budget and finite attempt budget. Runtime checks the native
HTTP(S) source and trusted host ceilings. Source/request Debug is redacted and
neither request nor source implements serialization; explicit allocation transfer
does not erase transport/parser copies. The receipt exposes the existing safe
job projection and `replayed`, with 201 for initial durable admission and 200 for
equal-input replay. Acknowledgment starts no worker or transfer. See the
[admission mapping](../taviolo-runtime/src/http/README.md#explicit-job-admission)
for current authority, retry, capacity and outcome semantics.

## Draft discovery-profile explanation components

`v1::discovery_profiles` describes exact-revision configuration observations:
all sparse desired fields, complete current policy, current bounds, effective
parallelism and the original source of each selected value. Explicit null means
inheritance; disabled initial backfill is a distinct value. Selection and
admission ceilings retain their separate meanings. Revision numbers are decimal
strings, independent of the stored payload schema version and draft API major.

The nonempty lineage has at most16 selected-to-root positions. Private profile
keys are omitted; origins and the selected parent refer to positions within that
one response. Equal revision numbers do not collapse distinct positions. These
positions are not profile identities, later command references or portable
restore handles. Unknown future response variants retain explicit unknown kinds.

`components_schema()` in that module exports a separate component document.
Existing default components and browser compositions retain their bytes. No HTTP
endpoint or stable-complete API/SDK guarantee is added. The native
`explain_discovery_profile_json_v1` consumer exercises this response through the
existing acknowledged profile SDK; it does not grant effects, pin execution
preferences or create a schedule, source, job or reservation.

Run `cargo test -p taviolo-api --test discovery_profiles --locked --offline` and
`cargo test -p taviolo-runtime --test discovery_profile_protocol --locked --offline`.
