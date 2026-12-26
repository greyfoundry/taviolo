# Taviolo runtime

Infrastructure boundary for persistence, HTTP, filesystem/network access, credentials, execution supervision and external integrations. Adapters implement core ports without duplicating domain policy.

Currently implements only [`persistence::StateAuthority`](src/persistence/README.md): a non-Clone guard holding an exclusive `instance.lock` file handle for cooperating processes using a trusted, stable local state directory. Dropping the guard releases the handle, not the persistent lock file.

There is no database, migration, server, authentication or external adapter implementation yet. The package has no core/API dependency until an implemented adapter needs it. Filesystem ownership is not database durability, access control or platform-support certification.

## Checks

From the repository root, after installing the pinned Rust toolchain:

```sh
cargo fetch --locked
cargo clippy -p taviolo-runtime --all-targets --locked --offline -- -D warnings
cargo test -p taviolo-runtime --locked --offline
```

The default command includes unit tests, integration tests and compile-fail rustdoc examples. See [test fixtures](tests/README.md) for process coordination and the mandatory additional Windows file-symlink command.
