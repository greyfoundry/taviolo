# Taviolo core

Owns domain types, invariants, application operations, pure policy/authority decisions and narrow effect ports.

The first implementation is a dependency-free library:

- `security`: matches one principal/library/action grant and an operator decision, denying otherwise.
- `policy`: selects an explicit or inherited parallelism value and rejects zero or above-ceiling values without clamping.
- `policy::profiles`: resolves bounded single-parent ancestry using exact immutable revisions, explains scalar precedence and rejects cycles, missing/duplicate revisions and excess depth before applying the current ceiling.
- `jobs`: validates fixed-size job state, fences attempt observations by job/incarnation/generation, bounds retries and retains cancellation/uncertainty until a definitive outcome.

These are pure rules, not authentication, complete authorisation, persistence or runtime concurrency enforcement. Numeric identity handles are internal inputs, not a wire or durable identity format. Job transitions must be authorized and committed by runtime before effects; rehydrating a snapshot does not reset attempts or resolve uncertain work. A stopped worker alone is insufficient evidence of a safe retry, verified content or remote completion.

From the repository root with the pinned Rust toolchain and locked workspace dependencies fetched:

```sh
cargo fetch --locked
cargo test -p taviolo-core --all-targets --locked --offline
cargo test -p taviolo-core --doc --locked --offline
cargo tree -p taviolo-core --locked --offline
```

No SQLx, Axum, Tokio, HTTP DTOs or client-framework dependencies belong here. Other domain directories remain ownership placeholders.
