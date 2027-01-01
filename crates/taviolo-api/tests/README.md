# API contract tests

`source_configurations.rs` covers all three existing configured-source families,
precision-safe local references/times, required metadata and parser ceilings,
additive responses and explicit unknown families. Its separate component document
defines no routes; the old default document remains byte-identical. Native owned
fixture tests exercise all six exact/head producers separately. These are
configuration observations, not desired commands or a complete stable API.

`wire.rs` checks tolerant additive response fields, exact integer representation, required fields, problem wire names and DTO/schema correspondence.

The reviewed component snapshot must match deterministic generation, include no invented endpoints/licence and retain the DTOs' numeric bounds. These are draft wire tests, not runtime API or supported-client compatibility tests.

The session suite verifies strict unknown/duplicate request fields, decoded UTF-8 byte limits, redacted owned password transfer and response compatibility. Generated session/password schemas are reviewed alongside runtime consumption; schema generation supplies no caller authority or TLS policy.

`queue.rs` checks precise large scalar round trips, additive fields, explicit
future-kind/state handling, required observations and actual component exports.
Native mapping and real CLI pagination/current-grant/owner/key-loss tests exercise
the producer separately; wire DTOs do not validate caller authority.

`job_observation.rs` checks single-record precision, the required envelope,
additive response compatibility, explicit unknown states/kinds and generated
schema correspondence. Runtime consumers are covered by the owned HTTP/SDK
harness; these components do not declare a complete endpoint contract.

`browser_service.rs` checks actual draft operation sets for both explicit native
compositions, cookie/write-header requirements, request and response DTO references,
query bounds, problems and response headers. Both reviewed service snapshots must
match deterministic generation and resolve every local reference. The independent
runtime `browser_contract.rs` harness consumes the description against the real
router; neither suite establishes a complete stable API or real-browser hosting.

`job_service.rs` requires the opt-in single-job operation, precise path handles,
the shared observation DTO, documented missing-record problems and inactive-cookie
clearing headers. It keeps the service description aligned with the implemented
native resource, without declaring mutation, paging or caller authority.

`job_control_service.rs` checks the separate control composition, the exact third
service snapshot, required current-session/write-header and target contracts,
problem responses and cancellation acknowledgment limits. Existing session and
read-only queue descriptions remain identical. The normal runtime cancellation
harness consumes its actual generated method/path and response model.

`discovery_profiles.rs` checks required explicit inheritance observations,
precision-preserving revisions, additive and unknown response handling,
response-local lineage and the separate schema's unchanged default contract.
