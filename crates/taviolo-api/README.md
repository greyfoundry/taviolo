# Taviolo API types

Owns versioned wire DTOs, problem details, capabilities and schema generation.

The initial `v1` module contains draft `Capabilities` and `Problem` response DTOs. Unknown response fields and capability names are tolerated; required fields and integer representations are checked by Serde. Runtime authority and semantic HTTP validation are not implemented by deserialisation.

Does not depend on core domain types, database rows, runtime authority or transport frameworks. No endpoints or stable API major are declared.

From the repository root with the pinned Rust toolchain:

```sh
cargo fetch --locked
cargo test -p taviolo-api --all-targets --locked --offline
cargo run -p taviolo-api --example schema --locked --offline > contracts/openapi/v1-components.json
```

Review generated changes and rerun tests. The snapshot test detects drift from the actual DTO-derived OpenAPI 3.1 components. The document has no operations; it is not a complete endpoint contract.
