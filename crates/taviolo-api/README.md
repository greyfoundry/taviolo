# Taviolo API types

Owns versioned wire DTOs, problem details, capabilities and schema generation.

The `v1` module contains draft discovery, problem, session and read-only HTTP queue and single-job responses plus the strict `SessionLogin` request. Unknown response fields and capability names are tolerated; requests reject unknown/duplicate fields and bound decoded UTF-8 inputs. Runtime authority and semantic HTTP validation are separate from deserialisation.

Password request values use an owned zeroizing wrapper with redacted Debug and no Clone/Display/serialization. Explicit byte transfer moves the allocation into the recipient's secret boundary. This does not erase transport/parser/caller copies or cover process abort. The optional discovery setup flag reveals no account names or counts. Runtime [browser mapping](../taviolo-runtime/src/http/README.md) consumes these independent DTOs.

Does not depend on core domain types, database rows, runtime authority or transport frameworks. No endpoints or stable API major are declared.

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
state changes. These components do not declare an HTTP queue route or complete a
product client, pause control, event stream or stable API compatibility matrix.

`HttpJobObservation` wraps one entry using the same safe metadata vocabulary.
The native `inspect_http_job_json_v1` SDK and opt-in runtime single-job read
exercise it through acknowledged native ownership and the normal session scope,
respectively. Missing or unavailable records do not acquire invented lifecycle
states. The envelope requires both `api_major` and `entry`; consumers tolerate
additive fields and retain unknown kinds/states explicitly.
