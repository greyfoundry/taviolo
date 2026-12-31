# API tooling examples

`schema.rs` writes deterministic pretty-printed OpenAPI 3.1 draft components to stdout. It uses the crate's actual DTOs and propagates serialisation/output errors.

Run `cargo run -p taviolo-api --example schema --locked --offline` from the repository root after fetching locked dependencies. The package README describes snapshot regeneration. No server or hand-maintained schema definition is involved.

`browser_service.rs` requires exactly one composition argument, `session` or
`http-queue`, and writes the corresponding deterministic draft service description.
It propagates invalid arguments and output errors. See the package README for both
reviewed snapshot commands; enabling a description neither starts a service nor
grants a session or library permission.
