# API contract tests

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
