# Taviolo core

Owns domain types, invariants, application operations, pure policy/authority decisions and narrow effect ports.

The first implementation is a dependency-free library:

- `security`: matches one principal/library/action grant and an operator decision, denying otherwise.
- `policy`: selects an explicit or inherited parallelism value and rejects zero or above-ceiling values without clamping.

These are pure rule proofs, not authentication, complete authorisation, profile persistence or runtime concurrency enforcement. Numeric identity handles are internal inputs, not a wire or durable identity format.

From the repository root with the pinned Rust toolchain and locked workspace dependencies fetched:

```sh
cargo fetch --locked
cargo test -p taviolo-core --all-targets --locked --offline
cargo test -p taviolo-core --doc --locked --offline
cargo tree -p taviolo-core --locked --offline
```

No SQLx, Axum, Tokio, HTTP DTOs or client-framework dependencies belong here. Other domain directories remain ownership placeholders.
