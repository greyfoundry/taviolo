# API contract tests

`wire.rs` checks tolerant additive response fields, exact integer representation, required fields, problem wire names and DTO/schema correspondence.

The reviewed component snapshot must match deterministic generation, include no invented endpoints/licence and retain the DTOs' numeric bounds. These are draft wire tests, not runtime API or supported-client compatibility tests.

The session suite verifies strict unknown/duplicate request fields, decoded UTF-8 byte limits, redacted owned password transfer and response compatibility. Generated session/password schemas are reviewed alongside runtime consumption; schema generation supplies no caller authority or TLS policy.

`queue.rs` checks precise large scalar round trips, additive fields, explicit
future-kind/state handling, required observations and actual component exports.
Native mapping and real CLI pagination/current-grant/owner/key-loss tests exercise
the producer separately; wire DTOs do not validate caller authority.

`browser_service.rs` checks actual draft operation sets for both explicit native
compositions, cookie/write-header requirements, request and response DTO references,
query bounds, problems and response headers. Both reviewed service snapshots must
match deterministic generation and resolve every local reference. The independent
runtime `browser_contract.rs` harness consumes the description against the real
router; neither suite establishes a complete stable API or real-browser hosting.
