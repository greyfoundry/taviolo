# API tooling examples

`schema.rs` writes deterministic pretty-printed OpenAPI 3.1 draft components to stdout. It uses the crate's actual DTOs and propagates serialisation/output errors.

Run `cargo run -p taviolo-api --example schema --locked --offline` from the repository root after fetching locked dependencies. The package README describes snapshot regeneration. No server or hand-maintained schema definition is involved.
